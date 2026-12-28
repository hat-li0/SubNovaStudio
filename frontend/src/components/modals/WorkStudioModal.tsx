import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  X,
  BookMarked,
  Sparkles,
  Plus,
  Search,
  Lock,
  Unlock,
  Edit3,
  Trash2,
  Users,
  BookOpen,
  FileDown,
  FileUp,
  Link2,
  Unlink,
  AlertTriangle,
  Star,
  Save,
  ExternalLink,
} from 'lucide-react';
import { useWorksStore } from '../../store/worksStore';
import { useProjectStore } from '../../store/projectStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { MediaWorkType, TermCategory, WorkCharacter, WorkTerm } from '../../core/types';
import { CharacterEditorModal } from './CharacterEditorModal';
import { WorkTmHarvestTab } from './WorkTmHarvestTab';

type StudioTab = 'overview' | 'characters' | 'terms' | 'tm_harvest' | 'sync';

export const WorkStudioModal: React.FC = () => {
  const isStudioOpen = useWorksStore((s) => s.isStudioOpen);
  const closeStudio = useWorksStore((s) => s.closeStudio);
  const works = useWorksStore((s) => s.works);
  const activeWork = useWorksStore((s) => s.activeWork);
  const linkedWork = useWorksStore((s) => s.linkedWork);
  const fetchWorks = useWorksStore((s) => s.fetchWorks);
  const selectWork = useWorksStore((s) => s.selectWork);
  const createWork = useWorksStore((s) => s.createWork);
  const updateWork = useWorksStore((s) => s.updateWork);
  const deleteWork = useWorksStore((s) => s.deleteWork);
  const saveCharacter = useWorksStore((s) => s.saveCharacter);
  const deleteCharacter = useWorksStore((s) => s.deleteCharacter);
  const saveTerm = useWorksStore((s) => s.saveTerm);
  const deleteTerm = useWorksStore((s) => s.deleteTerm);
  const linkToProject = useWorksStore((s) => s.linkToProject);
  const unlinkProject = useWorksStore((s) => s.unlinkProject);
  const openResearch = useWorksStore((s) => s.openResearch);

  const currentProject = useProjectStore((s) => s.currentProject);
  const addToast = useToastStore((s) => s.addToast);
  const requestConfirm = useToastStore((s) => s.requestConfirm);
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);
  const [isSyncingBible, setIsSyncingBible] = useState(false);

  const handleSyncToSeriesBible = async () => {
    if (!activeWork) return;
    setIsSyncingBible(true);
    try {
      const res = await api.importSeriesBibleFromWork({
        work_id: activeWork.id,
        bind_project_id: currentProject?.id ?? null,
      });
      if (res.bound_project_id && currentProject && currentProject.id === res.bound_project_id) {
        useProjectStore.getState().setProject({ ...currentProject, series_bible_id: res.bible.id });
      }
      addToast(
        'success',
        `${t('syncToSeriesBibleSuccess')}: ${res.characters_imported} ${t('importFromWorkImported')}, ${res.characters_updated} ${t('importFromWorkUpdated')}, ${res.characters_preserved} ${t('importFromWorkPreserved')}`
      );
    } catch (err: any) {
      addToast('error', err?.message || t('taskFailed'));
    } finally {
      setIsSyncingBible(false);
    }
  };

  const [tab, setTab] = useState<StudioTab>('characters');
  const [listFilter, setListFilter] = useState('');
  const [typeFilter, setTypeFilter] = useState<string>('all');
  const [charSearch, setCharSearch] = useState('');
  const [genderFilter, setGenderFilter] = useState<string>('all');

  // Overview edit state
  const [ovTitle, setOvTitle] = useState('');
  const [ovArabicTitle, setOvArabicTitle] = useState('');
  const [ovType, setOvType] = useState<MediaWorkType>('anime');
  const [ovAliases, setOvAliases] = useState('');
  const [ovSynopsis, setOvSynopsis] = useState('');
  const [ovWorldRules, setOvWorldRules] = useState('');

  // Character Editor Modal state
  const [charModalOpen, setCharModalOpen] = useState(false);
  const [editingChar, setEditingChar] = useState<WorkCharacter | null>(null);

  // Term inline add/edit state
  const [editingTermId, setEditingTermId] = useState<string | null>(null);
  const [tmSource, setTmSource] = useState('');
  const [tmTarget, setTmTarget] = useState('');
  const [tmPluralSource, setTmPluralSource] = useState('');
  const [tmPluralTarget, setTmPluralTarget] = useState('');
  const [tmCategory, setTmCategory] = useState<TermCategory>('term');
  const [tmForbidden, setTmForbidden] = useState('');
  const [tmNotes, setTmNotes] = useState('');
  const [tmAutoForbidden, setTmAutoForbidden] = useState(true);

  const importInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!isStudioOpen) return;
    fetchWorks().catch(() => {});
  }, [isStudioOpen]);

  useEffect(() => {
    if (!activeWork) return;
    setOvTitle(activeWork.canonical_title || '');
    setOvArabicTitle(activeWork.arabic_title || '');
    setOvType(activeWork.media_type || 'anime');
    setOvAliases((activeWork.aliases || []).join(locale === 'ar' ? '، ' : ', '));
    setOvSynopsis(activeWork.synopsis || '');
    setOvWorldRules(activeWork.world_rules || '');
  }, [activeWork?.id, activeWork?.updated_at]);

  useEffect(() => {
    if (!isStudioOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !charModalOpen) closeStudio();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isStudioOpen, charModalOpen, closeStudio]);

  const filteredList = useMemo(() => {
    return works.filter((w) => {
      if (typeFilter !== 'all' && w.media_type !== typeFilter) return false;
      if (!listFilter.trim()) return true;
      const q = listFilter.trim().toLowerCase();
      return (
        w.canonical_title.toLowerCase().includes(q) ||
        w.arabic_title.toLowerCase().includes(q) ||
        w.aliases.some((a) => a.toLowerCase().includes(q))
      );
    });
  }, [works, listFilter, typeFilter]);

  const filteredChars = useMemo(() => {
    if (!activeWork) return [];
    return activeWork.characters.filter((c) => {
      if (genderFilter !== 'all' && c.gender !== genderFilter) return false;
      if (!charSearch.trim()) return true;
      const q = charSearch.trim().toLowerCase();
      return (
        c.source_name.toLowerCase().includes(q) ||
        c.arabic_name.toLowerCase().includes(q) ||
        c.aliases.some((a) => a.toLowerCase().includes(q))
      );
    });
  }, [activeWork, charSearch, genderFilter]);

  if (!isStudioOpen) return null;

  const handleSaveOverview = async () => {
    if (!activeWork || !ovTitle.trim()) return;
    try {
      await updateWork(activeWork.id, {
        canonical_title: ovTitle.trim(),
        arabic_title: ovArabicTitle.trim(),
        media_type: ovType,
        aliases: ovAliases.split(/[,،\n]+/).map((s) => s.trim()).filter(Boolean),
        synopsis: ovSynopsis.trim(),
        world_rules: ovWorldRules.trim(),
      });
      addToast('success', t('wsSavedWorkToast'));
    } catch (err: any) {
      addToast('error', err?.message || t('wsSaveFailed'));
    }
  };

  const resetTermForm = () => {
    setEditingTermId(null);
    setTmSource('');
    setTmTarget('');
    setTmPluralSource('');
    setTmPluralTarget('');
    setTmCategory('term');
    setTmForbidden('');
    setTmNotes('');
    setTmAutoForbidden(true);
  };

  const handleSaveTerm = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeWork || !tmSource.trim() || !tmTarget.trim()) return;
    try {
      await saveTerm(
        activeWork.id,
        {
          term: tmSource.trim(),
          target: tmTarget.trim(),
          plural_term: tmPluralSource.trim(),
          plural_target: tmPluralTarget.trim(),
          category: tmCategory,
          forbidden_alternatives: tmForbidden.split(/[,،]+/).map((s) => s.trim()).filter(Boolean),
          notes: tmNotes.trim(),
          auto_forbidden: tmAutoForbidden,
          is_locked: true,
        },
        editingTermId || undefined
      );
      resetTermForm();
      addToast('success', t('wsSavedTermToast'));
    } catch (err: any) {
      addToast('error', err?.message || t('wsSaveTermFailed'));
    }
  };

  const handleEditTerm = (termItem: WorkTerm) => {
    setEditingTermId(termItem.id);
    setTmSource(termItem.term);
    setTmTarget(termItem.target);
    setTmPluralSource(termItem.plural_term || '');
    setTmPluralTarget(termItem.plural_target || '');
    setTmCategory(termItem.category);
    setTmForbidden((termItem.forbidden_alternatives || []).join(locale === 'ar' ? '، ' : ', '));
    setTmNotes(termItem.notes || '');
  };

  const handleImportJsonFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const txt = await file.text();
      const parsed = JSON.parse(txt);
      const res = await api.importWorksJson(parsed);
      await fetchWorks();
      if (res.works.length > 0) {
        await selectWork(res.works[0].id);
      }
      addToast('success', t('wsImportedToast', { count: res.imported_count }));
    } catch (err: any) {
      addToast('error', t('wsImportFailed', { error: err?.message || t('wsInvalidFile') }));
    } finally {
      e.target.value = '';
    }
  };

  const handleCreateBlankManual = async () => {
    try {
      const created = await createWork({
        canonical_title: `New Work ${works.length + 1}`,
        arabic_title: '',
        media_type: 'anime',
      });
      await selectWork(created.id);
      setTab('overview');
    } catch (err: any) {
      addToast('error', err?.message || t('worksCreateFailed'));
    }
  };

  const unknownGenderCount = activeWork
    ? activeWork.characters.filter((c) => !c.gender || c.gender === 'unknown').length
    : 0;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={closeStudio}
    >
      <div
        className="bg-obsidian-card border border-obsidian-border rounded-2xl w-full max-w-6xl h-[88vh] shadow-2xl overflow-hidden flex flex-col text-xs text-studio-primary"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Top Bar */}
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-hover/50 shrink-0">
          <div className="flex items-center gap-2.5">
            <BookMarked className="w-5 h-5 text-brand-primary" />
            <h2 className="font-bold text-base text-studio-primary">{t('wsModalTitle')}</h2>
          </div>
          <div className="flex items-center gap-2">
            {activeWork && (
              <button
                type="button"
                disabled={isSyncingBible}
                onClick={handleSyncToSeriesBible}
                className="px-3 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/30 border border-emerald-500/40 text-emerald-300 font-medium text-xs flex items-center gap-1.5 disabled:opacity-40"
              >
                <BookOpen className="w-3.5 h-3.5" />
                <span>{isSyncingBible ? t('importFromWorkRunning') : t('syncToSeriesBibleBtn')}</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => openResearch(null)}
              className="px-3 py-1.5 rounded-lg bg-brand-primary hover:bg-brand-hover text-slate-950 font-bold text-xs flex items-center gap-1.5"
            >
              <Sparkles className="w-3.5 h-3.5" />
              <span>{t('worksDeepWebSearchBtn')}</span>
            </button>
            <button
              type="button"
              onClick={handleCreateBlankManual}
              className="px-3 py-1.5 rounded-lg bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary font-medium text-xs flex items-center gap-1.5"
            >
              <Plus className="w-3.5 h-3.5 text-brand-primary" />
              <span>{t('worksNewManualBtn')}</span>
            </button>
            <button
              type="button"
              onClick={() => importInputRef.current?.click()}
              className="px-2.5 py-1.5 rounded-lg bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-secondary text-xs flex items-center gap-1"
            >
              <FileUp className="w-3.5 h-3.5" />
              <span>{t('wsImportBtn')}</span>
            </button>
            <input ref={importInputRef} type="file" accept=".json" className="hidden" onChange={handleImportJsonFile} />
            <button
              type="button"
              onClick={closeStudio}
              className="p-1.5 rounded-lg text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Body: Left Rail + Main Detail */}
        <div className="flex flex-1 min-h-0">
          {/* Left Rail */}
          <div className="w-72 border-e border-obsidian-border bg-obsidian-canvas flex flex-col p-3 gap-2.5 shrink-0">
            <div className="flex items-center gap-1.5 bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5">
              <Search className="w-3.5 h-3.5 text-studio-muted" />
              <input
                type="search"
                value={listFilter}
                onChange={(e) => setListFilter(e.target.value)}
                placeholder={t('wsSearchWorksPlaceholder')}
                className="w-full bg-transparent text-xs text-studio-primary outline-none"
              />
            </div>
            <select
              value={typeFilter}
              onChange={(e) => setTypeFilter(e.target.value)}
              className="bg-obsidian-hover border border-obsidian-border rounded-md px-2 py-1 text-[11px] text-studio-secondary outline-none"
            >
              <option value="all">{t('wsAllTypesCount', { count: works.length })}</option>
              <option value="anime">{t('workTypeAnime')}</option>
              <option value="series">{t('workTypeSeries')}</option>
              <option value="movie">{t('workTypeMovie')}</option>
              <option value="game">{t('workTypeGame')}</option>
              <option value="other">{t('workTypeOther')}</option>
            </select>

            <div className="flex-1 overflow-y-auto flex flex-col gap-1.5">
              {filteredList.map((w) => {
                const isSelected = activeWork?.id === w.id;
                const isLinked = linkedWork?.id === w.id;
                return (
                  <button
                    key={w.id}
                    type="button"
                    onClick={() => selectWork(w.id).catch((err: any) => addToast('error', err?.message || t('wsLoadWorkFailed')))}
                    className={`w-full text-start p-2.5 rounded-lg border transition-colors flex flex-col gap-1 ${
                      isSelected
                        ? 'bg-brand-primary/15 border-brand-primary text-studio-primary'
                        : 'bg-obsidian-card border-obsidian-border text-studio-secondary hover:border-studio-border'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1">
                      <span className="font-semibold truncate">{w.arabic_title || w.canonical_title}</span>
                      {isLinked && (
                        <span className="px-1.5 py-0.2 rounded bg-emerald-950 text-emerald-300 border border-emerald-700/50 text-[9px] shrink-0">
                          {t('wsLinkedShort')}
                        </span>
                      )}
                    </div>
                    <div className="flex items-center justify-between text-[10px] text-studio-muted">
                      <span className="truncate ltr-isolated">{w.canonical_title}</span>
                      <span className="shrink-0">{t('wsCountsTiny', { chars: w.character_count, terms: w.term_count })}</span>
                    </div>
                  </button>
                );
              })}
            </div>
          </div>

          {/* Main Detail Area */}
          {activeWork ? (
            <div className="flex-1 flex flex-col min-w-0">
              {/* Work Subheader + Tabs */}
              <div className="px-5 pt-4 pb-0 border-b border-obsidian-border bg-obsidian-card flex flex-col gap-3 shrink-0">
                <div className="flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <h3 className="text-base font-bold text-studio-primary truncate">
                      {activeWork.arabic_title || activeWork.canonical_title}
                    </h3>
                    <p className="text-[11px] text-studio-secondary truncate ltr-isolated">{activeWork.canonical_title}</p>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    {currentProject && (
                      linkedWork?.id === activeWork.id ? (
                        <button
                          type="button"
                          onClick={() => unlinkProject(currentProject.id).catch((err: any) => addToast('error', err?.message || t('worksUnlinkFailed')))}
                          className="px-3 py-1.5 rounded-md bg-emerald-950/50 border border-emerald-700/50 text-emerald-300 text-[11px] flex items-center gap-1.5"
                        >
                          <Unlink className="w-3.5 h-3.5" />
                          <span>{t('wsLinkedUnlinkBtn')}</span>
                        </button>
                      ) : (
                        <button
                          type="button"
                          onClick={() => linkToProject(activeWork.id, currentProject.id).catch((err: any) => addToast('error', err?.message || t('worksLinkFailed')))}
                          className="px-3 py-1.5 rounded-md bg-brand-primary/20 hover:bg-brand-primary/30 border border-brand-primary/50 text-brand-primary font-semibold text-[11px] flex items-center gap-1.5"
                        >
                          <Link2 className="w-3.5 h-3.5" />
                          <span>{t('wsLinkOpenProjectBtn')}</span>
                        </button>
                      )
                    )}
                    <button
                      type="button"
                      onClick={() => openResearch(activeWork.id)}
                      className="px-3 py-1.5 rounded-md bg-indigo-600/25 hover:bg-indigo-600/40 border border-indigo-500/40 text-accent-indigo text-[11px] flex items-center gap-1.5"
                    >
                      <Sparkles className="w-3.5 h-3.5" />
                      <span>{t('wsEnrichWebBtn')}</span>
                    </button>
                  </div>
                </div>

                {/* Tabs */}
                <div className="flex items-center gap-1 flex-wrap">
                  {([
                    ['characters', t('wsTabCharacters', { count: activeWork.characters.length }), Users],
                    ['terms', t('wsTabTerms', { count: activeWork.terms.length }), BookOpen],
                    ['tm_harvest', t('wsTabTmHarvest'), Search],
                    ['overview', t('wsTabOverview'), BookMarked],
                    ['sync', t('wsTabSync'), FileDown],
                  ] as const).map(([id, label, Icon]) => (
                    <button
                      key={id}
                      type="button"
                      onClick={() => setTab(id)}
                      className={`px-3.5 py-2 text-xs font-medium border-b-2 flex items-center gap-1.5 transition-colors ${
                        tab === id
                          ? 'border-brand-primary text-brand-primary'
                          : 'border-transparent text-studio-secondary hover:text-studio-primary'
                      }`}
                    >
                      <Icon className="w-3.5 h-3.5" />
                      <span>{label}</span>
                    </button>
                  ))}
                </div>
              </div>

              {/* Tab Content */}
              <div className="flex-1 overflow-y-auto p-5">
                {tab === 'characters' && (
                  <div className="flex flex-col gap-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <div className="flex items-center gap-1.5 bg-obsidian-canvas border border-obsidian-border rounded-md px-2.5 py-1.5">
                          <Search className="w-3.5 h-3.5 text-studio-muted" />
                          <input
                            type="search"
                            value={charSearch}
                            onChange={(e) => setCharSearch(e.target.value)}
                            placeholder={t('wsSearchCharsPlaceholder')}
                            className="bg-transparent text-xs text-studio-primary outline-none w-44"
                          />
                        </div>
                        <select
                          value={genderFilter}
                          onChange={(e) => setGenderFilter(e.target.value)}
                          className="bg-obsidian-canvas border border-obsidian-border rounded-md px-2.5 py-1.5 text-xs text-studio-secondary outline-none"
                        >
                          <option value="all">{t('wsAllGenders')}</option>
                          <option value="male">{t('charGenderMale')}</option>
                          <option value="female">{t('charGenderFemale')}</option>
                          <option value="unknown">{t('charGenderUnknown')}</option>
                        </select>
                      </div>
                      <button
                        type="button"
                        onClick={() => { setEditingChar(null); setCharModalOpen(true); }}
                        className="px-3.5 py-1.5 rounded-md bg-brand-primary hover:bg-brand-hover text-slate-950 font-bold text-xs flex items-center gap-1.5"
                      >
                        <Plus className="w-3.5 h-3.5" />
                        <span>{t('wsAddCharBtn')}</span>
                      </button>
                    </div>

                    {unknownGenderCount > 0 && (
                      <div className="flex items-center gap-2 p-2.5 rounded-lg bg-amber-950/40 border border-amber-700/50 text-status-warning text-xs">
                        <AlertTriangle className="w-4 h-4 shrink-0" />
                        <span>{t('wsUnknownGendersBanner', { count: unknownGenderCount })}</span>
                      </div>
                    )}

                    <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
                      {filteredChars.map((ch) => (
                        <div
                          key={ch.id}
                          className="bg-obsidian-canvas border border-obsidian-border rounded-xl p-3.5 flex flex-col gap-2 hover:border-studio-border transition-colors"
                        >
                          <div className="flex items-start justify-between gap-2">
                            <div className="min-w-0">
                              <div className="flex items-center gap-2 flex-wrap">
                                <span className="font-bold text-sm text-studio-primary font-arabic">{ch.arabic_name}</span>
                                <span className="text-[11px] text-studio-secondary ltr-isolated">({ch.source_name})</span>
                                <span
                                  className={`px-1.5 py-0.2 rounded text-[10px] border ${
                                    ch.gender === 'female'
                                      ? 'bg-accent-indigo-soft text-accent-indigo border-accent-indigo/35'
                                      : ch.gender === 'male'
                                      ? 'bg-sky-950/70 text-sky-300 border-sky-700/40'
                                      : 'bg-amber-950/70 text-amber-300 border-amber-700/40'
                                  }`}
                                >
                                  {ch.gender === 'female' ? t('charGenderFemale') : ch.gender === 'male' ? t('charGenderMale') : ch.gender === 'neutral' ? t('charGenderNeutral') : t('charGenderUnknown')}
                                </span>
                                {(ch.is_pinned || ch.role === 'main') && (
                                  <span className="px-1.5 py-0.2 rounded bg-brand-primary/20 text-brand-primary text-[9px] flex items-center gap-0.5">
                                    <Star className="w-2.5 h-2.5" />
                                    {t('wsPinnedBadge')}
                                  </span>
                                )}
                              </div>
                              {ch.aliases.length > 0 && (
                                <p className="text-[10px] text-studio-muted truncate mt-0.5">
                                  {t('wsAliasesPrefix', { list: ch.aliases.join(locale === 'ar' ? '، ' : ', ') })}
                                </p>
                              )}
                            </div>

                            <div className="flex items-center gap-1 shrink-0">
                              <button
                                type="button"
                                onClick={() => saveCharacter(activeWork.id, { ...ch, is_locked: !ch.is_locked }, ch.id).catch((err: any) => addToast('error', err?.message || t('wsLockToggleFailed')))}
                                title={ch.is_locked ? t('wsLockedTooltip') : t('wsUnlockedTooltip')}
                                className={`p-1 rounded ${ch.is_locked ? 'text-amber-400 bg-amber-950/40' : 'text-studio-muted hover:text-studio-secondary'}`}
                              >
                                {ch.is_locked ? <Lock className="w-3.5 h-3.5" /> : <Unlock className="w-3.5 h-3.5" />}
                              </button>
                              <button
                                type="button"
                                onClick={() => { setEditingChar(ch); setCharModalOpen(true); }}
                                className="p-1 rounded text-studio-secondary hover:text-brand-primary hover:bg-obsidian-hover"
                                title={t('glossaryEditTitle')}
                              >
                                <Edit3 className="w-3.5 h-3.5" />
                              </button>
                              <button
                                type="button"
                                onClick={() => deleteCharacter(activeWork.id, ch.id).catch((err: any) => addToast('error', err?.message || t('wsDeleteCharFailed')))}
                                className="p-1 rounded text-studio-muted hover:text-rose-400 hover:bg-rose-950/40"
                                title={t('glossaryDeleteTitle')}
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          </div>

                          {ch.speech_style && (
                            <p className="text-[11px] text-studio-secondary leading-relaxed bg-obsidian-card/70 rounded p-2 border border-obsidian-border/50">
                              <strong className="text-brand-primary">{t('wsStylePrefix')}</strong> {ch.speech_style}
                            </p>
                          )}
                          {ch.address_rules && (
                            <p className="text-[11px] text-studio-secondary">
                              <strong className="text-studio-secondary">{t('wsAddressPrefix')}</strong> {ch.address_rules}
                            </p>
                          )}
                          {ch.relationships.length > 0 && (
                            <div className="flex flex-wrap gap-1 pt-0.5">
                              {ch.relationships.slice(0, 4).map((r, i) => (
                                <span
                                  key={i}
                                  className="px-2 py-0.5 rounded bg-obsidian-hover border border-obsidian-border text-[10px] text-studio-secondary"
                                >
                                  {r.target_name} ({r.relation})
                                </span>
                              ))}
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {tab === 'terms' && (
                  <div className="flex flex-col gap-4">
                    <form
                      onSubmit={handleSaveTerm}
                      className="bg-obsidian-canvas border border-obsidian-border rounded-xl p-3.5 flex flex-col gap-2.5"
                    >
                      <span className="font-semibold text-studio-primary">
                        {editingTermId ? t('wsEditTermTitle') : t('wsAddTermTitle')}
                      </span>
                      <div className="grid grid-cols-2 md:grid-cols-4 gap-2">
                        <input
                          type="text"
                          value={tmSource}
                          onChange={(e) => setTmSource(e.target.value)}
                          placeholder={t('wsSingularSrcPlaceholder')}
                          className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none ltr-isolated"
                        />
                        <input
                          type="text"
                          dir="rtl"
                          value={tmTarget}
                          onChange={(e) => setTmTarget(e.target.value)}
                          placeholder={t('wsSingularArPlaceholder')}
                          className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none font-arabic"
                        />
                        <input
                          type="text"
                          value={tmPluralSource}
                          onChange={(e) => setTmPluralSource(e.target.value)}
                          placeholder={t('wsPluralSrcPlaceholder')}
                          className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none ltr-isolated"
                        />
                        <input
                          type="text"
                          dir="rtl"
                          value={tmPluralTarget}
                          onChange={(e) => setTmPluralTarget(e.target.value)}
                          placeholder={t('wsPluralArPlaceholder')}
                          className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none font-arabic"
                        />
                      </div>
                      <div className="grid grid-cols-1 md:grid-cols-3 gap-2">
                        <select
                          value={tmCategory}
                          onChange={(e) => setTmCategory(e.target.value as TermCategory)}
                          className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none"
                        >
                          <option value="term">{t('wsTermCatGeneral')}</option>
                          <option value="location">{t('wsTermCatLocation')}</option>
                          <option value="organization">{t('wsTermCatOrg')}</option>
                          <option value="ability">{t('wsTermCatAbility')}</option>
                          <option value="title">{t('wsTermCatTitle')}</option>
                          <option value="honorific">{t('wsTermCatHonorific')}</option>
                          <option value="catchphrase">{t('wsTermCatCatchphrase')}</option>
                          <option value="forbidden">{t('wsTermCatForbidden')}</option>
                        </select>
                        <input
                          type="text"
                          dir="rtl"
                          value={tmForbidden}
                          onChange={(e) => setTmForbidden(e.target.value)}
                          placeholder={t('wsForbiddenPlaceholder')}
                          className="md:col-span-2 bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none font-arabic"
                        />
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <label className="flex items-center gap-1.5 text-[11px] text-studio-secondary cursor-pointer">
                          <input
                            type="checkbox"
                            checked={tmAutoForbidden}
                            onChange={(e) => setTmAutoForbidden(e.target.checked)}
                            className="accent-brand-primary"
                          />
                          <span>{t('wsAutoTranslitBtn')}</span>
                        </label>
                        <div className="flex items-center gap-2">
                          {editingTermId && (
                            <button
                              type="button"
                              onClick={resetTermForm}
                              className="px-3 py-1 rounded bg-obsidian-hover text-studio-secondary"
                            >
                              {t('wsCancelEditBtn')}
                            </button>
                          )}
                          <button
                            type="submit"
                            disabled={!tmSource.trim() || !tmTarget.trim()}
                            className="px-4 py-1.5 rounded bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold"
                          >
                            {editingTermId ? t('wsUpdateTermBtn') : t('wsAddPinTermBtn')}
                          </button>
                        </div>
                      </div>
                    </form>

                    <div className="flex flex-col gap-1.5">
                      {activeWork.terms.map((termItem) => (
                        <div
                          key={termItem.id}
                          className="flex items-center justify-between gap-3 p-2.5 rounded-lg bg-obsidian-canvas border border-obsidian-border"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-2 flex-wrap">
                              <span className="font-semibold text-studio-primary ltr-isolated">{termItem.term}</span>
                              <span className="text-studio-muted">➔</span>
                              <span className="font-arabic font-bold text-emerald-400">{termItem.target}</span>
                              {termItem.plural_term && termItem.plural_target && (
                                <span className="text-[11px] text-studio-secondary">
                                  ({termItem.plural_term} ➔ <span className="text-emerald-300">{termItem.plural_target}</span>)
                                </span>
                              )}
                              {termItem.is_locked && <Lock className="w-3 h-3 text-amber-400" />}
                            </div>
                            {termItem.forbidden_alternatives.length > 0 && (
                              <div className="text-[10px] text-rose-400 mt-0.5">
                                {t('wsForbiddenPrefix', { list: termItem.forbidden_alternatives.join(locale === 'ar' ? '، ' : ', ') })}
                              </div>
                            )}
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            <button
                              type="button"
                              onClick={() => handleEditTerm(termItem)}
                              className="p-1 rounded text-studio-secondary hover:text-brand-primary hover:bg-obsidian-hover"
                            >
                              <Edit3 className="w-3.5 h-3.5" />
                            </button>
                            <button
                              type="button"
                              onClick={() => deleteTerm(activeWork.id, termItem.id).catch((err: any) => addToast('error', err?.message || t('wsDeleteTermFailed')))}
                              className="p-1 rounded text-studio-muted hover:text-rose-400 hover:bg-rose-950/40"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {tab === 'overview' && (
                  <div className="flex flex-col gap-3 max-w-3xl">
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                      <div>
                        <label className="text-[11px] text-studio-secondary mb-1 block">{t('wsOfficialTitleLabel')}</label>
                        <input
                          type="text"
                          value={ovTitle}
                          onChange={(e) => setOvTitle(e.target.value)}
                          className="w-full bg-obsidian-canvas border border-obsidian-border rounded-md px-3 py-1.5 text-studio-primary outline-none focus:border-brand-primary"
                        />
                      </div>
                      <div>
                        <label className="text-[11px] text-studio-secondary mb-1 block">{t('wsArabicTitleLabel')}</label>
                        <input
                          type="text"
                          dir="rtl"
                          value={ovArabicTitle}
                          onChange={(e) => setOvArabicTitle(e.target.value)}
                          className="w-full bg-obsidian-canvas border border-obsidian-border rounded-md px-3 py-1.5 text-studio-primary outline-none focus:border-brand-primary font-arabic"
                        />
                      </div>
                    </div>

                    <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                      <div>
                        <label className="text-[11px] text-studio-secondary mb-1 block">{t('researchMediaTypeLabel')}</label>
                        <select
                          value={ovType}
                          onChange={(e) => setOvType(e.target.value as MediaWorkType)}
                          className="w-full bg-obsidian-canvas border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none"
                        >
                          <option value="anime">{t('workTypeAnime')}</option>
                          <option value="series">{t('workTypeSeries')}</option>
                          <option value="movie">{t('workTypeMovie')}</option>
                          <option value="game">{t('workTypeGame')}</option>
                          <option value="manga">{t('workTypeManga')}</option>
                          <option value="documentary">{t('workTypeDocumentary')}</option>
                          <option value="other">{t('workTypeOther')}</option>
                        </select>
                      </div>
                      <div className="md:col-span-2">
                        <label className="text-[11px] text-studio-secondary mb-1 block">{t('wsAliasesMatchLabel')}</label>
                        <input
                          type="text"
                          value={ovAliases}
                          onChange={(e) => setOvAliases(e.target.value)}
                          className="w-full bg-obsidian-canvas border border-obsidian-border rounded-md px-3 py-1.5 text-studio-primary outline-none focus:border-brand-primary"
                        />
                      </div>
                    </div>

                    <div>
                      <label className="text-[11px] text-studio-secondary mb-1 block">{t('wsWorldRulesLabel')}</label>
                      <textarea
                        rows={3}
                        value={ovWorldRules}
                        onChange={(e) => setOvWorldRules(e.target.value)}
                        className="w-full bg-obsidian-canvas border border-obsidian-border rounded-md px-3 py-2 text-studio-primary outline-none focus:border-brand-primary"
                      />
                    </div>

                    <div>
                      <label className="text-[11px] text-studio-secondary mb-1 block">{t('wsSynopsisLabel')}</label>
                      <textarea
                        rows={3}
                        value={ovSynopsis}
                        onChange={(e) => setOvSynopsis(e.target.value)}
                        className="w-full bg-obsidian-canvas border border-obsidian-border rounded-md px-3 py-2 text-studio-primary outline-none focus:border-brand-primary"
                      />
                    </div>

                    {activeWork.sources.length > 0 && (
                      <div className="bg-obsidian-canvas border border-obsidian-border rounded-lg p-3 flex flex-col gap-1.5">
                        <span className="text-[11px] font-semibold text-studio-secondary">{t('wsVerifiedSourcesLabel')}</span>
                        <div className="flex flex-wrap gap-2">
                          {activeWork.sources.map((s, i) => (
                            <a
                              key={i}
                              href={s.url}
                              target="_blank"
                              rel="noreferrer"
                              className="px-2 py-1 rounded bg-obsidian-hover border border-obsidian-border text-[10px] text-brand-primary flex items-center gap-1 hover:underline"
                            >
                              <span>{s.provider}</span>
                              <ExternalLink className="w-2.5 h-2.5" />
                            </a>
                          ))}
                        </div>
                      </div>
                    )}

                    <div className="flex items-center justify-between pt-2">
                      <button
                        type="button"
                        onClick={() =>
                          requestConfirm({
                            title: t('wsDeletePermanentTitle'),
                            message: t('wsDeleteConfirm', { title: activeWork.arabic_title || activeWork.canonical_title }),
                            destructive: true,
                            onConfirm: () => deleteWork(activeWork.id),
                          })
                        }
                        className="px-3 py-1.5 rounded-md bg-rose-950/50 hover:bg-rose-900/60 border border-rose-700/50 text-rose-300 text-xs"
                      >
                        {t('wsDeleteWorkBtn')}
                      </button>
                      <button
                        type="button"
                        onClick={handleSaveOverview}
                        className="px-4 py-1.5 rounded-md bg-brand-primary hover:bg-brand-hover text-slate-950 font-bold text-xs flex items-center gap-1.5"
                      >
                        <Save className="w-3.5 h-3.5" />
                        <span>{t('wsSaveChangesBtn')}</span>
                      </button>
                    </div>
                  </div>
                )}

                {tab === 'tm_harvest' && (
                  <WorkTmHarvestTab
                    key={activeWork.id}
                    workId={activeWork.id}
                    onWorkUpdated={async () => {
                      await selectWork(activeWork.id);
                    }}
                  />
                )}

                {tab === 'sync' && (
                  <div className="flex flex-col gap-4 max-w-xl">
                    <div className="bg-obsidian-canvas border border-obsidian-border rounded-xl p-4 flex flex-col gap-3">
                      <span className="font-bold text-studio-primary">{t('wsExportArchiveTitle')}</span>
                      <p className="text-[11px] text-studio-secondary">
                        {t('wsExportArchiveDesc')}
                      </p>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              const blob = await api.exportWorkBlob(activeWork.id, 'json');
                              const url = URL.createObjectURL(blob);
                              const a = document.createElement('a');
                              a.href = url;
                              a.download = `work_${activeWork.id}.json`;
                              document.body.appendChild(a);
                              a.click();
                              a.remove();
                              URL.revokeObjectURL(url);
                            } catch (err: any) {
                              addToast('error', err?.message || t('wsExportFailed'));
                            }
                          }}
                          className="px-3.5 py-2 rounded-md bg-brand-primary text-slate-950 font-bold text-xs flex items-center gap-1.5"
                        >
                          <FileDown className="w-3.5 h-3.5" />
                          <span>{t('wsExportJsonBtn')}</span>
                        </button>
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              const blob = await api.exportWorkBlob(activeWork.id, 'csv');
                              const url = URL.createObjectURL(blob);
                              const a = document.createElement('a');
                              a.href = url;
                              a.download = `work_${activeWork.id}.csv`;
                              document.body.appendChild(a);
                              a.click();
                              a.remove();
                              URL.revokeObjectURL(url);
                            } catch (err: any) {
                              addToast('error', err?.message || t('wsExportFailed'));
                            }
                          }}
                          className="px-3.5 py-2 rounded-md bg-obsidian-hover border border-obsidian-border text-studio-primary text-xs flex items-center gap-1.5"
                        >
                          <FileDown className="w-3.5 h-3.5" />
                          <span>{t('wsExportCsvBtn')}</span>
                        </button>
                      </div>
                    </div>
                  </div>
                )}
              </div>
            </div>
          ) : (
            <div className="flex-1 flex flex-col items-center justify-center text-studio-muted gap-3 p-8">
              <BookMarked className="w-12 h-12 stroke-1 text-slate-600" />
              <p className="text-sm font-semibold text-studio-secondary">{t('wsEmptySelectPrompt')}</p>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => openResearch(null)}
                  className="px-4 py-2 rounded-lg bg-brand-primary text-slate-950 font-bold text-xs flex items-center gap-1.5"
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  <span>{t('worksDeepWebSearchBtn')}</span>
                </button>
                <button
                  type="button"
                  onClick={handleCreateBlankManual}
                  className="px-4 py-2 rounded-lg bg-obsidian-hover border border-obsidian-border text-studio-primary text-xs flex items-center gap-1.5"
                >
                  <Plus className="w-3.5 h-3.5" />
                  <span>{t('worksCreateManualBtn')}</span>
                </button>
              </div>
            </div>
          )}
        </div>
      </div>

      {activeWork && (
        <CharacterEditorModal
          isOpen={charModalOpen}
          onClose={() => setCharModalOpen(false)}
          workId={activeWork.id}
          initialCharacter={editingChar}
          availableCharacterNames={activeWork.characters.map((c) => c.source_name)}
          onSave={async (data, existingId) => {
            await saveCharacter(activeWork.id, data, existingId);
            addToast('success', t('wsCharSavedProtectedToast'));
          }}
        />
      )}
    </div>
  );
};
