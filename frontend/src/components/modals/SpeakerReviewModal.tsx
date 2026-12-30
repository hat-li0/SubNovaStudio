import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronUp,
  Loader2,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Settings2,
  SlidersHorizontal,
  Sparkles,
  Square,
  Trash2,
  Users,
  X,
} from 'lucide-react';
import { api } from '../../services/api';
import {
  CueLabelPatchItem,
  GenderLabel,
  SeriesBible,
  SpeakerClassifyModelOverride,
  SubtitleCue,
  TranslationConfig,
} from '../../core/types';
import { formatUserError } from '../../core/errorFormatter';
import { getLanguageDirection, isAutoLanguage } from '../../core/languages';
import {
  buildBibleGenderLookup,
  computeCueLabelStats,
  DEFAULT_CLASSIFY_CONFIDENCE_THRESHOLD,
  formatGenderShort,
  getCueBibleConflict,
  isCueNeedsReview,
} from '../../core/speakerLabels';
import { useProjectStore } from '../../store/projectStore';
import { DEFAULT_PROVIDER_ENDPOINTS, useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';
import { CueLabelDraft, SpeakerReviewRow } from './SpeakerReviewRow';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onProceedToTranslation?: () => void;
}

type ReviewFilter = 'all' | 'unknown' | 'assigned' | 'conflicts';

const PROVIDER_OPTIONS: Array<{
  id: TranslationConfig['provider'];
  labelKey: Parameters<ReturnType<typeof useI18nStore.getState>['t']>[0];
}> = [
  { id: 'ollama', labelKey: 'providerOllamaLocal' },
  { id: 'lmstudio', labelKey: 'providerLmStudioLocal' },
  { id: 'llamacpp', labelKey: 'providerLlamacppLocal' },
  { id: 'vllm', labelKey: 'providerVllmLocal' },
  { id: 'embedded', labelKey: 'providerEmbeddedShort' },
  { id: 'gemini', labelKey: 'providerGemini' },
  { id: 'openai', labelKey: 'providerOpenAi' },
  { id: 'claude', labelKey: 'providerClaude' },
  { id: 'deepseek', labelKey: 'providerDeepSeek' },
  { id: 'groq', labelKey: 'providerGroq' },
  { id: 'openrouter', labelKey: 'providerOpenRouter' },
];

const GENDER_CHOICES: GenderLabel[] = ['male', 'female', 'plural', 'unknown'];
const DATALIST_ID = 'subnova-speaker-review-characters';

