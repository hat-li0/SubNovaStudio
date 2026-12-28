import React, { useEffect, useRef, useState } from 'react';
import {
  BookMarked,
  Sparkles,
  Plus,
  Maximize2,
  Link2,
  Unlink,
  Search,
  AlertTriangle,
  Users,
  BookOpen,
  Trash2,
  Download,
  Upload,
  Loader2,
} from 'lucide-react';
import { useWorksStore } from '../../store/worksStore';
import { useProjectStore } from '../../store/projectStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';

export const WorksArchivePanel: React.FC = () => {
  const currentProject = useProjectStore((s) => s.currentProject);
  const works = useWorksStore((s) => s.works);
  const linkedWork = useWorksStore((s) => s.linkedWork);
  const isLoading = useWorksStore((s) => s.isLoading);
  const fetchWorks = useWorksStore((s) => s.fetchWorks);
  const openStudio = useWorksStore((s) => s.openStudio);
  const openResearch = useWorksStore((s) => s.openResearch);
  const createWork = useWorksStore((s) => s.createWork);
  const linkToProject = useWorksStore((s) => s.linkToProject);
  const unlinkProject = useWorksStore((s) => s.unlinkProject);
  const deleteWork = useWorksStore((s) => s.deleteWork);
  const addToast = useToastStore((s) => s.addToast);
  const requestConfirm = useToastStore((s) => s.requestConfirm);
  const t = useI18nStore((s) => s.t);
  const [isSyncingBible, setIsSyncingBible] = useState(false);
  const [isExportingPack, setIsExportingPack] = useState(false);
  const [isImportingPack, setIsImportingPack] = useState(false);
  const packInputRef = useRef<HTMLInputElement>(null);

  const handleExportPack = async () => {
    if (isExportingPack) return;
    setIsExportingPack(true);
    try {
      let bibleId = currentProject?.series_bible_id || null;
      let exportName = linkedWork?.canonical_title || currentProject?.name || 'subnova-pack';

      if (!bibleId) {
        const { bibles } = await api.listSeriesBibles();
        const workCanonical = linkedWork?.canonical_title?.trim().toLowerCase();
        const workArabic = linkedWork?.arabic_title?.trim().toLowerCase();
        const projName = currentProject?.name?.trim().toLowerCase();
        const matched = bibles.find((b) => {
          const bt = b.title.trim().toLowerCase();
          const ba = b.arabic_title.trim().toLowerCase();
          return (
            (workCanonical && bt === workCanonical) ||
            (workArabic && ba && ba === workArabic) ||
            (projName && (bt === projName || (ba && ba === projName)))
          );
        });
        if (matched) {
          bibleId = matched.id;
          exportName = matched.title || exportName;
        }
      }

      if (!bibleId) {
        addToast('info', t('packNoBibleHint'));
        return;
      }

      const blob = await api.exportSubnovaPackBlob(
        bibleId,
        currentProject?.id ?? null,
        linkedWork?.id ?? null
      );
      const safeName =
        exportName
          .replace(/[^a-zA-Z0-9\u0600-\u06FF._-]+/g, '_')
          .replace(/^_+|_+$/g, '') || 'subnova-pack';
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `${safeName}.subnova-pack`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
      addToast('success', t('packExportSuccess'));
    } catch (err: any) {
      addToast('error', err?.message || t('taskFailed'));
    } finally {
      setIsExportingPack(false);
    }
  };

  const handleImportPackChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file || isImportingPack) return;
    setIsImportingPack(true);
    try {
      const res = await api.importSubnovaPack(file, currentProject?.id ?? null);
      await fetchWorks().catch(() => {});
      if (res.bound_project_id && currentProject && res.bound_project_id === currentProject.id) {
        const refreshed = await api.getProject(currentProject.id);
        useProjectStore.getState().syncProjectFromServer(refreshed);
      }
      addToast(
        'success',
        t('packImportSuccess', {
          chars: res.characters_imported,
          glossary: res.glossary_imported,
          tm: res.series_tm_imported,
        })
      );
    } catch (err: any) {
      addToast('error', err?.message || t('taskFailed'));
    } finally {
      setIsImportingPack(false);
    }
  };

  const mediaTypeLabel = (type: string) => {
    switch (type) {
      case 'anime': return t('workTypeAnime');
      case 'series': return t('workTypeSeries');
      case 'movie': return t('workTypeMovie');
      case 'game': return t('workTypeGame');
      case 'manga': return t('workTypeManga');
      case 'documentary': return t('workTypeDocumentary');
      case 'other': return t('workTypeOther');
      default: return type;
    }
  };

  const handleSyncToSeriesBible = async (workId: string) => {
    setIsSyncingBible(true);
    try {
      const res = await api.importSeriesBibleFromWork({
        work_id: workId,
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

  const [searchQ, setSearchQ] = useState('');
  const [showQuickCreate, setShowQuickCreate] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newArabicTitle, setNewArabicTitle] = useState('');
  const [newType, setNewType] = useState<'anime' | 'series' | 'movie' | 'game' | 'other'>('anime');

  useEffect(() => {
    fetchWorks().catch(() => {});
  }, []);

  const filteredWorks = works.filter((w) => {
    if (!searchQ.trim()) return true;
    const q = searchQ.trim().toLowerCase();
    return (
      w.canonical_title.toLowerCase().includes(q) ||
      w.arabic_title.toLowerCase().includes(q) ||
      w.aliases.some((a) => a.toLowerCase().includes(q))
    );
  });

  const unknownGenderCount = linkedWork
    ? linkedWork.characters.filter((c) => !c.gender || c.gender === 'unknown').length
    : 0;

  const handleQuickCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newTitle.trim()) return;
    try {
      const created = await createWork({
        canonical_title: newTitle.trim(),
        arabic_title: newArabicTitle.trim(),
        media_type: newType,
      });
      if (currentProject) {
        await linkToProject(created.id, currentProject.id);
      }
      setNewTitle('');
      setNewArabicTitle('');
      setShowQuickCreate(false);
      addToast('success', t('worksCreatedToast', { title: created.arabic_title || created.canonical_title }));
      openStudio(created.id);
    } catch (err: any) {
      addToast('error', err?.message || t('worksCreateFailed'));
    }
  };

  return (
    <div className="flex flex-col h-full bg-obsidian-card p-3.5 text-xs text-studio-secondary gap-3 overflow-y-auto select-none">
      {/* Header */}
      <div className="flex items-center justify-between border-b border-obsidian-border pb-2.5">
        <div className="flex items-center gap-2 font-bold text-studio-primary">
          <BookMarked className="w-4 h-4 text-brand-primary" />
          <span>{t('worksPanelTitle')}</span>
        </div>
        <button
          type="button"
          onClick={() => openStudio(linkedWork?.id || null)}
          className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-brand-primary/15 hover:bg-brand-primary/25 text-brand-primary border border-brand-primary/40 text-[11px] font-semibold transition-colors"
        >
          <Maximize2 className="w-3 h-3" />
          <span>{t('worksStudioBtn')}</span>
        </button>
      </div>

      {/* .subnova-pack Export & Import Controls */}
      <div className="grid grid-cols-2 gap-2">
        <button
          type="button"
          onClick={handleExportPack}
          disabled={isExportingPack}
          className="py-1.5 px-2 rounded-md bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-studio-primary font-medium text-[11px] flex items-center justify-center gap-1.5 transition-colors disabled:opacity-50"
        >
          {isExportingPack ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-indigo-400" />
          ) : (
            <Download className="w-3.5 h-3.5 text-indigo-400" />
          )}
          <span>{t('packExportBtn')}</span>
        </button>
        <button
          type="button"
          onClick={() => packInputRef.current?.click()}
          disabled={isImportingPack}
          className="py-1.5 px-2 rounded-md bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-studio-primary font-medium text-[11px] flex items-center justify-center gap-1.5 transition-colors disabled:opacity-50"
        >
          {isImportingPack ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-400" />
          ) : (
            <Upload className="w-3.5 h-3.5 text-emerald-400" />
          )}
          <span>{t('packImportBtn')}</span>
        </button>
        <input
          ref={packInputRef}
          type="file"
          accept=".subnova-pack,.zip"
          onChange={handleImportPackChange}
          className="hidden"
        />
      </div>

      {/* Linked Work Card */}
      {linkedWork ? (
        <div className="bg-obsidian-canvas border border-brand-primary/40 rounded-lg p-3 flex flex-col gap-2">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <span className="px-1.5 py-0.5 rounded bg-brand-primary/20 text-brand-primary text-[9px] font-bold">
                  {t('worksLinkedBadge')}
                </span>
                <span className="px-1.5 py-0.5 rounded bg-obsidian-hover text-studio-secondary text-[9px]">
                  {mediaTypeLabel(linkedWork.media_type)}
                </span>
              </div>
              <h4 className="font-bold text-studio-primary text-sm truncate mt-1">
                {linkedWork.arabic_title || linkedWork.canonical_title}
              </h4>
              {linkedWork.arabic_title && (
                <p className="text-[11px] text-studio-secondary truncate ltr-isolated">{linkedWork.canonical_title}</p>
              )}
            </div>
            {currentProject && (
              <button
                type="button"
                onClick={() => unlinkProject(currentProject.id).catch((err: any) => addToast('error', err?.message || t('worksUnlinkFailed')))}
                title={t('worksUnlinkTitle')}
                className="p-1.5 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-rose-400 transition-colors"
              >
                <Unlink className="w-3.5 h-3.5" />
              </button>
            )}
          </div>

          <div className="flex items-center gap-3 text-[11px] text-studio-secondary">
            <span className="flex items-center gap-1">
              <Users className="w-3.5 h-3.5 text-signal-cyan" />
              <span>{t('worksCharsCount', { count: linkedWork.characters.length })}</span>
            </span>
            <span className="flex items-center gap-1">
              <BookOpen className="w-3.5 h-3.5 text-emerald-400" />
              <span>{t('worksTermsCount', { count: linkedWork.terms.length })}</span>
            </span>
          </div>

          {unknownGenderCount > 0 && (
            <div className="flex items-center gap-1.5 px-2 py-1.5 rounded bg-amber-950/50 border border-amber-700/50 text-amber-300 text-[10px]">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
              <span>{t('worksUnknownGenderBanner', { count: unknownGenderCount })}</span>
            </div>
          )}

          <div className="flex flex-wrap items-center gap-2 pt-1">
            <button
              type="button"
              onClick={() => openStudio(linkedWork.id)}
              className="flex-1 py-1.5 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary font-medium text-[11px] transition-colors"
            >
              {t('worksEditCharsStyle')}
            </button>
            <button
              type="button"
              disabled={isSyncingBible}
              onClick={() => handleSyncToSeriesBible(linkedWork.id)}
              className="flex-1 py-1.5 rounded bg-emerald-600/20 hover:bg-emerald-600/30 border border-emerald-500/40 text-emerald-300 font-medium text-[11px] transition-colors disabled:opacity-40"
            >
              {isSyncingBible ? t('importFromWorkRunning') : t('syncToSeriesBibleBtn')}
            </button>
            <button
              type="button"
              onClick={() => openResearch(linkedWork.id)}
              className="px-2.5 py-1.5 rounded bg-indigo-600/25 hover:bg-indigo-600/40 border border-indigo-500/40 text-indigo-300 text-[11px] flex items-center gap-1 transition-colors"
            >
              <Sparkles className="w-3 h-3" />
              <span>{t('worksEnrichWeb')}</span>
            </button>
          </div>
        </div>
      ) : (
        <div className="bg-obsidian-canvas border border-dashed border-obsidian-border rounded-lg p-3 flex flex-col gap-2 text-center">
          <p className="text-[11px] text-studio-secondary">
            {t('worksEmptyLinkedHint')}
          </p>
          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              onClick={() => openResearch(null)}
              className="py-1.5 px-2 rounded-md bg-brand-primary hover:bg-brand-hover text-slate-950 font-bold text-[11px] flex items-center justify-center gap-1 transition-colors"
            >
              <Sparkles className="w-3.5 h-3.5" />
              <span>{t('worksDeepWebSearchBtn')}</span>
            </button>
            <button
              type="button"
              onClick={() => setShowQuickCreate((v) => !v)}
              className="py-1.5 px-2 rounded-md bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary font-medium text-[11px] flex items-center justify-center gap-1 transition-colors"
            >
              <Plus className="w-3.5 h-3.5 text-brand-primary" />
              <span>{t('worksCreateManualBtn')}</span>
            </button>
          </div>
        </div>
      )}

      {/* Action Buttons Row when linked */}
      {linkedWork && (
        <div className="grid grid-cols-2 gap-2">
          <button
            type="button"
            onClick={() => openResearch(null)}
            className="py-1.5 px-2 rounded-md bg-indigo-600/20 hover:bg-indigo-600/35 border border-indigo-500/40 text-accent-indigo font-medium text-[11px] flex items-center justify-center gap-1 transition-colors"
          >
            <Sparkles className="w-3.5 h-3.5" />
            <span>{t('worksSearchNewBtn')}</span>
          </button>
          <button
            type="button"
            onClick={() => setShowQuickCreate((v) => !v)}
            className="py-1.5 px-2 rounded-md bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary font-medium text-[11px] flex items-center justify-center gap-1 transition-colors"
          >
            <Plus className="w-3.5 h-3.5 text-brand-primary" />
            <span>{t('worksNewManualBtn')}</span>
          </button>
        </div>
      )}

      {/* Quick Manual Work Form */}
      {showQuickCreate && (
        <form
          onSubmit={handleQuickCreate}
          className="bg-obsidian-canvas border border-obsidian-border rounded-lg p-3 flex flex-col gap-2"
        >
          <span className="text-[11px] font-semibold text-studio-primary">{t('worksManualFormTitle')}</span>
          <input
            type="text"
            value={newTitle}
            onChange={(e) => setNewTitle(e.target.value)}
            placeholder={t('worksCanonicalPlaceholder')}
            className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-brand-primary"
          />
          <input
            type="text"
            value={newArabicTitle}
            onChange={(e) => setNewArabicTitle(e.target.value)}
            placeholder={t('worksArabicTitlePlaceholder')}
            className="bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-brand-primary font-arabic"
          />
          <div className="flex items-center gap-2">
            <select
              value={newType}
              onChange={(e) => setNewType(e.target.value as any)}
              className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2 py-1.5 text-xs text-studio-primary outline-none"
            >
              <option value="anime">{t('workTypeAnime')}</option>
              <option value="series">{t('workTypeSeries')}</option>
              <option value="movie">{t('workTypeMovie')}</option>
              <option value="game">{t('workTypeGame')}</option>
              <option value="other">{t('workTypeOther')}</option>
            </select>
            <button
              type="submit"
              disabled={!newTitle.trim()}
              className="px-3 py-1.5 rounded bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold text-xs"
            >
              {t('worksSaveAndOpen')}
            </button>
          </div>
        </form>
      )}

      {/* Search Saved Archive */}
      <div className="flex items-center gap-2 bg-obsidian-canvas border border-obsidian-border rounded-md px-2.5 py-1.5">
        <Search className="w-3.5 h-3.5 text-studio-muted shrink-0" />
        <input
          type="search"
          value={searchQ}
          onChange={(e) => setSearchQ(e.target.value)}
          placeholder={t('worksSearchArchivePlaceholder')}
          className="w-full bg-transparent text-xs text-studio-primary outline-none"
        />
      </div>

      {/* Works List */}
      <div className="flex-1 flex flex-col gap-1.5 overflow-y-auto">
        {isLoading && works.length === 0 ? (
          <div className="text-center py-6 text-studio-muted">{t('worksLoadingArchive')}</div>
        ) : filteredWorks.length === 0 ? (
          <div className="text-center py-6 text-studio-muted">{t('worksNoArchiveMatches')}</div>
        ) : (
          filteredWorks.map((w) => {
            const isLinked = linkedWork?.id === w.id;
            return (
              <div
                key={w.id}
                className={`p-2.5 rounded-lg border transition-colors flex flex-col gap-1.5 ${
                  isLinked
                    ? 'bg-brand-primary/10 border-brand-primary/50'
                    : 'bg-obsidian-canvas border-obsidian-border hover:border-studio-border'
                }`}
              >
                <div className="flex items-start justify-between gap-2">
                  <button
                    type="button"
                    onClick={() => openStudio(w.id)}
                    className="text-start min-w-0 flex-1"
                  >
                    <div className="font-semibold text-studio-primary truncate">
                      {w.arabic_title || w.canonical_title}
                    </div>
                    {w.arabic_title && (
                      <div className="text-[10px] text-studio-secondary truncate ltr-isolated">{w.canonical_title}</div>
                    )}
                  </button>
                  <div className="flex items-center gap-1 shrink-0">
                    {currentProject && !isLinked && (
                      <button
                        type="button"
                        onClick={() => linkToProject(w.id, currentProject.id).catch((err: any) => addToast('error', err?.message || t('worksLinkFailed')))}
                        title={t('worksLinkToProjectTitle')}
                        className="p-1 rounded bg-obsidian-hover hover:bg-brand-primary/20 text-studio-secondary hover:text-brand-primary transition-colors"
                      >
                        <Link2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() =>
                        requestConfirm({
                          title: t('worksDeleteTitle'),
                          message: t('worksDeleteConfirm', { title: w.arabic_title || w.canonical_title }),
                          destructive: true,
                          onConfirm: () => deleteWork(w.id),
                        })
                      }
                      title={t('worksDeleteBtnTitle')}
                      className="p-1 rounded hover:bg-rose-950/60 text-studio-muted hover:text-rose-400 transition-colors"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
                <div className="flex items-center justify-between text-[10px] text-studio-muted">
                  <span>
                    {t('worksCountsCompact', { chars: w.character_count, terms: w.term_count })}
                  </span>
                  <span className="px-1.5 py-0.2 rounded bg-obsidian-hover text-studio-secondary">
                    {mediaTypeLabel(w.media_type)}
                  </span>
                </div>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
};
