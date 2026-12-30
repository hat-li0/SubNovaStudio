import { create } from 'zustand';
import { Project, SubtitleCue, QAWarning, TranslationJob, GlossaryEntry, CueReviewStatus, CueDeltaEvent, CueDeltaPatch, GenderLabel, LabelSource, SpeakerClassifyProgressEvent, SecondPassReviewSummary, SpeakerPrepassSummary } from '../core/types';
import { isAutoLanguage, resolveNonSelfTargetLang } from '../core/languages';
import { api } from '../services/api';
import { useHistoryStore } from './historyStore';
import { useToastStore } from './toastStore';
import { useI18nStore } from './i18nStore';
import { registerProjectLanguageBridge, useSettingsStore } from './settingsStore';

export type GridFilterMode = 'all' | 'untranslated' | 'qa_issues' | 'signs' | 'flagged' | 'locked';

interface ProjectState {
  currentProject: Project | null;
  detectedSourceLang: string | null;
  cues: SubtitleCue[];
  activeCueId: number | null;
  selectedCueIds: number[];
  activeTranslatingCueIds: number[];
  activeJob: TranslationJob | null;
  speakerClassifyProgress: SpeakerClassifyProgressEvent | null;
  isSpeakerReviewModalOpen: boolean;
  speakerReviewInitialFilter: 'all' | 'unknown' | 'assigned' | 'conflicts';
  lastPrepassSummary: SpeakerPrepassSummary | null;
  lastReviewSummary: SecondPassReviewSummary | null;
  isReviewDiffModalOpen: boolean;
  qaWarnings: QAWarning[];
  isSaving: boolean;
  isDirty: boolean;
  lastSavedAt: number | null;
  saveError: string | null;
  searchTerm: string;
  replaceTerm: string;
  gridFilterMode: GridFilterMode;
  lastCueSeq: number;

  setProject: (project: Project | null) => void;
  syncProjectFromServer: (project: Project) => void;
  setDetectedSourceLang: (lang: string | null) => void;
  setProjectLanguages: (sourceLang: string, targetLang: string) => void;
  applyCueDelta: (event: CueDeltaEvent) => 'applied' | 'stale' | 'gap';
  setCues: (cues: SubtitleCue[], recordHistory?: boolean) => void;
  setActiveCueId: (id: number | null) => void;
  setTranslatingCueIds: (ids: number[], action?: 'replace' | 'add' | 'remove' | 'clear') => void;
  toggleSelectCue: (id: number, multi?: boolean) => void;
  selectAllCues: () => void;
  clearSelection: () => void;
  updateCue: (id: number, changes: Partial<SubtitleCue>) => void;
  updateCuesTranslations: (updates: { id: number; translation: string }[]) => void;
  applyBatchCompleted: (updates: { id: number; translation: string }[]) => void;
  addCue: (afterId?: number) => void;
  deleteSelectedCues: () => void;
  mergeAdjacentCues: () => { ok: boolean; reason?: 'insufficient' | 'non_adjacent' };
  splitCueAtTime: (id: number, splitMs: number) => void;
  setQAWarnings: (warnings: QAWarning[]) => void;
  setActiveJob: (job: TranslationJob | null) => void;
  setSpeakerClassifyProgress: (progress: SpeakerClassifyProgressEvent | null) => void;
  openSpeakerReviewModal: (initialFilter?: 'all' | 'unknown' | 'assigned' | 'conflicts') => void;
  closeSpeakerReviewModal: () => void;
  setLastPrepassSummary: (summary: SpeakerPrepassSummary | null) => void;
  setLastReviewSummary: (summary: SecondPassReviewSummary | null) => void;
  setReviewDiffModalOpen: (open: boolean) => void;
  setSearchTerm: (term: string) => void;
  setReplaceTerm: (term: string) => void;
  setGridFilterMode: (mode: GridFilterMode) => void;
  setSelectedCuesReviewStatus: (status: CueReviewStatus) => void;
  applyRegexReplace: (
    pattern: string,
    replacement: string,
    targetField: 'translated_text' | 'text',
    options?: { useRegex?: boolean; matchCase?: boolean }
  ) => { ok: true; replacedCount: number } | { ok: false; error: string };
  saveCurrentProject: () => Promise<boolean>;
  flushPendingSave: () => Promise<void>;
  mergeProjectGlossary: (projectId: string, entries: GlossaryEntry[]) => void;
  setIsDirty: (isDirty: boolean) => void;
  updateGlossary: (glossary: GlossaryEntry[]) => void;
  setSpeakerMap: (speakerMap: Record<string, string>) => void;
}