export const SpeakerReviewModal: React.FC<Props> = ({
  isOpen,
  onClose,
  onProceedToTranslation,
}) => {
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);
  const dir = useI18nStore((s) => s.dir);
  const addToast = useToastStore((s) => s.addToast);
  const requestConfirm = useToastStore((s) => s.requestConfirm);

  const currentProject = useProjectStore((s) => s.currentProject);
  const detectedSourceLang = useProjectStore((s) => s.detectedSourceLang);
  const cues = useProjectStore((s) => s.cues);
  const progress = useProjectStore((s) => s.speakerClassifyProgress);
  const setSpeakerClassifyProgress = useProjectStore((s) => s.setSpeakerClassifyProgress);
  const speakerReviewInitialFilter = useProjectStore((s) => s.speakerReviewInitialFilter);

  // READ-ONLY snapshots from settingsStore — NEVER mutated by this modal
  const activeConfig = useSettingsStore((s) => s.config);
  const rawSourceLang = currentProject?.source_lang || activeConfig.source_lang || 'English';
  const effectiveSourceLang =
    isAutoLanguage(rawSourceLang) && detectedSourceLang ? detectedSourceLang : rawSourceLang;
  const sourceDir = getLanguageDirection(effectiveSourceLang);
  const storedEndpoints = useSettingsStore((s) => s.endpoints);
  const storedApiKeys = useSettingsStore((s) => s.apiKeys);

  // Isolated local Pre-Pass model & run options state
  const [isRunBarExpanded, setIsRunBarExpanded] = useState(true);
  const [useSeparateModel, setUseSeparateModel] = useState(false);
  const [sepProvider, setSepProvider] = useState<TranslationConfig['provider']>(activeConfig.provider);
  const [sepModel, setSepModel] = useState<string>(activeConfig.model);
  const [sepModels, setSepModels] = useState<string[]>([]);
  const [sepLoadingModels, setSepLoadingModels] = useState(false);
  const [sepModelError, setSepModelError] = useState<string | null>(null);
  const [showOptionsPopover, setShowOptionsPopover] = useState(false);
  const [chunkSize, setChunkSize] = useState(30);
  const [confidenceThreshold, setConfidenceThreshold] = useState(DEFAULT_CLASSIFY_CONFIDENCE_THRESHOLD);
  const [overwriteExisting, setOverwriteExisting] = useState(false);
  const [overwriteManual, setOverwriteManual] = useState(false);
  const [isStarting, setIsStarting] = useState(false);
  const [isCancelling, setIsCancelling] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isClearing, setIsClearing] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);
  const [allowManualFromEmpty, setAllowManualFromEmpty] = useState(false);

  // Bound Series Bible for autocomplete + conflict checks
  const [boundBible, setBoundBible] = useState<SeriesBible | null>(null);

  // Filter, search, keyboard focus, row selection & local inline drafts
  const [filter, setFilter] = useState<ReviewFilter>('all');
  const [search, setSearch] = useState('');
  const [focusedRowIndex, setFocusedRowIndex] = useState<number>(0);
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const lastClickedRowRef = useRef<number | null>(null);
  const [drafts, setDrafts] = useState<Map<number, CueLabelDraft>>(new Map());

  // Bulk assign bar local controls
  const [bulkSpeaker, setBulkSpeaker] = useState('');
  const [bulkSpeakerGender, setBulkSpeakerGender] = useState<GenderLabel | ''>('');
  const [bulkAddressee, setBulkAddressee] = useState('');
  const [bulkAddresseeGender, setBulkAddresseeGender] = useState<GenderLabel | ''>('');
  const [isBulkApplying, setIsBulkApplying] = useState(false);

  const listParentRef = useRef<HTMLDivElement>(null);
  const prevStatusRef = useRef<string | null>(null);
  const sepModelReqRef = useRef(0);

  const projectProgress =
    progress && currentProject && progress.project_id === currentProject.id ? progress : null;
  const isRunning =
    isStarting ||
    projectProgress?.status === 'started' ||
    projectProgress?.status === 'running';
  const runError =
    localError ||
    (projectProgress?.status === 'failed'
      ? projectProgress.error || t('speakerErrorTitle')
      : null);

  // Load bound Series Bible on open
  useEffect(() => {
    if (!isOpen) return;
    const bibleId = currentProject?.series_bible_id;
    if (!bibleId) {
      setBoundBible(null);
      return;
    }
    let cancelled = false;
    api
      .getSeriesBible(bibleId)
      .then((res) => {
        if (!cancelled) setBoundBible(res.bible || null);
      })
      .catch(() => {
        if (!cancelled) setBoundBible(null);
      });
    return () => {
      cancelled = true;
    };
  }, [isOpen, currentProject?.series_bible_id]);

  // Reset transient state when switching projects or reopening
  useEffect(() => {
    if (!isOpen) return;
    setDrafts(new Map());
    setSelectedIds(new Set());
    setLocalError(null);
    setSepModelError(null);
    setShowOptionsPopover(false);
    setAllowManualFromEmpty(false);
    setFocusedRowIndex(0);
    lastClickedRowRef.current = null;
  }, [isOpen, currentProject?.id]);

  // Fetch models locally when Separate Pre-Pass Model is active (isolated from settingsStore)
  const fetchSeparateModels = useCallback(
    async (provider: TranslationConfig['provider']) => {
      const seq = ++sepModelReqRef.current;
      setSepLoadingModels(true);
      setSepModelError(null);
      try {
        const endpoint =
          (storedEndpoints[provider] || DEFAULT_PROVIDER_ENDPOINTS[provider] || '').trim() ||
          undefined;
        const apiKey = (storedApiKeys[provider] || '').trim() || undefined;
        const res = await api.getModels(provider, endpoint, apiKey);
        if (seq !== sepModelReqRef.current) return;
        const list = res.models || [];
        setSepModels(list);
        if (list.length === 0) {
          setSepModel('');
        } else if (!list.includes(sepModel)) {
          const loadedFirst = res.model_details?.find((d) => d.loaded && d.id)?.id;
          setSepModel(loadedFirst || list[0]);
        }
      } catch (err) {
        if (seq === sepModelReqRef.current) {
          setSepModels([]);
          setSepModel('');
          setSepModelError(formatUserError(err));
        }
      } finally {
        if (seq === sepModelReqRef.current) {
          setSepLoadingModels(false);
        }
      }
    },
    [storedEndpoints, storedApiKeys, sepModel]
  );

  useEffect(() => {
    if (!isOpen) return;
    setFilter(speakerReviewInitialFilter);
  }, [isOpen, speakerReviewInitialFilter]);

  useEffect(() => {
    if (!isOpen || !useSeparateModel) return;
    void fetchSeparateModels(sepProvider);
  }, [isOpen, useSeparateModel, sepProvider]);

  const bibleLookup = useMemo(
    () => buildBibleGenderLookup(boundBible?.characters || []),
    [boundBible]
  );

  // Merge cues with local dirty drafts for live counts & filtering
  const effectiveCues = useMemo<SubtitleCue[]>(() => {
    if (drafts.size === 0) return cues;
    return cues.map((cue) => {
      const d = drafts.get(cue.id);
      if (!d) return cue;
      return {
        ...cue,
        classified_speaker: d.classified_speaker.trim() || undefined,
        speaker_gender: d.speaker_gender,
        addressee: d.addressee.trim() || undefined,
        addressee_gender: d.addressee_gender,
        label_source: 'manual',
      };
    });
  }, [cues, drafts]);

  const stats = useMemo(
    () => computeCueLabelStats(effectiveCues, bibleLookup, confidenceThreshold),
    [effectiveCues, bibleLookup, confidenceThreshold]
  );

  // Auto-collapse run bar & choose smart default filter once a pre-pass completes
  useEffect(() => {
    const status = projectProgress?.status ?? null;
    const prev = prevStatusRef.current;
    prevStatusRef.current = status;
    if (status === 'completed' && (prev === 'started' || prev === 'running')) {
      setIsRunBarExpanded(false);
      setShowOptionsPopover(false);
      setFilter(stats.unknown > 0 || stats.conflicts > 0 ? 'unknown' : 'assigned');
    }
  }, [projectProgress?.status, stats.unknown, stats.conflicts]);

  // Autocomplete candidates from bound SeriesBible + existing project speakers
  const speakerSuggestions = useMemo(() => {
    const set = new Set<string>();
    for (const card of boundBible?.characters || []) {
      if (card.name?.trim()) set.add(card.name.trim());
      if (card.arabic_name?.trim()) set.add(card.arabic_name.trim());
    }
    for (const cue of effectiveCues) {
      if (cue.classified_speaker?.trim()) set.add(cue.classified_speaker.trim());
      if (cue.speaker?.trim()) set.add(cue.speaker.trim());
      if (cue.addressee?.trim()) set.add(cue.addressee.trim());
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [boundBible, effectiveCues]);

  const filteredCues = useMemo(() => {
    const q = search.trim().toLowerCase();
    return effectiveCues.filter((cue) => {
      if (filter === 'unknown') {
        if (!isCueNeedsReview(cue, bibleLookup, confidenceThreshold)) return false;
      } else if (filter === 'assigned') {
        if (isCueNeedsReview(cue, bibleLookup, confidenceThreshold)) return false;
      } else if (filter === 'conflicts') {
        if (!getCueBibleConflict(cue, bibleLookup)) return false;
      }
      if (q) {
        const inText = (cue.text || '').toLowerCase().includes(q);
        const inSpk = (cue.classified_speaker || '').toLowerCase().includes(q);
        const inRawSpk = (cue.speaker || '').toLowerCase().includes(q);
        const inAddr = (cue.addressee || '').toLowerCase().includes(q);
        return inText || inSpk || inRawSpk || inAddr;
      }
      return true;
    });
  }, [effectiveCues, filter, search, bibleLookup, confidenceThreshold]);

  const rowVirtualizer = useVirtualizer({
    count: filteredCues.length,
    getScrollElement: () => listParentRef.current,
    estimateSize: () => 46,
    overscan: 12,
    getItemKey: (index) => filteredCues[index]?.id ?? index,
  });

  // Keyboard ergonomics: J/K row navigation + Escape to close
  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (useToastStore.getState().confirmDialog) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName || '';
      const isTextControl =
        tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';

      if (e.key === 'Escape') {
        if (isTextControl) {
          target?.blur();
          return;
        }
        e.preventDefault();
        onClose();
        return;
      }

      if (isTextControl || e.ctrlKey || e.metaKey || e.altKey) return;
      if (filteredCues.length === 0) return;

      if (e.key === 'j' || e.key === 'J') {
        e.preventDefault();
        setFocusedRowIndex((prev) => {
          const next = Math.min(filteredCues.length - 1, prev + 1);
          rowVirtualizer.scrollToIndex(next, { align: 'auto' });
          return next;
        });
      } else if (e.key === 'k' || e.key === 'K') {
        e.preventDefault();
        setFocusedRowIndex((prev) => {
          const next = Math.max(0, prev - 1);
          rowVirtualizer.scrollToIndex(next, { align: 'auto' });
          return next;
        });
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, filteredCues.length, onClose, rowVirtualizer]);

  const handleToggleSelect = useCallback(
    (cueId: number, rowIndex: number, shiftKey: boolean) => {
      const targetCue = filteredCues[rowIndex];
      if (!targetCue || targetCue.review_status === 'locked') return;

      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (shiftKey && lastClickedRowRef.current !== null) {
          const start = Math.min(lastClickedRowRef.current, rowIndex);
          const end = Math.max(lastClickedRowRef.current, rowIndex);
          for (let i = start; i <= end; i++) {
            const c = filteredCues[i];
            if (c && c.review_status !== 'locked') {
              next.add(c.id);
            }
          }
        } else if (next.has(cueId)) {
          next.delete(cueId);
        } else {
          next.add(cueId);
        }
        return next;
      });
      lastClickedRowRef.current = rowIndex;
    },
    [filteredCues]
  );

  const handleToggleSelectAllVisible = () => {
    const selectableVisible = filteredCues.filter((c) => c.review_status !== 'locked');
    const allSelected =
      selectableVisible.length > 0 &&
      selectableVisible.every((c) => selectedIds.has(c.id));
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (allSelected) {
        for (const c of selectableVisible) next.delete(c.id);
      } else {
        for (const c of selectableVisible) next.add(c.id);
      }
      return next;
    });
  };

  const handleChangeDraft = useCallback((cueId: number, nextDraft: CueLabelDraft) => {
    setDrafts((prev) => {
      const next = new Map(prev);
      next.set(cueId, nextDraft);
      return next;
    });
  }, []);

  const buildModelOverride = (): SpeakerClassifyModelOverride => {
    if (!useSeparateModel) {
      return {
        provider: activeConfig.provider,
        model: activeConfig.model,
        endpoint_url: activeConfig.endpoint_url?.trim() || undefined,
        api_key: activeConfig.api_key?.trim() || undefined,
        local_num_ctx: activeConfig.local_num_ctx ?? undefined,
        local_num_batch: activeConfig.local_num_batch,
        gpu_yield_ms: activeConfig.gpu_yield_ms,
      };
    }
    const endpoint =
      (storedEndpoints[sepProvider] || DEFAULT_PROVIDER_ENDPOINTS[sepProvider] || '').trim() ||
      undefined;
    const apiKey = (storedApiKeys[sepProvider] || '').trim() || undefined;
    return {
      provider: sepProvider,
      model: sepModel.trim() || undefined,
      endpoint_url: endpoint,
      api_key: apiKey,
    };
  };

  const executeRunPrePass = async () => {
    if (!currentProject || isRunning) return;
    setLocalError(null);
    setIsStarting(true);
    setShowOptionsPopover(false);
    try {
      const res = await api.startSpeakerClassify(currentProject.id, {
        chunk_size: Math.max(20, Math.min(40, chunkSize)),
        confidence_threshold: confidenceThreshold,
        overwrite_existing: overwriteExisting,
        overwrite_manual: overwriteManual,
        skip_songs: activeConfig.skip_songs ?? true,
        skip_signs: Boolean(activeConfig.skip_signs),
        model_override: buildModelOverride(),
      });
      const lockedCount = cues.filter((c) => c.review_status === 'locked').length;
      setSpeakerClassifyProgress({
        project_id: res.project_id,
        task_id: res.task_id,
        status: res.total_chunks === 0 ? 'completed' : 'started',
        completed_chunks: 0,
        total_chunks: res.total_chunks,
        classified_cues: 0,
        eligible_cues: res.eligible_cues,
        skipped_locked: lockedCount,
        progress: res.total_chunks === 0 ? 1 : 0,
      });
    } catch (err) {
      setLocalError(formatUserError(err));
    } finally {
      setIsStarting(false);
    }
  };

  const handleRunPrePass = () => {
    if (!currentProject || isRunning) return;
    const hasManualLabels = cues.some((c) => c.label_source === 'manual');
    if (overwriteManual && hasManualLabels) {
      requestConfirm({
        title: t('speakerOverwriteManualConfirmTitle'),
        message: t('speakerOverwriteManualConfirmMsg'),
        confirmLabel: t('speakerRunPrePass'),
        destructive: true,
        onConfirm: executeRunPrePass,
      });
      return;
    }
    void executeRunPrePass();
  };

  const handleCancelPrePass = async () => {
    if (!currentProject || isCancelling) return;
    setIsCancelling(true);
    try {
      await api.cancelSpeakerClassify(currentProject.id, projectProgress?.task_id);
    } catch (err) {
      addToast('error', formatUserError(err));
    } finally {
      setIsCancelling(false);
    }
  };

  // Non-locked selected IDs only (strict invariant)
  const nonLockedSelectedIds = useMemo(() => {
    const lockedSet = new Set(
      cues.filter((c) => c.review_status === 'locked').map((c) => c.id)
    );
    return Array.from(selectedIds).filter((id) => !lockedSet.has(id));
  }, [cues, selectedIds]);

  const handleBulkApply = async () => {
    if (!currentProject || nonLockedSelectedIds.length === 0 || isBulkApplying) return;
    const spkVal = bulkSpeaker.trim();
    const addrVal = bulkAddressee.trim();
    if (!spkVal && !bulkSpeakerGender && !addrVal && !bulkAddresseeGender) return;

    const cueById = new Map(effectiveCues.map((c) => [c.id, c]));
    const patches: CueLabelPatchItem[] = nonLockedSelectedIds.map((cueId) => {
      const existing = cueById.get(cueId);
      return {
        cue_id: cueId,
        classified_speaker: spkVal || existing?.classified_speaker || null,
        speaker_gender: (bulkSpeakerGender || existing?.speaker_gender || 'unknown') as GenderLabel,
        addressee: addrVal || existing?.addressee || null,
        addressee_gender: (bulkAddresseeGender || existing?.addressee_gender || 'unknown') as GenderLabel,
        label_source: 'manual',
      };
    });

    setIsBulkApplying(true);
    try {
      const res = await api.patchCueLabels(currentProject.id, {
        patches,
        mark_manual: true,
      });
      // Remove any stale local drafts for cues just persisted
      setDrafts((prev) => {
        const next = new Map(prev);
        for (const id of nonLockedSelectedIds) next.delete(id);
        return next;
      });
      setBulkSpeaker('');
      setBulkSpeakerGender('');
      setBulkAddressee('');
      setBulkAddresseeGender('');
      addToast('success', t('speakerBulkUpdatedToast', { count: res.updated_count }));
    } catch (err) {
      addToast('error', formatUserError(err));
    } finally {
      setIsBulkApplying(false);
    }
  };

  const handleBulkSelectSameSpeaker = () => {
    if (nonLockedSelectedIds.length === 0) return;
    const firstCue = effectiveCues.find((c) => c.id === nonLockedSelectedIds[0]);
    const targetSpeaker = (firstCue?.classified_speaker || firstCue?.speaker || '')
      .trim()
      .toLowerCase();
    if (!targetSpeaker) return;
    const next = new Set(nonLockedSelectedIds);
    for (const c of effectiveCues) {
      if (c.review_status === 'locked') continue;
      const cand = (c.classified_speaker || c.speaker || '').trim().toLowerCase();
      if (cand === targetSpeaker) {
        next.add(c.id);
      }
    }
    setSelectedIds(next);
  };

  const handleBulkResetUnknown = async () => {
    if (!currentProject || nonLockedSelectedIds.length === 0 || isBulkApplying) return;
    const patches: CueLabelPatchItem[] = nonLockedSelectedIds.map((cueId) => ({
      cue_id: cueId,
      classified_speaker: null,
      speaker_gender: 'unknown',
      addressee: null,
      addressee_gender: 'unknown',
      label_confidence: null,
      label_source: 'manual',
    }));
    setIsBulkApplying(true);
    try {
      const res = await api.patchCueLabels(currentProject.id, {
        patches,
        mark_manual: true,
      });
      setDrafts((prev) => {
        const next = new Map(prev);
        for (const id of nonLockedSelectedIds) next.delete(id);
        return next;
      });
      addToast('success', t('speakerBulkUpdatedToast', { count: res.updated_count }));
    } catch (err) {
      addToast('error', formatUserError(err));
    } finally {
      setIsBulkApplying(false);
    }
  };

  const handleClearAiLabels = () => {
    if (!currentProject || isClearing) return;
    requestConfirm({
      title: t('speakerClearAiConfirmTitle'),
      message: t('speakerClearAiConfirmMsg'),
      confirmLabel: t('speakerClearAiBtn'),
      destructive: true,
      onConfirm: async () => {
        setIsClearing(true);
        try {
          const res = await api.clearCueLabels(currentProject.id, { ai_only: true });
          addToast('success', t('speakerClearAiSuccess', { count: res.updated_count }));
        } catch (err) {
          addToast('error', formatUserError(err));
        } finally {
          setIsClearing(false);
        }
      },
    });
  };

  const handleApproveAndProceed = async () => {
    if (!currentProject || isSaving) return;
    const lockedSet = new Set(
      cues.filter((c) => c.review_status === 'locked').map((c) => c.id)
    );
    const patches: CueLabelPatchItem[] = [];
    for (const [cueId, d] of drafts.entries()) {
      if (lockedSet.has(cueId)) continue;
      patches.push({
        cue_id: cueId,
        classified_speaker: d.classified_speaker.trim() || null,
        speaker_gender: d.speaker_gender,
        addressee: d.addressee.trim() || null,
        addressee_gender: d.addressee_gender,
        label_source: 'manual',
      });
    }

    setIsSaving(true);
    try {
      if (patches.length > 0) {
        await api.patchCueLabels(currentProject.id, {
          patches,
          mark_manual: true,
        });
        setDrafts(new Map());
      }
      addToast('success', t('speakerApprovedToast'));
      onClose();
      onProceedToTranslation?.();
    } catch (err) {
      addToast('error', formatUserError(err));
    } finally {
      setIsSaving(false);
    }
  };

  const handleSkipToTranslation = () => {
    onClose();
    onProceedToTranslation?.();
  };

  if (!isOpen) return null;

  const activeModelSummary = `${activeConfig.provider} / ${activeConfig.model || 'default'}`;
  const showEmptyGuidance =
    !isRunning && !runError && !stats.anyMetadata && !allowManualFromEmpty && cues.length > 0;
  const selectableVisibleCount = filteredCues.filter((c) => c.review_status !== 'locked').length;
  const allVisibleSelected =
    selectableVisibleCount > 0 &&
    filteredCues
      .filter((c) => c.review_status !== 'locked')
      .every((c) => selectedIds.has(c.id));

  const progressPct = projectProgress
    ? Math.round(Math.max(0, Math.min(1, projectProgress.progress)) * 100)
    : 0;
  const progressUnknown = projectProgress
    ? Math.max(0, projectProgress.eligible_cues - projectProgress.classified_cues)
    : stats.unknown;

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-3 sm:p-4"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="speaker-review-modal-title"
        onClick={(e) => e.stopPropagation()}
        className="max-w-6xl w-full h-[86vh] bg-studio-surface border border-studio-border rounded-xl flex flex-col overflow-hidden shadow-2xl"
      >
        {/* 1. Header */}
        <header className="flex items-center justify-between gap-3 px-4 py-3 bg-studio-elevated border-b border-studio-border shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-control bg-accent-soft border border-accent-primary/35 flex items-center justify-center text-accent-primary shrink-0">
              <Users className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h2
                id="speaker-review-modal-title"
                className="text-sm font-semibold text-studio-primary truncate"
              >
                {t('speakerReviewTitle')}
              </h2>
              <p className="text-[11px] text-studio-secondary truncate">
                {t('speakerReviewSubtitle')}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <div className="hidden sm:flex items-center gap-1.5 text-[11px]">
              <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-badge bg-status-success/12 border border-status-success/35 text-status-success font-medium">
                <span>{t('speakerStatAssigned')}</span>
                <span dir="ltr" className="font-mono tabular-nums ltr-isolated font-semibold">
                  {stats.assigned}
                </span>
              </span>
              <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-badge bg-studio-canvas border border-studio-border text-studio-secondary font-medium">
                <span>{t('speakerStatUnknown')}</span>
                <span dir="ltr" className="font-mono tabular-nums ltr-isolated font-semibold">
                  {stats.unknown}
                </span>
              </span>
              <span
                className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-badge border font-medium ${
                  stats.conflicts > 0
                    ? 'bg-status-warning/15 border-status-warning/45 text-status-warning'
                    : 'bg-studio-canvas border-studio-border-subtle text-studio-muted'
                }`}
              >
                <span>{t('speakerStatConflicts')}</span>
                <span dir="ltr" className="font-mono tabular-nums ltr-isolated font-semibold">
                  {stats.conflicts}
                </span>
              </span>
            </div>

            <button
              type="button"
              onClick={onClose}
              aria-label={t('closeBtn')}
              className="p-1.5 rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </header>

        {/* 2. Collapsible PrePassRunBar */}
        <section className="bg-studio-canvas border-b border-studio-border-subtle shrink-0">
          <div className="flex items-center justify-between gap-2 px-4 py-2">
            <div className="flex items-center gap-2 min-w-0">
              <button
                type="button"
                onClick={() => setIsRunBarExpanded((v) => !v)}
                aria-expanded={isRunBarExpanded}
                className="inline-flex items-center gap-1.5 text-xs font-semibold text-studio-primary hover:text-accent-primary transition-colors"
              >
                <Sparkles className="w-3.5 h-3.5 text-accent-primary shrink-0" />
                <span>{t('speakerPrePassBarTitle')}</span>
                {isRunBarExpanded ? (
                  <ChevronUp className="w-3.5 h-3.5 text-studio-secondary" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5 text-studio-secondary" />
                )}
              </button>
              <span
                title={activeModelSummary}
                className="hidden md:inline-flex items-center gap-1 px-2 py-0.5 rounded-badge bg-studio-elevated border border-studio-border-subtle text-[11px] text-studio-secondary truncate max-w-[280px]"
              >
                {(() => {
                  const token = '__SUBNOVA_MODEL__';
                  const parts = t('speakerTranslatingWithBadge', { model: token }).split(token);
                  return (
                    <>
                      {parts[0] && <span className="shrink-0">{parts[0].trimEnd()}</span>}
                      <bdi dir="ltr" className="truncate">
                        {activeModelSummary}
                      </bdi>
                      {parts[1] && <span className="shrink-0">{parts[1].trimStart()}</span>}
                    </>
                  );
                })()}
              </span>
            </div>

            <div className="flex items-center gap-2 shrink-0">
              {!isRunBarExpanded && !isRunning && (
                <button
                  type="button"
                  onClick={handleRunPrePass}
                  disabled={!currentProject || cues.length === 0}
                  className="px-2.5 py-1 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-45 text-accent-ink font-semibold text-[11px] inline-flex items-center gap-1.5 transition-colors"
                >
                  <Play className="w-3 h-3 fill-current" />
                  <span>{t('speakerRunPrePass')}</span>
                </button>
              )}
              {isRunning && (
                <button
                  type="button"
                  onClick={handleCancelPrePass}
                  disabled={isCancelling}
                  className="px-2.5 py-1 rounded-control bg-status-danger/15 hover:bg-status-danger/25 border border-status-danger/50 text-status-danger font-semibold text-[11px] inline-flex items-center gap-1.5 transition-colors"
                >
                  {isCancelling ? (
                    <Loader2 className="w-3 h-3 animate-spin" />
                  ) : (
                    <Square className="w-3 h-3 fill-current" />
                  )}
                  <span>{t('speakerCancelPrePass')}</span>
                </button>
              )}
            </div>
          </div>

          {isRunBarExpanded && (
            <div className="px-4 pb-3 pt-1 flex flex-wrap items-center justify-between gap-2.5 border-t border-studio-border-subtle/60">
              {/* Isolated Model Mode Segmented Toggle + Separate Selectors */}
              <div className="flex flex-wrap items-center gap-2 min-w-0">
                <div
                  role="group"
                  aria-label={t('speakerPrePassBarTitle')}
                  className="inline-flex items-center p-0.5 rounded-control bg-studio-elevated border border-studio-border"
                >
                  <button
                    type="button"
                    disabled={isRunning}
                    onClick={() => setUseSeparateModel(false)}
                    className={`px-2.5 py-1 rounded-badge text-[11px] font-medium transition-colors ${
                      !useSeparateModel
                        ? 'bg-accent-soft text-accent-primary font-semibold'
                        : 'text-studio-secondary hover:text-studio-primary'
                    }`}
                  >
                    {t('speakerUseActiveModel')}
                  </button>
                  <button
                    type="button"
                    disabled={isRunning}
                    onClick={() => setUseSeparateModel(true)}
                    className={`px-2.5 py-1 rounded-badge text-[11px] font-medium transition-colors ${
                      useSeparateModel
                        ? 'bg-accent-indigo-soft text-accent-indigo font-semibold'
                        : 'text-studio-secondary hover:text-studio-primary'
                    }`}
                  >
                    {t('speakerUseSeparateModel')}
                  </button>
                </div>

                {useSeparateModel && (
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <select
                      aria-label={t('speakerSeparateProvider')}
                      disabled={isRunning}
                      value={sepProvider}
                      onChange={(e) =>
                        setSepProvider(e.target.value as TranslationConfig['provider'])
                      }
                      className="h-7 px-2 rounded-control bg-studio-elevated border border-studio-border focus:border-accent-indigo text-[11px] text-studio-primary outline-none"
                    >
                      {PROVIDER_OPTIONS.map((p) => (
                        <option key={p.id} value={p.id}>
                          {t(p.labelKey)}
                        </option>
                      ))}
                    </select>

                    {sepModels.length > 0 ? (
                      <select
                        aria-label={t('speakerSeparateModel')}
                        disabled={isRunning}
                        value={sepModel}
                        onChange={(e) => setSepModel(e.target.value)}
                        className="h-7 max-w-[220px] px-2 rounded-control bg-studio-elevated border border-studio-border focus:border-accent-indigo text-[11px] text-studio-primary outline-none"
                      >
                        {!sepModels.includes(sepModel) && sepModel && (
                          <option value={sepModel}>{sepModel}</option>
                        )}
                        {sepModels.map((m) => (
                          <option key={m} value={m}>
                            {m}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <input
                        type="text"
                        dir="ltr"
                        aria-label={t('speakerSeparateModel')}
                        disabled={isRunning}
                        value={sepModel}
                        onChange={(e) => setSepModel(e.target.value)}
                        placeholder={t('speakerModelPlaceholder')}
                        className="h-7 w-44 px-2 rounded-control bg-studio-elevated border border-studio-border focus:border-accent-indigo text-[11px] text-studio-primary placeholder:text-studio-muted outline-none ltr-isolated"
                      />
                    )}

                    <button
                      type="button"
                      disabled={isRunning || sepLoadingModels}
                      onClick={() => void fetchSeparateModels(sepProvider)}
                      title={t('speakerRefreshModels')}
                      aria-label={t('speakerRefreshModels')}
                      className="h-7 w-7 flex items-center justify-center rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-secondary hover:text-studio-primary transition-colors disabled:opacity-45"
                    >
                      <RefreshCw
                        className={`w-3.5 h-3.5 ${sepLoadingModels ? 'animate-spin' : ''}`}
                      />
                    </button>

                    {sepModelError && (
                      <span
                        role="alert"
                        className="text-[11px] text-status-danger inline-flex items-center gap-1"
                      >
                        <AlertTriangle className="w-3 h-3 shrink-0" />
                        <span>{sepModelError}</span>
                      </span>
                    )}
                  </div>
                )}
              </div>

              {/* Options Popover + Run / Cancel CTA */}
              <div className="flex items-center gap-2 shrink-0 relative">
                <button
                  type="button"
                  disabled={isRunning}
                  onClick={() => setShowOptionsPopover((v) => !v)}
                  aria-expanded={showOptionsPopover}
                  className={`h-7 px-2.5 rounded-control border text-[11px] font-medium inline-flex items-center gap-1.5 transition-colors ${
                    showOptionsPopover
                      ? 'bg-accent-soft border-accent-primary text-accent-primary'
                      : 'bg-studio-elevated border-studio-border text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
                  }`}
                >
                  <SlidersHorizontal className="w-3 h-3" />
                  <span>{t('speakerAdvancedOptions')}</span>
                </button>

                {showOptionsPopover && (
                  <div className="absolute top-full end-0 mt-1.5 z-30 w-72 p-3 rounded-panel bg-studio-elevated border border-studio-border shadow-2xl space-y-2.5 text-xs">
                    <div className="flex items-center justify-between gap-2">
                      <label htmlFor="spk-chunk-size" className="text-studio-secondary">
                        {t('speakerChunkSize')}
                      </label>
                      <div className="flex items-center gap-2">
                        <input
                          id="spk-chunk-size"
                          type="range"
                          min={20}
                          max={40}
                          step={2}
                          value={chunkSize}
                          onChange={(e) => setChunkSize(Number(e.target.value))}
                          className="w-24 accent-accent-primary"
                        />
                        <span
                          dir="ltr"
                          className="w-7 text-end font-mono tabular-nums ltr-isolated text-studio-primary font-semibold"
                        >
                          {chunkSize}
                        </span>
                      </div>
                    </div>

                    <div className="flex items-center justify-between gap-2">
                      <label htmlFor="spk-conf-threshold" className="text-studio-secondary">
                        {t('speakerConfidenceThreshold')}
                      </label>
                      <div className="flex items-center gap-2">
                        <input
                          id="spk-conf-threshold"
                          type="range"
                          min={0.5}
                          max={0.95}
                          step={0.05}
                          value={confidenceThreshold}
                          onChange={(e) => setConfidenceThreshold(Number(e.target.value))}
                          className="w-24 accent-accent-primary"
                        />
                        <span
                          dir="ltr"
                          className="w-9 text-end font-mono tabular-nums ltr-isolated text-studio-primary font-semibold"
                        >
                          {Math.round(confidenceThreshold * 100)}%
                        </span>
                      </div>
                    </div>

                    <div className="pt-2 border-t border-studio-border-subtle space-y-1.5">
                      <label className="flex items-center gap-2 cursor-pointer text-[11px] text-studio-primary">
                        <input
                          type="checkbox"
                          checked={overwriteExisting}
                          onChange={(e) => setOverwriteExisting(e.target.checked)}
                          className="rounded-badge border-studio-border bg-studio-canvas accent-accent-primary"
                        />
                        <span>{t('speakerOverwriteExisting')}</span>
                      </label>
                      <label className="flex items-center gap-2 cursor-pointer text-[11px] text-studio-primary">
                        <input
                          type="checkbox"
                          checked={overwriteManual}
                          onChange={(e) => setOverwriteManual(e.target.checked)}
                          className="rounded-badge border-studio-border bg-studio-canvas accent-status-warning"
                        />
                        <span>{t('speakerOverwriteManual')}</span>
                      </label>
                      {overwriteManual && (
                        <div className="p-2 rounded-control bg-status-warning/12 border border-status-warning/40 text-[11px] text-status-warning flex items-start gap-1.5">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                          <span>{t('speakerOverwriteManualWarn')}</span>
                        </div>
                      )}
                    </div>
                  </div>
                )}

                {!isRunning ? (
                  <button
                    type="button"
                    onClick={handleRunPrePass}
                    disabled={!currentProject || cues.length === 0}
                    className="h-7 px-3 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-45 text-accent-ink font-semibold text-xs inline-flex items-center gap-1.5 transition-colors"
                  >
                    <Play className="w-3 h-3 fill-current" />
                    <span>{t('speakerRunPrePass')}</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={handleCancelPrePass}
                    disabled={isCancelling}
                    className="h-7 px-3 rounded-control bg-status-danger hover:bg-status-danger/90 disabled:opacity-50 text-white font-semibold text-xs inline-flex items-center gap-1.5 transition-colors"
                  >
                    {isCancelling ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <Square className="w-3 h-3 fill-current" />
                    )}
                    <span>{t('speakerCancelPrePass')}</span>
                  </button>
                )}
              </div>
            </div>
          )}

          {/* Determinate Progress Strip */}
          {projectProgress &&
            (isRunning || projectProgress.status === 'completed') &&
            projectProgress.total_chunks > 0 && (
              <div className="px-4 pb-2.5 space-y-1">
                <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-studio-secondary">
                  <div className="flex items-center gap-2">
                    {isRunning && <Loader2 className="w-3 h-3 animate-spin text-accent-primary" />}
                    <span className="font-medium text-studio-primary">
                      {t('speakerProgressChunks', {
                        done: projectProgress.completed_chunks,
                        total: projectProgress.total_chunks,
                      })}
                    </span>
                    <span className="text-studio-muted">·</span>
                    <span className="text-status-success">
                      {t('speakerProgressClassified', { count: projectProgress.classified_cues })}
                    </span>
                    <span className="text-studio-muted">·</span>
                    <span>{t('speakerProgressUnknown', { count: progressUnknown })}</span>
                  </div>
                  <span
                    dir="ltr"
                    className="font-mono tabular-nums ltr-isolated text-accent-primary font-semibold"
                  >
                    {progressPct}%
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-studio-elevated overflow-hidden">
                  <div
                    className={`h-full transition-[width] duration-200 ${
                      projectProgress.status === 'completed'
                        ? 'bg-status-success'
                        : 'bg-accent-primary'
                    }`}
                    style={{ width: `${progressPct}%` }}
                  />
                </div>
              </div>
            )}
        </section>

        {/* Error Banner (preserves already-completed chunks below) */}
        {runError && (
          <div className="px-4 py-2.5 bg-status-danger/12 border-b border-status-danger/40 flex flex-wrap items-center justify-between gap-2 text-xs shrink-0">
            <div className="flex items-start gap-2 min-w-0">
              <AlertTriangle className="w-4 h-4 text-status-danger shrink-0 mt-0.5" />
              <div className="min-w-0">
                <p className="font-semibold text-status-danger">{t('speakerErrorTitle')}</p>
                <p className="text-[11px] text-studio-primary/90 break-words">
                  {runError} — {t('speakerErrorPreservedHint')}
                </p>
              </div>
            </div>
            <div className="flex items-center gap-1.5 shrink-0 flex-wrap">
              <button
                type="button"
                onClick={handleRunPrePass}
                className="px-2.5 py-1 rounded-control bg-status-danger hover:bg-status-danger/90 text-white font-semibold text-[11px] inline-flex items-center gap-1 transition-colors"
              >
                <RotateCcw className="w-3 h-3" />
                <span>{t('speakerErrorRetry')}</span>
              </button>
              <button
                type="button"
                onClick={() =>
                  window.dispatchEvent(new CustomEvent('subnova:open-provider-settings'))
                }
                className="px-2.5 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary text-[11px] font-medium inline-flex items-center gap-1 transition-colors"
              >
                <Settings2 className="w-3 h-3" />
                <span>{t('speakerErrorOpenSettings')}</span>
              </button>
              {useSeparateModel && (
                <button
                  type="button"
                  onClick={() => {
                    setUseSeparateModel(false);
                    setLocalError(null);
                  }}
                  className="px-2.5 py-1 rounded-control bg-accent-soft hover:bg-accent-primary/20 border border-accent-primary/40 text-accent-primary text-[11px] font-semibold transition-colors"
                >
                  {t('speakerUseActiveModel')}
                </button>
              )}
            </div>
          </div>
        )}

        {/* 3. ReviewFilterBar */}
        {!showEmptyGuidance && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2 bg-studio-elevated/60 border-b border-studio-border-subtle shrink-0">
            <div className="flex items-center gap-1.5 flex-wrap">
              {(
                [
                  { id: 'all', label: t('speakerFilterAll'), count: stats.total },
                  { id: 'unknown', label: t('speakerFilterUnknown'), count: stats.unknown },
                  { id: 'assigned', label: t('speakerFilterAssigned'), count: stats.assigned },
                  { id: 'conflicts', label: t('speakerFilterConflicts'), count: stats.conflicts },
                ] as Array<{ id: ReviewFilter; label: string; count: number }>
              ).map((pill) => {
                const active = filter === pill.id;
                const isConflictAlert = pill.id === 'conflicts' && pill.count > 0;
                return (
                  <button
                    key={pill.id}
                    type="button"
                    onClick={() => setFilter(pill.id)}
                    className={`px-2.5 py-1 rounded-badge text-[11px] font-medium inline-flex items-center gap-1.5 border transition-colors ${
                      active
                        ? isConflictAlert
                          ? 'bg-status-warning/20 border-status-warning text-status-warning font-semibold'
                          : 'bg-accent-soft border-accent-primary text-accent-primary font-semibold'
                        : isConflictAlert
                          ? 'bg-status-warning/10 border-status-warning/40 text-status-warning hover:bg-status-warning/15'
                          : 'bg-studio-surface border-studio-border-subtle text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
                    }`}
                  >
                    <span>{pill.label}</span>
                    <span dir="ltr" className="font-mono tabular-nums text-[10px] ltr-isolated">
                      {pill.count}
                    </span>
                  </button>
                );
              })}
            </div>

            <div className="flex items-center gap-2 min-w-0 flex-1 sm:flex-initial justify-end">
              <div className="flex items-center gap-1.5 bg-studio-canvas border border-studio-border focus-within:border-accent-primary rounded-control px-2.5 py-1 w-full sm:w-60">
                <Search className="w-3.5 h-3.5 text-studio-secondary shrink-0" />
                <input
                  type="search"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  placeholder={t('speakerSearchPlaceholder')}
                  aria-label={t('speakerSearchPlaceholder')}
                  className="bg-transparent text-xs text-studio-primary placeholder:text-studio-muted outline-none w-full min-w-0"
                />
                {search && (
                  <button
                    type="button"
                    onClick={() => setSearch('')}
                    aria-label={t('clearSearchAria')}
                    className="text-studio-secondary hover:text-studio-primary"
                  >
                    <X className="w-3 h-3" />
                  </button>
                )}
              </div>
              <span className="hidden xl:inline text-[10px] text-studio-muted shrink-0">
                {t('speakerKeyboardHint')}
              </span>
            </div>
          </div>
        )}

        {/* 4. Body: Empty Guidance OR Virtualized Cue Table */}
        <div className="flex-1 min-h-0 flex flex-col overflow-hidden bg-studio-surface">
          {showEmptyGuidance ? (
            <div className="flex-1 flex items-center justify-center p-6">
              <div className="max-w-md w-full rounded-xl bg-studio-elevated border border-studio-border p-6 text-center space-y-4">
                <div className="w-11 h-11 mx-auto rounded-panel bg-accent-soft border border-accent-primary/40 flex items-center justify-center text-accent-primary">
                  <Sparkles className="w-5 h-5" />
                </div>
                <div className="space-y-1.5">
                  <h3 className="text-sm font-semibold text-studio-primary">
                    {t('speakerEmptyTitle')}
                  </h3>
                  <p className="text-xs text-studio-secondary leading-relaxed">
                    {t('speakerEmptyDesc')}
                  </p>
                </div>
                <div className="flex flex-col sm:flex-row items-center justify-center gap-2 pt-1">
                  <button
                    type="button"
                    onClick={handleRunPrePass}
                    disabled={!currentProject || cues.length === 0}
                    className="w-full sm:w-auto px-4 py-2 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-45 text-accent-ink font-semibold text-xs inline-flex items-center justify-center gap-1.5 transition-colors"
                  >
                    <Play className="w-3.5 h-3.5 fill-current" />
                    <span>{t('speakerEmptyRunCta')}</span>
                  </button>
                  <button
                    type="button"
                    onClick={handleSkipToTranslation}
                    className="w-full sm:w-auto px-3.5 py-2 rounded-control bg-studio-canvas hover:bg-studio-hover border border-studio-border text-studio-primary text-xs font-medium transition-colors"
                  >
                    {t('speakerEmptySkipCta')}
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => setAllowManualFromEmpty(true)}
                  className="text-[11px] text-studio-secondary hover:text-accent-primary underline-offset-2 hover:underline transition-colors"
                >
                  {t('speakerEmptyManualCta')}
                </button>
              </div>
            </div>
          ) : (
            <div className="flex-1 min-h-0 flex flex-col overflow-x-auto overflow-y-hidden">
              <div className="min-w-[960px] flex-1 min-h-0 flex flex-col">
                {/* Sticky Table Header */}
                <div className="grid grid-cols-[34px_50px_minmax(170px,1.35fr)_minmax(132px,0.95fr)_116px_22px_minmax(132px,0.95fr)_116px_96px] items-center gap-2 px-3 py-2 bg-studio-elevated border-b border-studio-border text-[11px] font-semibold text-studio-secondary select-none shrink-0">
                  <div className="flex items-center justify-center">
                    <input
                      type="checkbox"
                      aria-label={t('speakerSelectAllVisibleAria')}
                      checked={allVisibleSelected}
                      disabled={selectableVisibleCount === 0}
                      onChange={handleToggleSelectAllVisible}
                      className="w-3.5 h-3.5 rounded-badge border-studio-border bg-studio-canvas accent-accent-primary cursor-pointer disabled:opacity-40"
                    />
                  </div>
                  <div dir="ltr" className="text-center font-mono ltr-isolated">
                    #
                  </div>
                  <div>{t('speakerColSource')}</div>
                  <div>{t('speakerColSpeaker')}</div>
                  <div className="text-center">{t('speakerColSpeakerGender')}</div>
                  <div />
                  <div>{t('speakerColAddressee')}</div>
                  <div className="text-center">{t('speakerColAddresseeGender')}</div>
                  <div className="text-end">{t('speakerColMeta')}</div>
                </div>

                {/* Virtualized Rows or Filter-Empty State */}
                {filteredCues.length === 0 ? (
                  <div className="flex-1 flex flex-col items-center justify-center gap-3 p-8 text-center">
                    <p className="text-xs font-medium text-studio-secondary">
                      {t('speakerFilterEmptyTitle')}
                    </p>
                    <button
                      type="button"
                      onClick={() => {
                        setFilter('all');
                        setSearch('');
                      }}
                      className="px-3 py-1.5 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-accent-primary text-xs font-medium transition-colors"
                    >
                      {t('speakerResetFilter')}
                    </button>
                  </div>
                ) : (
                  <div ref={listParentRef} className="flex-1 overflow-y-auto relative">
                    <div
                      style={{
                        height: `${rowVirtualizer.getTotalSize()}px`,
                        width: '100%',
                        position: 'relative',
                      }}
                    >
                      {rowVirtualizer.getVirtualItems().map((virtualRow) => {
                        const cue = filteredCues[virtualRow.index];
                        if (!cue) return null;
                        return (
                          <SpeakerReviewRow
                            key={cue.id}
                            cue={cue}
                            draft={drafts.get(cue.id)}
                            rowIndex={virtualRow.index}
                            virtualStart={virtualRow.start}
                            isSelected={selectedIds.has(cue.id)}
                            isFocused={focusedRowIndex === virtualRow.index}
                            confidenceThreshold={confidenceThreshold}
                            bibleConflict={getCueBibleConflict(cue, bibleLookup)}
                            datalistId={DATALIST_ID}
                            sourceDir={sourceDir}
                            onToggleSelect={handleToggleSelect}
                            onFocusRow={setFocusedRowIndex}
                            onChangeDraft={handleChangeDraft}
                          />
                        );
                      })}
                    </div>
                  </div>
                )}
              </div>
            </div>
          )}
        </div>

        {/* Shared Character / Speaker Datalist */}
        <datalist id={DATALIST_ID}>
          {speakerSuggestions.map((name) => (
            <option key={name} value={name} />
          ))}
        </datalist>

        {/* 5. Sticky BulkAssignBar (when 1+ non-locked rows are checked) */}
        {nonLockedSelectedIds.length > 0 && (
          <div className="px-4 py-2 bg-studio-elevated border-t border-accent-primary/40 flex flex-wrap items-center justify-between gap-2 text-xs shrink-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="px-2 py-0.5 rounded-badge bg-accent-soft text-accent-primary font-semibold text-[11px] tabular-nums">
                {t('speakerBulkSelected', { count: nonLockedSelectedIds.length })}
              </span>

              <input
                type="text"
                list={DATALIST_ID}
                value={bulkSpeaker}
                onChange={(e) => setBulkSpeaker(e.target.value)}
                placeholder={t('speakerInputPlaceholder')}
                className="h-7 w-32 px-2 rounded-control bg-studio-canvas border border-studio-border focus:border-accent-primary text-xs text-studio-primary placeholder:text-studio-muted outline-none"
              />
              <div className="inline-flex rounded-control border border-studio-border bg-studio-canvas overflow-hidden">
                {GENDER_CHOICES.map((g) => (
                  <button
                    key={`bsg-${g}`}
                    type="button"
                    onClick={() => setBulkSpeakerGender((prev) => (prev === g ? '' : g))}
                    className={`w-6 h-7 text-[11px] border-e last:border-e-0 border-studio-border-subtle transition-colors ${
                      bulkSpeakerGender === g
                        ? 'bg-accent-soft text-accent-primary font-semibold'
                        : 'text-studio-muted hover:text-studio-primary'
                    }`}
                  >
                    {formatGenderShort(g, locale)}
                  </button>
                ))}
              </div>

              <input
                type="text"
                list={DATALIST_ID}
                value={bulkAddressee}
                onChange={(e) => setBulkAddressee(e.target.value)}
                placeholder={t('speakerAddresseePlaceholder')}
                className="h-7 w-32 px-2 rounded-control bg-studio-canvas border border-studio-border focus:border-accent-primary text-xs text-studio-primary placeholder:text-studio-muted outline-none"
              />
              <div className="inline-flex rounded-control border border-studio-border bg-studio-canvas overflow-hidden">
                {GENDER_CHOICES.map((g) => (
                  <button
                    key={`bag-${g}`}
                    type="button"
                    onClick={() => setBulkAddresseeGender((prev) => (prev === g ? '' : g))}
                    className={`w-6 h-7 text-[11px] border-e last:border-e-0 border-studio-border-subtle transition-colors ${
                      bulkAddresseeGender === g
                        ? 'bg-accent-indigo-soft text-accent-indigo font-semibold'
                        : 'text-studio-muted hover:text-studio-primary'
                    }`}
                  >
                    {formatGenderShort(g, locale)}
                  </button>
                ))}
              </div>

              <button
                type="button"
                disabled={
                  isBulkApplying ||
                  (!bulkSpeaker.trim() &&
                    !bulkSpeakerGender &&
                    !bulkAddressee.trim() &&
                    !bulkAddresseeGender)
                }
                onClick={handleBulkApply}
                className="h-7 px-3 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-40 text-accent-ink font-semibold text-[11px] inline-flex items-center gap-1 transition-colors"
              >
                {isBulkApplying ? (
                  <Loader2 className="w-3 h-3 animate-spin" />
                ) : (
                  <Check className="w-3 h-3" />
                )}
                <span>{t('speakerBulkApply')}</span>
              </button>
            </div>

            <div className="flex items-center gap-1.5 flex-wrap">
              <button
                type="button"
                onClick={handleBulkSelectSameSpeaker}
                className="h-7 px-2.5 rounded-control bg-studio-canvas hover:bg-studio-hover border border-studio-border text-studio-primary text-[11px] font-medium transition-colors"
              >
                {t('speakerBulkSelectSame')}
              </button>
              <button
                type="button"
                disabled={isBulkApplying}
                onClick={handleBulkResetUnknown}
                className="h-7 px-2.5 rounded-control bg-studio-canvas hover:bg-status-warning/15 border border-studio-border hover:border-status-warning/40 text-studio-secondary hover:text-status-warning text-[11px] font-medium transition-colors"
              >
                {t('speakerBulkResetUnknown')}
              </button>
              <button
                type="button"
                onClick={() => setSelectedIds(new Set())}
                aria-label={t('speakerBulkClearSelection')}
                className="h-7 w-7 flex items-center justify-center rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}

        {/* 6. Footer */}
        <footer className="px-4 py-3 bg-studio-elevated border-t border-studio-border flex flex-wrap items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={!currentProject || isClearing || !stats.anyMetadata}
              onClick={handleClearAiLabels}
              className="px-3 py-1.5 rounded-control bg-studio-canvas hover:bg-status-danger/15 disabled:opacity-40 border border-studio-border hover:border-status-danger/45 text-studio-secondary hover:text-status-danger text-xs font-medium inline-flex items-center gap-1.5 transition-colors"
            >
              {isClearing ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Trash2 className="w-3.5 h-3.5" />
              )}
              <span>{t('speakerClearAiBtn')}</span>
            </button>

            {drafts.size > 0 && (
              <span className="px-2 py-0.5 rounded-badge bg-accent-indigo-soft border border-accent-indigo/35 text-accent-indigo text-[11px] font-medium tabular-nums">
                {t('speakerDirtyBadge', { count: drafts.size })}
              </span>
            )}
          </div>

          <div className="flex items-center gap-2 flex-wrap">
            <button
              type="button"
              onClick={handleSkipToTranslation}
              className="px-3.5 py-1.5 rounded-control bg-studio-canvas hover:bg-studio-hover border border-studio-border text-studio-secondary hover:text-studio-primary text-xs font-medium transition-colors"
            >
              {t('speakerSkipFooterBtn')}
            </button>
            <button
              type="button"
              disabled={!currentProject || isSaving}
              onClick={handleApproveAndProceed}
              className="px-4 py-1.5 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-45 text-accent-ink font-semibold text-xs inline-flex items-center gap-1.5 transition-colors"
            >
              {isSaving ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Check className="w-3.5 h-3.5" />
              )}
              <span>{t('speakerApproveFooterBtn')}</span>
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
};
