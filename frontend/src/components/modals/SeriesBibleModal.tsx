import React, { useEffect, useMemo, useState } from 'react';
import {
  BookOpen,
  X,
  Plus,
  Trash2,
  Link2,
  Unlink,
  Lock,
  Unlock,
  Save,
  UserPlus,
  CheckCircle2,
  Loader2,
  Download,
  Users,
  Mic,
} from 'lucide-react';
import { api } from '../../services/api';
import { CharacterCard, SeriesBible, WorkSummary } from '../../core/types';
import { useProjectStore } from '../../store/projectStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';

interface Props {
  isOpen: boolean;
  onClose: () => void;
}

const EMPTY_CHAR_DRAFT = {
  id: '' as string,
  name: '',
  arabic_name: '',
  aliases: '',
  gender: 'unknown',
  pronoun_lock: '',
  speech_register: 'casual',
  addressing_notes: '',
  relationship_notes: '',
  is_locked: true,
};

export const SeriesBibleModal: React.FC<Props> = ({ isOpen, onClose }) => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const addToast = useToastStore((s) => s.addToast);
  const requestConfirm = useToastStore((s) => s.requestConfirm);
  const currentProject = useProjectStore((s) => s.currentProject);
  const cues = useProjectStore((s) => s.cues);
  const setProject = useProjectStore((s) => s.setProject);
  const openSpeakerReviewModal = useProjectStore((s) => s.openSpeakerReviewModal);

  const [bibles, setBibles] = useState<SeriesBible[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [isLoading, setIsLoading] = useState(false);
  const [isSaving, setIsSaving] = useState(false);

  // Create bible form
  const [isCreating, setIsCreating] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newArabicTitle, setNewArabicTitle] = useState('');
  const [newFormality, setNewFormality] = useState('formal');
  const [newWorldNotes, setNewWorldNotes] = useState('');

  // Edit active bible fields
  const [editTitle, setEditTitle] = useState('');
  const [editArabicTitle, setEditArabicTitle] = useState('');
  const [editFormality, setEditFormality] = useState('casual');
  const [editWorldNotes, setEditWorldNotes] = useState('');

  // Character card editor
  const [charDraft, setCharDraft] = useState(EMPTY_CHAR_DRAFT);
  const [showCharForm, setShowCharForm] = useState(false);

  // Import from Works Archive
  const [showImportWork, setShowImportWork] = useState(false);
  const [archiveWorks, setArchiveWorks] = useState<WorkSummary[]>([]);
  const [importWorkId, setImportWorkId] = useState('');
  const [bindOnImport, setBindOnImport] = useState(true);
  const [isImportingWork, setIsImportingWork] = useState(false);

  // Speaker Diarization & Character Mapper
  const [isDiarizing, setIsDiarizing] = useState(false);
  const [isSavingSpeakerMap, setIsSavingSpeakerMap] = useState(false);
  const [speakerMapDraft, setSpeakerMapDraft] = useState<Record<string, string>>({});

  useEffect(() => {
    if (!isOpen) return;
    setSpeakerMapDraft({ ...(currentProject?.speaker_map || {}) });
  }, [isOpen, currentProject?.id, currentProject?.speaker_map]);

  const detectedSpeakers = useMemo(() => {
    const counts = new Map<string, number>();
    for (const cue of cues) {
      const tag = cue.speaker?.trim();
      if (tag) {
        counts.set(tag, (counts.get(tag) || 0) + 1);
      }
    }
    for (const tag of Object.keys(speakerMapDraft)) {
      const trimmed = tag.trim();
      if (trimmed && !counts.has(trimmed)) {
        counts.set(trimmed, 0);
      }
    }
    return Array.from(counts.entries()).sort(([a], [b]) => a.localeCompare(b));
  }, [cues, speakerMapDraft]);

  const activeBible = bibles.find((b) => b.id === selectedId) || null;
  const isBoundToCurrent = Boolean(
    currentProject && activeBible && currentProject.series_bible_id === activeBible.id
  );

  const loadBibles = async (preferredId?: string | null) => {
    setIsLoading(true);
    try {
      const res = await api.listSeriesBibles();
      const list = res.bibles || [];
      setBibles(list);
      const targetId =
        preferredId && list.some((b) => b.id === preferredId)
          ? preferredId
          : currentProject?.series_bible_id && list.some((b) => b.id === currentProject.series_bible_id)
            ? currentProject.series_bible_id
            : list[0]?.id ?? null;
      setSelectedId(targetId);
    } catch (e: any) {
      addToast('error', e?.message || t('seriesBibleLoadFailed'));
    } finally {
      setIsLoading(false);
    }
  };

  useEffect(() => {
    if (!isOpen) return;
    loadBibles(selectedId);
    api
      .listWorks()
      .then((res) => {
        const list = res.works || [];
        setArchiveWorks(list);
        const preferredWorkId =
          currentProject?.work_id && list.some((w) => w.id === currentProject.work_id)
            ? currentProject.work_id
            : list[0]?.id ?? '';
        setImportWorkId(preferredWorkId);
      })
      .catch(() => {});
  }, [isOpen, currentProject?.work_id]);

  useEffect(() => {
    if (!activeBible) return;
    setEditTitle(activeBible.title);
    setEditArabicTitle(activeBible.arabic_title || '');
    setEditFormality(activeBible.default_formality || 'casual');
    setEditWorldNotes(activeBible.world_notes || '');
    setShowCharForm(false);
    setCharDraft(EMPTY_CHAR_DRAFT);
  }, [activeBible?.id]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  const handleCreateBible = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newTitle.trim()) return;
    setIsSaving(true);
    try {
      const res = await api.createSeriesBible({
        title: newTitle.trim(),
        arabic_title: newArabicTitle.trim(),
        default_formality: newFormality,
        world_notes: newWorldNotes.trim(),
      });
      setIsCreating(false);
      setNewTitle('');
      setNewArabicTitle('');
      setNewWorldNotes('');
      await loadBibles(res.bible.id);
      addToast('success', res.bible.title);
    } catch (err: any) {
      addToast('error', err?.message || t('seriesBibleCreateFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  const handleSaveBible = async () => {
    if (!activeBible || !editTitle.trim()) return;
    setIsSaving(true);
    try {
      const res = await api.updateSeriesBible(activeBible.id, {
        title: editTitle.trim(),
        arabic_title: editArabicTitle.trim(),
        default_formality: editFormality,
        world_notes: editWorldNotes,
      });
      setBibles((prev) => prev.map((b) => (b.id === res.bible.id ? res.bible : b)));
      addToast('success', t('saved'));
    } catch (err: any) {
      addToast('error', err?.message || t('seriesBibleSaveFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  const handleDeleteBible = () => {
    if (!activeBible) return;
    const targetId = activeBible.id;
    requestConfirm({
      title: t('confirmDeleteTitle'),
      message: `${activeBible.title}`,
      destructive: true,
      onConfirm: async () => {
        setIsSaving(true);
        try {
          await api.deleteSeriesBible(targetId);
          if (currentProject && currentProject.series_bible_id === targetId) {
            setProject({ ...currentProject, series_bible_id: null });
          }
          await loadBibles(null);
        } catch (err: any) {
          addToast('error', err?.message || t('seriesBibleDeleteFailed'));
        } finally {
          setIsSaving(false);
        }
      },
    });
  };

  const handleBindToggle = async () => {
    if (!currentProject || !activeBible) return;
    const nextBibleId = isBoundToCurrent ? null : activeBible.id;
    setIsSaving(true);
    try {
      await api.bindProjectSeriesBible(currentProject.id, nextBibleId);
      setProject({ ...currentProject, series_bible_id: nextBibleId });
      addToast(
        'success',
        nextBibleId ? t('seriesBibleBoundActive') : t('seriesBibleUnbindProject')
      );
    } catch (err: any) {
      addToast('error', err?.message || t('seriesBibleBindFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  const handleEditCharacter = (card: CharacterCard) => {
    setCharDraft({
      id: card.id,
      name: card.name,
      arabic_name: card.arabic_name,
      aliases: (card.aliases || []).join(', '),
      gender: card.gender || 'unknown',
      pronoun_lock: card.pronoun_lock || '',
      speech_register: card.speech_register || 'casual',
      addressing_notes: card.addressing_notes || '',
      relationship_notes: card.relationship_notes || '',
      is_locked: card.is_locked,
    });
    setShowCharForm(true);
  };

  const handleSaveCharacter = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeBible || !charDraft.name.trim()) return;
    setIsSaving(true);
    try {
      const aliases = charDraft.aliases
        .split(/[,،]/)
        .map((s) => s.trim())
        .filter(Boolean);
      await api.upsertCharacterCard(activeBible.id, {
        id: charDraft.id || undefined,
        name: charDraft.name.trim(),
        arabic_name: charDraft.arabic_name.trim(),
        aliases,
        gender: charDraft.gender,
        pronoun_lock: charDraft.pronoun_lock.trim(),
        speech_register: charDraft.speech_register,
        addressing_notes: charDraft.addressing_notes.trim(),
        relationship_notes: charDraft.relationship_notes.trim(),
        is_locked: charDraft.is_locked,
      });
      setShowCharForm(false);
      setCharDraft(EMPTY_CHAR_DRAFT);
      await loadBibles(activeBible.id);
    } catch (err: any) {
      addToast('error', err?.message || t('seriesBibleCharSaveFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  const handleDeleteCharacter = async (charId: string) => {
    if (!activeBible) return;
    setIsSaving(true);
    try {
      await api.deleteCharacterCard(activeBible.id, charId);
      await loadBibles(activeBible.id);
    } catch (err: any) {
      addToast('error', err?.message || t('seriesBibleCharDeleteFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  const handleImportFromWork = async () => {
    if (!importWorkId) return;
    setIsImportingWork(true);
    try {
      const res = await api.importSeriesBibleFromWork({
        work_id: importWorkId,
        target_bible_id: activeBible?.id ?? null,
        bind_project_id: bindOnImport && currentProject ? currentProject.id : null,
      });
      if (res.bound_project_id && currentProject && currentProject.id === res.bound_project_id) {
        setProject({ ...currentProject, series_bible_id: res.bible.id });
      }
      setShowImportWork(false);
      await loadBibles(res.bible.id);
      addToast(
        'success',
        `${t('importFromWorkSuccess')}: ${res.characters_imported} ${t('importFromWorkImported')}, ${res.characters_updated} ${t('importFromWorkUpdated')}, ${res.characters_preserved} ${t('importFromWorkPreserved')}`
      );
    } catch (err: any) {
      addToast('error', err?.message || t('taskFailed'));
    } finally {
      setIsImportingWork(false);
    }
  };

  const handleRunDiarization = async () => {
    if (!currentProject) return;
    if (!currentProject.media_path) {
      addToast('warning', t('diarizeNoMedia'));
      return;
    }
    setIsDiarizing(true);
    try {
      const res = await api.diarizeProject(currentProject.id, {
        media_path: currentProject.media_path,
      });
      if (Array.isArray(res.cues)) {
        useProjectStore.setState((s) =>
          s.currentProject?.id === currentProject.id
            ? {
                cues: res.cues,
                currentProject: { ...s.currentProject, cues: res.cues },
              }
            : s
        );
      }
      addToast(
        'success',
        t('diarizeSuccessToast', {
          count: res.assigned_cues,
          clusters: res.clusters.length,
        })
      );
    } catch (err: any) {
      addToast('error', err?.message || t('taskFailed'));
    } finally {
      setIsDiarizing(false);
    }
  };

  const handleSaveSpeakerMap = async () => {
    if (!currentProject) return;
    setIsSavingSpeakerMap(true);
    const cleanedMap: Record<string, string> = {};
    for (const [tag, charName] of Object.entries(speakerMapDraft)) {
      const k = tag.trim();
      const v = charName.trim();
      if (k && v) {
        cleanedMap[k] = v;
      }
    }
    try {
      const res = await api.updateProjectSpeakerMap(currentProject.id, cleanedMap);
      const savedMap = res.speaker_map || cleanedMap;
      useProjectStore.getState().setSpeakerMap(savedMap);
      setSpeakerMapDraft(savedMap);
      addToast('success', t('speakerMapSavedToast'));
    } catch (err: any) {
      addToast('error', err?.message || t('taskFailed'));
    } finally {
      setIsSavingSpeakerMap(false);
    }
  };

  const genderLabel = (g: string) => {
    switch (g.toLowerCase()) {
      case 'male':
        return t('genderMale');
      case 'female':
        return t('genderFemale');
      case 'neutral':
        return t('genderNeutral');
      default:
        return t('genderUnknown');
    }
  };

  const formalityLabel = (val?: string | null) => {
    switch ((val || '').toLowerCase()) {
      case 'formal':
        return t('charFormFormal');
      case 'casual':
        return t('charFormCasual');
      case 'royal':
        return t('charFormRoyal');
      case 'military':
        return t('charFormMilitary');
      case 'polite':
        return t('charFormPolite');
      case 'archaic':
        return t('charFormArchaic');
      case 'stoic':
        return t('charFormStoic');
      case 'slang':
        return t('charFormSlang');
      case 'childlike':
        return t('charFormChildlike');
      default:
        return val || t('charFormCasual');
    }
  };

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-3 sm:p-4"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full max-w-5xl max-h-[88vh] bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl flex flex-col overflow-hidden text-studio-primary">
        {/* Header */}
        <div className="px-4 py-3 border-b border-obsidian-border bg-obsidian-elevated flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-lg bg-indigo-500/15 border border-indigo-500/30 flex items-center justify-center text-indigo-400 shrink-0">
              <BookOpen className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-studio-primary truncate">
                {t('seriesBibleTitle')}
              </h2>
              <p className="text-[11px] text-studio-secondary truncate">
                {t('seriesBibleSubtitle')}
              </p>
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => setShowImportWork((v) => !v)}
              className="px-2.5 py-1.5 rounded-md bg-emerald-600/20 hover:bg-emerald-600/30 text-emerald-300 border border-emerald-500/40 text-xs font-medium flex items-center gap-1.5 transition-colors"
            >
              <Download className="w-3.5 h-3.5" />
              <span>{t('importFromWorkBtn')}</span>
            </button>
            <button
              type="button"
              onClick={() => setIsCreating((v) => !v)}
              className="px-2.5 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium flex items-center gap-1.5 transition-colors"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>{t('seriesBibleNew')}</span>
            </button>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover transition-colors"
              aria-label={t('closeBtn')}
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Inline Works Archive Import Bar */}
        {showImportWork && (
          <div className="px-4 py-2.5 border-b border-obsidian-border bg-emerald-950/25 flex flex-wrap items-center justify-between gap-2.5 text-xs shrink-0">
            <div className="flex flex-wrap items-center gap-2.5 min-w-0">
              <span className="font-semibold text-emerald-300 shrink-0">
                {t('importFromWorkTitle')}
              </span>
              {archiveWorks.length === 0 ? (
                <span className="text-studio-secondary">{t('importFromWorkNoWorks')}</span>
              ) : (
                <select
                  aria-label={t('importFromWorkSelectLabel')}
                  value={importWorkId}
                  onChange={(e) => setImportWorkId(e.target.value)}
                  className="min-w-[200px] px-2.5 py-1 rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary text-xs"
                >
                  {archiveWorks.map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.arabic_title || w.canonical_title} ({w.character_count})
                    </option>
                  ))}
                </select>
              )}
              {currentProject && (
                <label className="inline-flex items-center gap-1.5 text-studio-secondary cursor-pointer">
                  <input
                    type="checkbox"
                    checked={bindOnImport}
                    onChange={(e) => setBindOnImport(e.target.checked)}
                    className="rounded border-obsidian-border bg-obsidian-canvas accent-emerald-500"
                  />
                  <span>{t('importFromWorkBindActive')}</span>
                </label>
              )}
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <button
                type="button"
                onClick={() => setShowImportWork(false)}
                className="px-2.5 py-1 rounded bg-obsidian-hover text-studio-secondary text-xs"
              >
                {t('confirmCancel')}
              </button>
              <button
                type="button"
                disabled={isImportingWork || !importWorkId}
                onClick={handleImportFromWork}
                className="px-3 py-1 rounded bg-emerald-600 hover:bg-emerald-500 disabled:opacity-40 text-white font-medium text-xs flex items-center gap-1.5"
              >
                {isImportingWork && <Loader2 className="w-3 h-3 animate-spin" />}
                <span>{isImportingWork ? t('importFromWorkRunning') : t('importFromWorkBtn')}</span>
              </button>
            </div>
          </div>
        )}

        {/* Body */}
        <div className="flex-1 min-h-0 grid grid-cols-1 md:grid-cols-12 overflow-hidden">
          {/* Sidebar list */}
          <div className="md:col-span-4 border-b md:border-b-0 md:border-e border-obsidian-border bg-obsidian-canvas/60 overflow-y-auto p-3 space-y-2 max-h-[28vh] md:max-h-none">
            {isCreating && (
              <form
                onSubmit={handleCreateBible}
                className="p-3 rounded-lg bg-obsidian-elevated border border-indigo-500/40 space-y-2"
              >
                <div className="text-xs font-semibold text-indigo-300">
                  {t('seriesBibleCreateTitle')}
                </div>
                <input
                  type="text"
                  required
                  value={newTitle}
                  onChange={(e) => setNewTitle(e.target.value)}
                  placeholder={t('seriesBibleTitleLabel')}
                  className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary focus:outline-none focus:border-indigo-500"
                />
                <input
                  type="text"
                  value={newArabicTitle}
                  onChange={(e) => setNewArabicTitle(e.target.value)}
                  placeholder={t('seriesBibleArabicTitleLabel')}
                  className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary focus:outline-none focus:border-indigo-500"
                />
                <select
                  value={newFormality}
                  onChange={(e) => setNewFormality(e.target.value)}
                  aria-label={t('seriesBibleFormalityLabel')}
                  className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                >
                  <option value="formal">{t('charFormFormal')}</option>
                  <option value="casual">{t('charFormCasual')}</option>
                  <option value="royal">{t('charFormRoyal')}</option>
                  <option value="military">{t('charFormMilitary')}</option>
                  <option value="polite">{t('charFormPolite')}</option>
                  <option value="archaic">{t('charFormArchaic')}</option>
                </select>
                <textarea
                  rows={2}
                  value={newWorldNotes}
                  onChange={(e) => setNewWorldNotes(e.target.value)}
                  placeholder={t('seriesBibleWorldNotesLabel')}
                  className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary focus:outline-none focus:border-indigo-500 resize-none"
                />
                <div className="flex items-center justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setIsCreating(false)}
                    className="px-2.5 py-1 text-xs rounded bg-obsidian-hover text-studio-secondary"
                  >
                    {t('confirmCancel')}
                  </button>
                  <button
                    type="submit"
                    disabled={isSaving}
                    className="px-2.5 py-1 text-xs rounded bg-indigo-600 hover:bg-indigo-500 text-white font-medium"
                  >
                    {t('confirmProceed')}
                  </button>
                </div>
              </form>
            )}

            {isLoading ? (
              <div className="flex items-center justify-center py-8 text-studio-secondary">
                <Loader2 className="w-4 h-4 animate-spin" />
              </div>
            ) : bibles.length === 0 ? (
              <div className="p-4 text-center text-xs text-studio-secondary border border-dashed border-obsidian-border rounded-lg">
                {t('seriesBibleEmpty')}
              </div>
            ) : (
              bibles.map((bible) => {
                const isSelected = bible.id === selectedId;
                const isBound = currentProject?.series_bible_id === bible.id;
                return (
                  <button
                    key={bible.id}
                    type="button"
                    onClick={() => setSelectedId(bible.id)}
                    className={`w-full text-start p-2.5 rounded-lg border transition-colors ${
                      isSelected
                        ? 'bg-indigo-600/15 border-indigo-500/50 text-studio-primary'
                        : 'bg-obsidian-card border-obsidian-border hover:border-studio-border-strong text-studio-secondary'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-semibold truncate">{bible.title}</span>
                      {isBound && (
                        <span className="px-1.5 py-0.5 rounded text-[10px] font-medium bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                          {t('seriesBibleBoundBadge')}
                        </span>
                      )}
                    </div>
                    {bible.arabic_title && (
                      <div className="text-[11px] text-studio-secondary truncate mt-0.5">
                        {bible.arabic_title}
                      </div>
                    )}
                    <div className="text-[10px] text-studio-muted mt-1 tabular-nums">
                      {bible.characters.length} • {formalityLabel(bible.default_formality)}
                    </div>
                  </button>
                );
              })
            )}
          </div>

          {/* Main Editor */}
          <div className="md:col-span-8 overflow-y-auto p-4 space-y-4">
            {!activeBible ? (
              <div className="h-full flex items-center justify-center text-xs text-studio-muted">
                {t('seriesBibleEmpty')}
              </div>
            ) : (
              <>
                {/* Bible Metadata & Project Binding */}
                <div className="p-3.5 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      {currentProject && (
                        <button
                          type="button"
                          onClick={handleBindToggle}
                          disabled={isSaving}
                          className={`px-3 py-1.5 rounded-md text-xs font-medium flex items-center gap-1.5 border transition-colors ${
                            isBoundToCurrent
                              ? 'bg-emerald-600/20 text-emerald-300 border-emerald-500/40 hover:bg-rose-600/20 hover:text-rose-300 hover:border-rose-500/40'
                              : 'bg-indigo-600/20 text-indigo-300 border-indigo-500/40 hover:bg-indigo-600/30'
                          }`}
                        >
                          {isBoundToCurrent ? (
                            <>
                              <Unlink className="w-3.5 h-3.5" />
                              <span>{t('seriesBibleUnbindProject')}</span>
                            </>
                          ) : (
                            <>
                              <Link2 className="w-3.5 h-3.5" />
                              <span>{t('seriesBibleBindProject')}</span>
                            </>
                          )}
                        </button>
                      )}
                      {isBoundToCurrent && (
                        <span className="inline-flex items-center gap-1 text-[11px] text-emerald-400">
                          <CheckCircle2 className="w-3.5 h-3.5" />
                          {t('seriesBibleBoundActive')}
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={handleSaveBible}
                        disabled={isSaving}
                        className="px-2.5 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium flex items-center gap-1.5"
                      >
                        <Save className="w-3.5 h-3.5" />
                        <span>{t('seriesBibleSaveChanges')}</span>
                      </button>
                      <button
                        type="button"
                        onClick={handleDeleteBible}
                        disabled={isSaving}
                        className="px-2.5 py-1.5 rounded-md bg-rose-950/60 hover:bg-rose-900/70 text-rose-300 border border-rose-800/50 text-xs flex items-center gap-1"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                        <span>{t('seriesBibleDelete')}</span>
                      </button>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
                    <div>
                      <label className="block text-[11px] text-studio-secondary mb-1">
                        {t('seriesBibleTitleLabel')}
                      </label>
                      <input
                        type="text"
                        value={editTitle}
                        onChange={(e) => setEditTitle(e.target.value)}
                        className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-elevated border border-obsidian-border text-studio-primary"
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] text-studio-secondary mb-1">
                        {t('seriesBibleArabicTitleLabel')}
                      </label>
                      <input
                        type="text"
                        value={editArabicTitle}
                        onChange={(e) => setEditArabicTitle(e.target.value)}
                        className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-elevated border border-obsidian-border text-studio-primary"
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] text-studio-secondary mb-1">
                        {t('seriesBibleFormalityLabel')}
                      </label>
                      <select
                        value={editFormality}
                        onChange={(e) => setEditFormality(e.target.value)}
                        aria-label={t('seriesBibleFormalityLabel')}
                        className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-elevated border border-obsidian-border text-studio-primary"
                      >
                        <option value="formal">{t('charFormFormal')}</option>
                        <option value="casual">{t('charFormCasual')}</option>
                        <option value="royal">{t('charFormRoyal')}</option>
                        <option value="military">{t('charFormMilitary')}</option>
                        <option value="polite">{t('charFormPolite')}</option>
                        <option value="archaic">{t('charFormArchaic')}</option>
                      </select>
                    </div>
                  </div>

                  <div>
                    <label className="block text-[11px] text-studio-secondary mb-1">
                      {t('seriesBibleWorldNotesLabel')}
                    </label>
                    <textarea
                      rows={2}
                      value={editWorldNotes}
                      onChange={(e) => setEditWorldNotes(e.target.value)}
                      className="w-full px-2.5 py-1.5 text-xs rounded bg-obsidian-elevated border border-obsidian-border text-studio-primary resize-none"
                    />
                  </div>
                </div>

                {/* Character Cards Section */}
                <div className="space-y-2.5">
                  <div className="flex items-center justify-between">
                    <h3 className="text-xs font-semibold text-studio-primary">
                      {t('seriesBibleCharactersTitle')} ({activeBible.characters.length})
                    </h3>
                    <button
                      type="button"
                      onClick={() => {
                        setCharDraft(EMPTY_CHAR_DRAFT);
                        setShowCharForm((v) => !v);
                      }}
                      className="px-2.5 py-1 rounded-md bg-emerald-600/20 hover:bg-emerald-600/30 text-emerald-300 border border-emerald-500/30 text-xs font-medium flex items-center gap-1.5"
                    >
                      <UserPlus className="w-3.5 h-3.5" />
                      <span>{t('seriesBibleAddCharacter')}</span>
                    </button>
                  </div>

                  {showCharForm && (
                    <form
                      onSubmit={handleSaveCharacter}
                      className="p-3 rounded-lg bg-obsidian-elevated border border-indigo-500/40 space-y-2.5"
                    >
                      <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                        <input
                          type="text"
                          required
                          value={charDraft.name}
                          onChange={(e) => setCharDraft((d) => ({ ...d, name: e.target.value }))}
                          placeholder={t('seriesBibleCharName')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        />
                        <input
                          type="text"
                          value={charDraft.arabic_name}
                          onChange={(e) =>
                            setCharDraft((d) => ({ ...d, arabic_name: e.target.value }))
                          }
                          placeholder={t('seriesBibleCharArabic')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        />
                        <input
                          type="text"
                          value={charDraft.aliases}
                          onChange={(e) => setCharDraft((d) => ({ ...d, aliases: e.target.value }))}
                          placeholder={t('seriesBibleCharAliases')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        />
                      </div>

                      <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                        <select
                          value={charDraft.gender}
                          onChange={(e) => setCharDraft((d) => ({ ...d, gender: e.target.value }))}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        >
                          <option value="male">{t('genderMale')}</option>
                          <option value="female">{t('genderFemale')}</option>
                          <option value="neutral">{t('genderNeutral')}</option>
                          <option value="unknown">{t('genderUnknown')}</option>
                        </select>
                        <input
                          type="text"
                          value={charDraft.pronoun_lock}
                          onChange={(e) =>
                            setCharDraft((d) => ({ ...d, pronoun_lock: e.target.value }))
                          }
                          placeholder={t('seriesBibleCharPronounLock')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        />
                        <select
                          value={charDraft.speech_register}
                          onChange={(e) =>
                            setCharDraft((d) => ({ ...d, speech_register: e.target.value }))
                          }
                          aria-label={t('charFormalityLabel')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        >
                          <option value="formal">{t('charFormFormal')}</option>
                          <option value="casual">{t('charFormCasual')}</option>
                          <option value="royal">{t('charFormRoyal')}</option>
                          <option value="military">{t('charFormMilitary')}</option>
                          <option value="polite">{t('charFormPolite')}</option>
                          <option value="archaic">{t('charFormArchaic')}</option>
                        </select>
                      </div>

                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                        <input
                          type="text"
                          value={charDraft.addressing_notes}
                          onChange={(e) =>
                            setCharDraft((d) => ({ ...d, addressing_notes: e.target.value }))
                          }
                          placeholder={t('seriesBibleCharAddressing')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        />
                        <input
                          type="text"
                          value={charDraft.relationship_notes}
                          onChange={(e) =>
                            setCharDraft((d) => ({ ...d, relationship_notes: e.target.value }))
                          }
                          placeholder={t('seriesBibleCharRelations')}
                          className="px-2.5 py-1.5 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary"
                        />
                      </div>

                      <div className="flex items-center justify-between pt-1">
                        <label className="flex items-center gap-2 text-xs text-studio-secondary cursor-pointer">
                          <input
                            type="checkbox"
                            checked={charDraft.is_locked}
                            onChange={(e) =>
                              setCharDraft((d) => ({ ...d, is_locked: e.target.checked }))
                            }
                            className="rounded border-studio-border-strong bg-obsidian-canvas"
                          />
                          <span>{t('seriesBibleCharLocked')}</span>
                        </label>
                        <div className="flex items-center gap-2">
                          <button
                            type="button"
                            onClick={() => {
                              setShowCharForm(false);
                              setCharDraft(EMPTY_CHAR_DRAFT);
                            }}
                            className="px-2.5 py-1 rounded text-xs bg-obsidian-hover text-studio-secondary"
                          >
                            {t('confirmCancel')}
                          </button>
                          <button
                            type="submit"
                            disabled={isSaving}
                            className="px-3 py-1 rounded text-xs bg-indigo-600 hover:bg-indigo-500 text-white font-medium"
                          >
                            {t('save')}
                          </button>
                        </div>
                      </div>
                    </form>
                  )}

                  {activeBible.characters.length === 0 ? (
                    <div className="p-4 text-center text-xs text-studio-muted border border-dashed border-obsidian-border rounded-lg">
                      {t('seriesBibleNoCharacters')}
                    </div>
                  ) : (
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                      {activeBible.characters.map((card) => (
                        <div
                          key={card.id}
                          className="p-3 rounded-lg bg-obsidian-canvas border border-obsidian-border hover:border-studio-border-strong transition-colors flex flex-col gap-1.5"
                        >
                          <div className="flex items-start justify-between gap-2">
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5">
                                <span className="text-xs font-semibold text-studio-primary truncate">
                                  {card.name}
                                </span>
                                {card.arabic_name && (
                                  <span className="text-xs text-indigo-300 truncate">
                                    • {card.arabic_name}
                                  </span>
                                )}
                              </div>
                              {card.aliases.length > 0 && (
                                <div className="text-[10px] text-studio-muted truncate">
                                  {card.aliases.join(', ')}
                                </div>
                              )}
                            </div>
                            <div className="flex items-center gap-1 shrink-0">
                              <span
                                className={`p-1 rounded ${
                                  card.is_locked ? 'text-amber-400' : 'text-studio-muted'
                                }`}
                                title={t('seriesBibleCharLocked')}
                              >
                                {card.is_locked ? (
                                  <Lock className="w-3 h-3" />
                                ) : (
                                  <Unlock className="w-3 h-3" />
                                )}
                              </span>
                              <button
                                type="button"
                                onClick={() => handleEditCharacter(card)}
                                className="px-1.5 py-0.5 rounded text-[10px] bg-obsidian-hover text-studio-secondary hover:text-studio-primary"
                              >
                                {t('glossaryEditTitle')}
                              </button>
                              <button
                                type="button"
                                onClick={() => handleDeleteCharacter(card.id)}
                                aria-label={t('seriesBibleDeleteCharAria', { name: card.name })}
                                className="p-1 rounded text-studio-muted hover:text-rose-400"
                              >
                                <Trash2 className="w-3 h-3" />
                              </button>
                            </div>
                          </div>

                          <div className="flex flex-wrap gap-1.5 text-[10px]">
                            <span className="px-1.5 py-0.5 rounded bg-obsidian-elevated border border-obsidian-border text-studio-secondary">
                              {genderLabel(card.gender)}
                            </span>
                            <span className="px-1.5 py-0.5 rounded bg-obsidian-elevated border border-obsidian-border text-studio-secondary">
                              {formalityLabel(card.speech_register)}
                            </span>
                            {card.pronoun_lock && (
                              <span className="px-1.5 py-0.5 rounded bg-indigo-500/15 border border-indigo-500/30 text-indigo-300">
                                {card.pronoun_lock}
                              </span>
                            )}
                          </div>

                          {(card.addressing_notes || card.relationship_notes) && (
                            <div className="text-[11px] text-studio-secondary line-clamp-2">
                              {[card.addressing_notes, card.relationship_notes]
                                .filter(Boolean)
                                .join(' — ')}
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* Speaker Diarization & Character Mapper (Active Project) */}
                {currentProject && (
                  <div className="p-3.5 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2 min-w-0">
                        <Users className="w-4 h-4 text-cyan-400 shrink-0" />
                        <div className="min-w-0">
                          <h3 className="text-xs font-semibold text-studio-primary truncate">
                            {t('speakerMapTitle')}
                          </h3>
                          <p className="text-[11px] text-studio-secondary truncate">
                            {t('speakerMapAutoHint')}
                          </p>
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        <button
                          type="button"
                          onClick={() => {
                            onClose();
                            openSpeakerReviewModal();
                          }}
                          className="px-2.5 py-1.5 rounded-md bg-accent-indigo-soft hover:bg-accent-indigo/25 text-accent-indigo border border-accent-indigo/40 text-xs font-medium flex items-center gap-1.5 transition-colors shrink-0"
                        >
                          <Users className="w-3.5 h-3.5" />
                          <span>{t('seriesBibleOpenSpeakerReview')}</span>
                        </button>
                        <button
                          type="button"
                          disabled={isDiarizing || !currentProject.media_path}
                          onClick={handleRunDiarization}
                          title={!currentProject.media_path ? t('diarizeNoMedia') : undefined}
                          className="px-2.5 py-1.5 rounded-md bg-cyan-600/20 hover:bg-cyan-600/30 disabled:opacity-40 disabled:cursor-not-allowed text-cyan-300 border border-cyan-500/40 text-xs font-medium flex items-center gap-1.5 transition-colors shrink-0"
                        >
                          {isDiarizing ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <Mic className="w-3.5 h-3.5" />
                          )}
                          <span>{isDiarizing ? t('diarizeRunning') : t('diarizeBtn')}</span>
                        </button>
                      </div>
                    </div>

                    {!currentProject.media_path && (
                      <div className="text-[11px] text-amber-300/90 bg-amber-950/25 border border-amber-500/30 rounded px-2.5 py-1.5">
                        {t('diarizeNoMedia')}
                      </div>
                    )}

                    {detectedSpeakers.length === 0 ? (
                      <div className="p-3 text-center text-xs text-studio-muted border border-dashed border-obsidian-border rounded-lg">
                        {t('speakerMapEmpty')}
                      </div>
                    ) : (
                      <div className="space-y-2">
                        <div className="divide-y divide-obsidian-border/70 rounded-md border border-obsidian-border bg-obsidian-elevated/50 overflow-hidden">
                          {detectedSpeakers.map(([tag, count]) => (
                            <div
                              key={tag}
                              className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 text-xs"
                            >
                              <div className="flex items-center gap-2 min-w-0">
                                <span className="px-2 py-0.5 rounded-full bg-indigo-500/15 border border-indigo-500/35 text-indigo-300 font-mono text-[11px] ltr-isolated">
                                  {tag}
                                </span>
                                <span className="text-[11px] text-studio-secondary tabular-nums">
                                  {count} {t('cuesUnit')}
                                </span>
                              </div>
                              <select
                                aria-label={tag}
                                value={speakerMapDraft[tag] || ''}
                                onChange={(e) =>
                                  setSpeakerMapDraft((prev) => ({
                                    ...prev,
                                    [tag]: e.target.value,
                                  }))
                                }
                                className="min-w-[180px] px-2.5 py-1 text-xs rounded bg-obsidian-canvas border border-obsidian-border text-studio-primary outline-none focus:border-cyan-500"
                              >
                                <option value="">{t('speakerMapUnassigned')}</option>
                                {activeBible.characters.map((card) => (
                                  <option key={card.id} value={card.name}>
                                    {card.arabic_name ? `${card.name} — ${card.arabic_name}` : card.name}
                                  </option>
                                ))}
                              </select>
                            </div>
                          ))}
                        </div>
                        <div className="flex justify-end">
                          <button
                            type="button"
                            disabled={isSavingSpeakerMap}
                            onClick={handleSaveSpeakerMap}
                            className="px-3 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white text-xs font-medium flex items-center gap-1.5 transition-colors"
                          >
                            {isSavingSpeakerMap ? (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                              <Save className="w-3.5 h-3.5" />
                            )}
                            <span>{t('save')}</span>
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                )}
              </>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