let autoSaveTimer: ReturnType<typeof setTimeout> | null = null;
let activeSavePromise: Promise<boolean> | null = null;
let dirtyVersion = 0;

const INCREMENTAL_CUE_KEYS = new Set([
  'start_ms',
  'end_ms',
  'text',
  'translated_text',
  'speaker',
  'review_status',
]);
const pendingCuePatches = new Map<number, Partial<SubtitleCue>>();
let requiresFullProjectSave = false;

function isIncrementalCuePatch(changes: Partial<SubtitleCue>): boolean {
  const keys = Object.keys(changes);
  if (keys.length === 0) return false;
  for (const key of keys) {
    if (!INCREMENTAL_CUE_KEYS.has(key)) return false;
  }
  if ('speaker' in changes) {
    if (typeof changes.speaker !== 'string' || changes.speaker.length === 0) {
      return false;
    }
  }
  return true;
}

function scheduleAutoSave(get: () => ProjectState) {
  if (autoSaveTimer) clearTimeout(autoSaveTimer);
  autoSaveTimer = setTimeout(() => {
    autoSaveTimer = null;
    const state = get();
    if (state.currentProject && state.isDirty && !state.isSaving) {
      state.saveCurrentProject().catch(() => {});
    }
  }, 1200);
}

export const useProjectStore = create<ProjectState>((set, get) => ({
  currentProject: null,
  detectedSourceLang: null,
  cues: [],
  activeCueId: null,
  selectedCueIds: [],
  activeTranslatingCueIds: [],
  activeJob: null,
  speakerClassifyProgress: null,
  isSpeakerReviewModalOpen: false,
  speakerReviewInitialFilter: 'all',
  lastPrepassSummary: null,
  lastReviewSummary: null,
  isReviewDiffModalOpen: false,
  qaWarnings: [],
  isSaving: false,
  isDirty: false,
  lastSavedAt: null,
  saveError: null,
  searchTerm: '',
  replaceTerm: '',
  gridFilterMode: 'all',
  lastCueSeq: 0,

  setIsDirty: (isDirty) => set({ isDirty }),

  setProject: (project) => {
    if (autoSaveTimer) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }
    pendingCuePatches.clear();
    requiresFullProjectSave = false;
    dirtyVersion += 1;
    useHistoryStore.getState().clear();
    set({
      currentProject: project,
      detectedSourceLang: null,
      cues: project?.cues || [],
      activeCueId: project?.cues?.[0]?.id || null,
      selectedCueIds: [],
      activeTranslatingCueIds: [],
      qaWarnings: [],
      activeJob: null,
      speakerClassifyProgress: null,
      lastPrepassSummary: null,
      lastReviewSummary: null,
      isReviewDiffModalOpen: false,
      saveError: null,
      isDirty: false,
      lastCueSeq: 0,
    });
    if (project) {
      useSettingsStore
        .getState()
        .syncLanguagesFromProject(project.source_lang, project.target_lang);
    }
  },

  syncProjectFromServer: (project) => {
    if (get().currentProject?.id !== project.id) return;
    set({
      currentProject: project,
      cues: project.cues || [],
      lastCueSeq: 0,
    });
    useSettingsStore
      .getState()
      .syncLanguagesFromProject(project.source_lang, project.target_lang);
  },

  setDetectedSourceLang: (detectedSourceLang) => set({ detectedSourceLang }),

  setProjectLanguages: (sourceLang, targetLang) => {
    const nextSource = (sourceLang || '').trim() || 'auto';
    const rawTarget = (targetLang || '').trim();
    const baseTarget = !rawTarget || isAutoLanguage(rawTarget) ? 'Arabic' : rawTarget;
    const nextTarget = resolveNonSelfTargetLang(nextSource, baseTarget) ?? baseTarget;

    const { currentProject } = get();
    if (
      currentProject &&
      (currentProject.source_lang !== nextSource || currentProject.target_lang !== nextTarget)
    ) {
      dirtyVersion += 1;
      requiresFullProjectSave = true;
      pendingCuePatches.clear();
      set({
        currentProject: {
          ...currentProject,
          source_lang: nextSource,
          target_lang: nextTarget,
        },
        isDirty: true,
      });
      scheduleAutoSave(get);
    }
    useSettingsStore.getState().syncLanguagesFromProject(nextSource, nextTarget);
  },

  applyCueDelta: (event) => {
    const state = get();
    if (state.currentProject?.id !== event.project_id) {
      return 'stale';
    }
    if (event.seq <= state.lastCueSeq) {
      return 'stale';
    }
    if (state.lastCueSeq > 0 && event.seq > state.lastCueSeq + 1) {
      return 'gap';
    }
    const patchMap = new Map<number, CueDeltaPatch>();
    for (const patch of event.patches) {
      patchMap.set(patch.cue_id, patch);
    }
    const isTranslation = event.source === 'translation';
    const isLabelEvent =
      event.source === 'speaker_classify' ||
      event.source === 'label_review' ||
      event.source === 'label_clear';
    let hasStartMsChange = false;
    const updatedCues = state.cues.map((cue) => {
      const patch = patchMap.get(cue.id);
      if (!patch) return cue;
      if ((isTranslation || isLabelEvent) && cue.review_status === 'locked') return cue;
      const next: SubtitleCue = { ...cue };
      if (patch.start_ms !== undefined) {
        next.start_ms = patch.start_ms;
        hasStartMsChange = true;
      }
      if (patch.end_ms !== undefined) next.end_ms = patch.end_ms;
      if (patch.text !== undefined) next.text = patch.text;
      if (patch.translated_text !== undefined) next.translated_text = patch.translated_text;
      if (patch.speaker !== undefined) next.speaker = patch.speaker;
      if (patch.review_status !== undefined) next.review_status = patch.review_status;
      if (patch.clear_classification === true) {
        next.classified_speaker = undefined;
        next.speaker_gender = undefined;
        next.addressee = undefined;
        next.addressee_gender = undefined;
        next.label_confidence = undefined;
        next.label_source = undefined;
      }
      if (patch.classified_speaker !== undefined) {
        next.classified_speaker = patch.classified_speaker ?? undefined;
      }
      if (patch.speaker_gender !== undefined) {
        next.speaker_gender = patch.speaker_gender ?? undefined;
      }
      if (patch.addressee !== undefined) {
        next.addressee = patch.addressee ?? undefined;
      }
      if (patch.addressee_gender !== undefined) {
        next.addressee_gender = patch.addressee_gender ?? undefined;
      }
      if (patch.label_confidence !== undefined) {
        next.label_confidence = patch.label_confidence ?? undefined;
      }
      if (patch.label_source !== undefined) {
        next.label_source = patch.label_source ?? undefined;
      }
      return next;
    });
    if (hasStartMsChange) {
      updatedCues.sort((a, b) => (a.start_ms - b.start_ms) || (a.id - b.id));
    }
    const nextTranslating = isTranslation
      ? state.activeTranslatingCueIds.filter((id) => !patchMap.has(id))
      : state.activeTranslatingCueIds;
    set({
      cues: updatedCues,
      activeTranslatingCueIds: nextTranslating,
      lastCueSeq: event.seq,
    });
    return 'applied';
  },

  setCues: (cues, recordHistory = true) => {
    if (recordHistory) {
      useHistoryStore.getState().pushState(get().cues);
    }
    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ cues, isDirty: true });
    scheduleAutoSave(get);
  },

  setActiveCueId: (id) => set({ activeCueId: id }),

  setTranslatingCueIds: (ids, action = 'replace') => {
    set((state) => {
      if (action === 'clear') {
        return { activeTranslatingCueIds: [] };
      }
      if (action === 'add') {
        const newSet = new Set([...state.activeTranslatingCueIds, ...ids]);
        return { activeTranslatingCueIds: Array.from(newSet) };
      }
      if (action === 'remove') {
        const removeSet = new Set(ids);
        return { activeTranslatingCueIds: state.activeTranslatingCueIds.filter((id) => !removeSet.has(id)) };
      }
      return { activeTranslatingCueIds: ids };
    });
  },

  toggleSelectCue: (id, multi = false) => {
    set((state) => {
      if (!multi) {
        return { selectedCueIds: [id], activeCueId: id };
      }
      const exists = state.selectedCueIds.includes(id);
      const newSelected = exists
        ? state.selectedCueIds.filter((cid) => cid !== id)
        : [...state.selectedCueIds, id];
      return { selectedCueIds: newSelected, activeCueId: id };
    });
  },

  selectAllCues: () => {
    set((state) => ({ selectedCueIds: state.cues.map((c) => c.id) }));
  },

  clearSelection: () => set({ selectedCueIds: [] }),

  updateCue: (id, changes) => {
    const { cues } = get();
    useHistoryStore.getState().pushState(cues);
    const updated = cues.map((c) => (c.id === id ? { ...c, ...changes } : c));
    dirtyVersion += 1;
    if (!requiresFullProjectSave && isIncrementalCuePatch(changes)) {
      pendingCuePatches.set(id, { ...(pendingCuePatches.get(id) || {}), ...changes });
    } else {
      requiresFullProjectSave = true;
      pendingCuePatches.clear();
    }
    set({ cues: updated, isDirty: true });
    scheduleAutoSave(get);
  },

  updateCuesTranslations: (updates) => {
    const { cues } = get();
    const map = new Map(updates.map((u) => [u.id, u.translation]));
    const updated = cues.map((c) =>
      map.has(c.id) && c.review_status !== 'locked' ? { ...c, translated_text: map.get(c.id)! } : c
    );
    set({ cues: updated });
  },

  applyBatchCompleted: (updates) => {
    set((state) => {
      const map = new Map(updates.map((u) => [u.id, u.translation]));
      const updated = state.cues.map((c) =>
        map.has(c.id) && c.review_status !== 'locked' ? { ...c, translated_text: map.get(c.id)! } : c
      );
      const remainingTranslating = state.activeTranslatingCueIds.filter((id) => !map.has(id));
      return { cues: updated, activeTranslatingCueIds: remainingTranslating };
    });
  },

  addCue: (afterId) => {
    const { cues } = get();
    useHistoryStore.getState().pushState(cues);
    const sorted = [...cues].sort((a, b) => a.start_ms - b.start_ms);
    const maxId = sorted.reduce((max, c) => Math.max(max, c.id), 0);

    let start = 0;
    let end = 2500;
    if (afterId !== undefined) {
      const idx = sorted.findIndex((c) => c.id === afterId);
      if (idx !== -1) {
        const curCue = sorted[idx];
        const nextCue = sorted[idx + 1];
        start = curCue.end_ms + 50;
        if (nextCue) {
          const availableGap = nextCue.start_ms - curCue.end_ms;
          if (availableGap > 200) {
            end = Math.min(start + 2500, nextCue.start_ms - 50);
          } else if (availableGap > 60) {
            start = curCue.end_ms + 20;
            end = nextCue.start_ms - 20;
          } else {
            start = curCue.end_ms + 10;
            end = Math.max(start + 100, nextCue.start_ms);
          }
        } else {
          end = start + 2500;
        }
      }
    } else if (sorted.length > 0) {
      start = sorted[sorted.length - 1].end_ms + 100;
      end = start + 2500;
    }

    const newCue: SubtitleCue = {
      id: maxId + 1,
      start_ms: start,
      end_ms: end,
      text: 'New subtitle cue',
      translated_text: '',
      style: 'Default',
    };

    const nextCues = [...sorted, newCue].sort((a, b) => a.start_ms - b.start_ms);
    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ cues: nextCues, activeCueId: newCue.id, selectedCueIds: [newCue.id], isDirty: true });
    scheduleAutoSave(get);
  },

  deleteSelectedCues: () => {
    const { cues, selectedCueIds } = get();
    if (selectedCueIds.length === 0) return;
    useHistoryStore.getState().pushState(cues);
    const remaining = cues.filter((c) => !selectedCueIds.includes(c.id));
    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ cues: remaining, selectedCueIds: [], activeCueId: remaining[0]?.id || null, isDirty: true });
    scheduleAutoSave(get);
  },

  mergeAdjacentCues: () => {
    const { cues, selectedCueIds } = get();
    if (selectedCueIds.length < 2) {
      return { ok: false, reason: 'insufficient' };
    }

    const selectedSet = new Set(selectedCueIds);
    const sortedAll = [...cues].sort((a, b) => (a.start_ms - b.start_ms) || (a.id - b.id));
    const selectedIndices: number[] = [];
    sortedAll.forEach((c, i) => {
      if (selectedSet.has(c.id)) selectedIndices.push(i);
    });
    if (selectedIndices.length < 2) {
      return { ok: false, reason: 'insufficient' };
    }
    for (let i = 1; i < selectedIndices.length; i++) {
      if (selectedIndices[i] !== selectedIndices[i - 1] + 1) {
        useToastStore
          .getState()
          .addToast('warning', useI18nStore.getState().t('mergeAdjacentOnlyWarn'));
        return { ok: false, reason: 'non_adjacent' };
      }
    }

    useHistoryStore.getState().pushState(cues);

    const sortedSelected = selectedIndices.map((i) => sortedAll[i]);
    const first = sortedSelected[0];

    const mergedText = sortedSelected.map((c) => c.text).join(' ');
    const mergedTrans = sortedSelected
      .map((c) => c.translated_text)
      .filter(Boolean)
      .join(' ');

    const mergeNameField = (getter: (c: SubtitleCue) => string | null | undefined) => {
      const normalized = sortedSelected.map((c) => (getter(c) ?? '').trim());
      const firstVal = normalized[0];
      const allAgree = normalized.every((v) => v.toLowerCase() === firstVal.toLowerCase());
      if (!allAgree) return { value: undefined as string | undefined, conflict: true };
      return { value: firstVal ? (getter(first) ?? undefined) : undefined, conflict: false };
    };

    const mergeGenderField = (getter: (c: SubtitleCue) => GenderLabel | null | undefined) => {
      const raw = sortedSelected.map((c) => getter(c) ?? undefined);
      if (raw.every((v) => v === undefined)) {
        return { value: undefined as GenderLabel | undefined, conflict: false };
      }
      const firstVal = raw[0] ?? 'unknown';
      const allAgree = raw.every((v) => (v ?? 'unknown') === firstVal);
      if (!allAgree) return { value: 'unknown' as GenderLabel, conflict: true };
      return { value: firstVal, conflict: false };
    };

    const mergedClassifiedSpeaker = mergeNameField((c) => c.classified_speaker);
    const mergedSpeakerGender = mergeGenderField((c) => c.speaker_gender);
    const mergedAddressee = mergeNameField((c) => c.addressee);
    const mergedAddresseeGender = mergeGenderField((c) => c.addressee_gender);
    const hasLabelConflict =
      mergedClassifiedSpeaker.conflict ||
      mergedSpeakerGender.conflict ||
      mergedAddressee.conflict ||
      mergedAddresseeGender.conflict;

    let mergedLabelSource: LabelSource | undefined;
    let mergedLabelConfidence: number | undefined;
    if (!hasLabelConflict) {
      const sources = sortedSelected.map((c) => c.label_source ?? undefined);
      const allSameSource = sources.every((s) => s === sources[0]);
      if (allSameSource && sources[0]) {
        mergedLabelSource = sources[0];
        const confs = sortedSelected
          .map((c) => c.label_confidence)
          .filter((n): n is number => typeof n === 'number');
        if (confs.length === sortedSelected.length) {
          mergedLabelConfidence = Math.min(...confs);
        }
      }
    }

    const mergedCue: SubtitleCue = {
      ...first,
      end_ms: Math.max(...sortedSelected.map((c) => c.end_ms)),
      text: mergedText,
      translated_text: mergedTrans,
      classified_speaker: mergedClassifiedSpeaker.value,
      speaker_gender: mergedSpeakerGender.value,
      addressee: mergedAddressee.value,
      addressee_gender: mergedAddresseeGender.value,
      label_source: mergedLabelSource,
      label_confidence: mergedLabelConfidence,
    };

    const remaining = sortedAll
      .filter((c) => !selectedSet.has(c.id))
      .concat(mergedCue)
      .sort((a, b) => (a.start_ms - b.start_ms) || (a.id - b.id));

    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ cues: remaining, selectedCueIds: [mergedCue.id], activeCueId: mergedCue.id, isDirty: true });
    scheduleAutoSave(get);
    return { ok: true };
  },

  splitCueAtTime: (id, splitMs) => {
    const { cues } = get();
    const target = cues.find((c) => c.id === id);
    if (!target) return;

    // Minimum chunk duration constraint (at least 200ms on each half)
    if (splitMs < target.start_ms + 200 || splitMs > target.end_ms - 200) return;

    useHistoryStore.getState().pushState(cues);

    const maxId = cues.reduce((max, c) => Math.max(max, c.id), 0);
    const duration = target.end_ms - target.start_ms;
    const ratio = duration > 0 ? (splitMs - target.start_ms) / duration : 0.5;

    // Divide source text across split point
    const words = target.text.trim().split(/\s+/).filter(Boolean);
    let cue1Text = target.text;
    let cue2Text = '';
    if (words.length > 1) {
      const splitIdx = Math.max(1, Math.min(words.length - 1, Math.round(words.length * ratio)));
      cue1Text = words.slice(0, splitIdx).join(' ');
      cue2Text = words.slice(splitIdx).join(' ');
    } else {
      cue1Text = target.text;
      cue2Text = '...';
    }

    // Divide translated text if present
    let cue1Trans = target.translated_text || '';
    let cue2Trans = '';
    if (target.translated_text) {
      const transWords = target.translated_text.trim().split(/\s+/).filter(Boolean);
      if (transWords.length > 1) {
        const transSplitIdx = Math.max(1, Math.min(transWords.length - 1, Math.round(transWords.length * ratio)));
        cue1Trans = transWords.slice(0, transSplitIdx).join(' ');
        cue2Trans = transWords.slice(transSplitIdx).join(' ');
      } else {
        cue1Trans = target.translated_text;
        cue2Trans = '';
      }
    }

    const gap = 50; // 50ms standard audio gap
    const splitConfidence =
      target.label_source === 'ai_prepass' && typeof target.label_confidence === 'number'
        ? Math.max(0.1, Math.round(target.label_confidence * 0.85 * 100) / 100)
        : target.label_confidence;

    const cue1: SubtitleCue = {
      ...target,
      end_ms: splitMs,
      text: cue1Text,
      translated_text: cue1Trans,
      label_confidence: splitConfidence,
    };
    const cue2: SubtitleCue = {
      ...target,
      id: maxId + 1,
      start_ms: Math.min(splitMs + gap, target.end_ms - 50),
      end_ms: target.end_ms,
      text: cue2Text,
      translated_text: cue2Trans,
      label_confidence: splitConfidence,
    };

    const nextCues = cues
      .map((c) => (c.id === id ? cue1 : c))
      .concat(cue2)
      .sort((a, b) => a.start_ms - b.start_ms);

    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ cues: nextCues, activeCueId: cue2.id, selectedCueIds: [cue2.id], isDirty: true });
    scheduleAutoSave(get);
  },

  setQAWarnings: (qaWarnings) => set({ qaWarnings }),
  setActiveJob: (activeJob) => set({ activeJob }),
  setSpeakerClassifyProgress: (speakerClassifyProgress) => set({ speakerClassifyProgress }),
  openSpeakerReviewModal: (initialFilter = 'all') =>
    set({ isSpeakerReviewModalOpen: true, speakerReviewInitialFilter: initialFilter }),
  closeSpeakerReviewModal: () => set({ isSpeakerReviewModalOpen: false }),
  setLastPrepassSummary: (lastPrepassSummary) => set({ lastPrepassSummary }),
  setLastReviewSummary: (lastReviewSummary) => set({ lastReviewSummary }),
  setReviewDiffModalOpen: (isReviewDiffModalOpen) => set({ isReviewDiffModalOpen }),
  setSearchTerm: (searchTerm) => set({ searchTerm }),
  setReplaceTerm: (replaceTerm) => set({ replaceTerm }),
  setGridFilterMode: (gridFilterMode) => set({ gridFilterMode }),

  setSelectedCuesReviewStatus: (status) => {
    const { cues, selectedCueIds } = get();
    if (selectedCueIds.length === 0) return;
    const selectedSet = new Set(selectedCueIds);
    useHistoryStore.getState().pushState(cues);
    const updated = cues.map((c) => (selectedSet.has(c.id) ? { ...c, review_status: status } : c));
    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ cues: updated, isDirty: true });
    scheduleAutoSave(get);
  },

  applyRegexReplace: (pattern, replacement, targetField, options) => {
    const { cues } = get();
    if (!pattern) return { ok: true, replacedCount: 0 };
    const useRegex = options?.useRegex ?? false;
    const matchCase = options?.matchCase ?? false;
    const flags = matchCase ? 'g' : 'gi';
    const escapeRegExp = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    let regex: RegExp;
    try {
      const sourcePat = useRegex ? pattern : escapeRegExp(pattern);
      regex = new RegExp(sourcePat, flags);
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : String(err) };
    }
    let replacedCount = 0;
    const updated = cues.map((c) => {
      const val = c[targetField] || '';
      const matches = val.match(regex);
      if (!matches || matches.length === 0) return c;
      replacedCount += matches.length;
      return { ...c, [targetField]: val.replace(regex, replacement) };
    });
    if (replacedCount > 0) {
      useHistoryStore.getState().pushState(cues);
      dirtyVersion += 1;
      requiresFullProjectSave = true;
      pendingCuePatches.clear();
      set({ cues: updated, isDirty: true });
      scheduleAutoSave(get);
    }
    return { ok: true, replacedCount };
  },

  saveCurrentProject: async () => {
    if (activeSavePromise) return activeSavePromise;
    const { currentProject } = get();
    if (!currentProject) return false;
    if (autoSaveTimer) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }
    const startedVersion = dirtyVersion;
    const targetProjectId = currentProject.id;
    const shouldTryIncremental =
      !requiresFullProjectSave && pendingCuePatches.size > 0 && pendingCuePatches.size <= 10;
    set({ isSaving: true, saveError: null });
    activeSavePromise = (async () => {
      try {
        const latest = get();
        if (!latest.currentProject || latest.currentProject.id !== targetProjectId) return false;
        const snapshot = {
          ...latest.currentProject,
          cues: latest.cues,
          updated_at: Date.now() / 1000,
        };

        if (shouldTryIncremental) {
          const patches = Array.from(pendingCuePatches.entries());
          pendingCuePatches.clear();
          try {
            for (const [cueId, patch] of patches) {
              await api.updateCue(targetProjectId, cueId, patch);
            }
          } catch (err: any) {
            if (err?.status === 404) {
              await api.updateProject(snapshot);
            } else {
              requiresFullProjectSave = true;
              throw err;
            }
          }
        } else {
          requiresFullProjectSave = false;
          pendingCuePatches.clear();
          try {
            await api.updateProject(snapshot);
          } catch (err) {
            requiresFullProjectSave = true;
            throw err;
          }
        }

        if (get().currentProject?.id !== targetProjectId) return true;
        const stillSameVersion = dirtyVersion === startedVersion;
        set((state) => ({
          currentProject: state.currentProject
            ? { ...state.currentProject, updated_at: snapshot.updated_at }
            : null,
          isDirty: !stillSameVersion,
          lastSavedAt: Date.now(),
        }));
        if (!stillSameVersion) {
          scheduleAutoSave(get);
        }
        return true;
      } catch (err: any) {
        const msg = err?.message || 'Failed to save project';
        set({ saveError: msg });
        throw err;
      } finally {
        activeSavePromise = null;
        set({ isSaving: false });
      }
    })();
    return activeSavePromise;
  },

  flushPendingSave: async () => {
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('subnova-commit-active-edit'));
    }
    if (autoSaveTimer) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }
    if (activeSavePromise) {
      await activeSavePromise.catch(() => false);
    }
    const { currentProject, isDirty } = get();
    if (currentProject && isDirty) {
      await get().saveCurrentProject();
    }
  },

  mergeProjectGlossary: (projectId, entries) => {
    const { currentProject } = get();
    if (!currentProject || currentProject.id !== projectId || !entries.length) return;
    const existing = currentProject.glossary || [];
    const byTerm = new Map(existing.map((e) => [e.term.toLowerCase(), e]));
    for (const entry of entries) {
      byTerm.set(entry.term.toLowerCase(), entry);
    }
    set({
      currentProject: { ...currentProject, glossary: Array.from(byTerm.values()) },
    });
  },

  updateGlossary: (glossary) => {
    const { currentProject } = get();
    if (!currentProject) return;
    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    set({ currentProject: { ...currentProject, glossary }, isDirty: true });
    scheduleAutoSave(get);
  },

  setSpeakerMap: (speakerMap) => {
    const { currentProject } = get();
    if (!currentProject) return;
    set({ currentProject: { ...currentProject, speaker_map: speakerMap } });
  },
}));

registerProjectLanguageBridge({
  getOpenProjectEffectiveSourceLang: () => {
    const { detectedSourceLang, currentProject } = useProjectStore.getState();
    if (detectedSourceLang && !isAutoLanguage(detectedSourceLang)) {
      return detectedSourceLang;
    }
    if (currentProject?.source_lang && !isAutoLanguage(currentProject.source_lang)) {
      return currentProject.source_lang;
    }
    return null;
  },
  syncOpenProjectLanguages: (sourceLang, targetLang) => {
    const { currentProject } = useProjectStore.getState();
    if (!currentProject) return;
    if (currentProject.source_lang === sourceLang && currentProject.target_lang === targetLang) {
      return;
    }
    dirtyVersion += 1;
    requiresFullProjectSave = true;
    pendingCuePatches.clear();
    useProjectStore.setState({
      currentProject: {
        ...currentProject,
        source_lang: sourceLang,
        target_lang: targetLang,
      },
      isDirty: true,
    });
    scheduleAutoSave(useProjectStore.getState);
  },
});
