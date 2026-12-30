import React, { useEffect, useState } from 'react';
import {
  X,
  Sparkles,
  Loader2,
  Globe,
  CheckCircle2,
  AlertTriangle,
  Link2,
  ShieldCheck,
} from 'lucide-react';
import { api } from '../../services/api';
import { useProjectStore } from '../../store/projectStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useWorksStore } from '../../store/worksStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { CharacterGender, CharacterRole, MediaWorkType, WorkArchiveItem } from '../../core/types';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  targetWorkId?: string | null;
}

export const DeepResearchModal: React.FC<Props> = ({ isOpen, onClose, targetWorkId }) => {
  const currentProject = useProjectStore((s) => s.currentProject);
  const config = useSettingsStore((s) => s.config);
  const works = useWorksStore((s) => s.works);
  const fetchWorks = useWorksStore((s) => s.fetchWorks);
  const selectWork = useWorksStore((s) => s.selectWork);
  const linkToProject = useWorksStore((s) => s.linkToProject);
  const openStudio = useWorksStore((s) => s.openStudio);
  const addToast = useToastStore((s) => s.addToast);
  const t = useI18nStore((s) => s.t);

  const [query, setQuery] = useState('');
  const [mediaType, setMediaType] = useState<MediaWorkType>('anime');
  const [useLlm, setUseLlm] = useState(true);
  const [useDialogue, setUseDialogue] = useState(true);
  const [customUrlsText, setCustomUrlsText] = useState('');
  const [isResearching, setIsResearching] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [liveStage, setLiveStage] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [previewWork, setPreviewWork] = useState<WorkArchiveItem | null>(null);
  const [excludedCharIds, setExcludedCharIds] = useState<Set<string>>(new Set());
  const [newAliasInputs, setNewAliasInputs] = useState<Record<string, string>>({});
  const [syncToSeriesBible, setSyncToSeriesBible] = useState(true);

  useEffect(() => {
    if (!isOpen) return;
    setPreviewWork(null);
    setExcludedCharIds(new Set());
    setNewAliasInputs({});
    setSyncToSeriesBible(Boolean(currentProject?.series_bible_id));
    setErrorMsg(null);
    setLiveStage(null);
    if (targetWorkId) {
      const existing = works.find((w) => w.id === targetWorkId);
      if (existing) {
        setQuery(existing.canonical_title);
        setMediaType(existing.media_type);
        return;
      }
    }
    const projName = currentProject?.original_filename || currentProject?.name || '';
    setQuery(projName);
  }, [isOpen, targetWorkId, currentProject?.id]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isResearching && !isSaving) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, isResearching, isSaving, onClose]);

  if (!isOpen) return null;

  const handleRunResearch = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!query.trim()) return;
    setIsResearching(true);
    setErrorMsg(null);
    setPreviewWork(null);
    setLiveStage(t('researchConnectingStage'));

    const taskId = createTaskId('research');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'work_research',
      title: t('researchTaskTitle'),
      stage: t('researchTaskStage'),
      filename: query.trim(),
      percent: 10,
      mode: 'background',
      cancellable: false,
    });

    try {
      const customUrls = customUrlsText
        .split(/[\n,]+/)
        .map((u) => u.trim())
        .filter(Boolean);

      const res = await api.researchWork({
        query: query.trim(),
        media_type: mediaType,
        work_id: targetWorkId || undefined,
        project_id: useDialogue && currentProject ? currentProject.id : undefined,
        mode: 'preview',
        config: useLlm ? config : undefined,
        task_id: taskId,
        custom_urls: customUrls.length > 0 ? customUrls : undefined,
        use_llm: useLlm,
      });
      setPreviewWork(res.work);
      setExcludedCharIds(new Set());
      setNewAliasInputs({});
      useTaskStore.getState().completeTask(taskId, t('researchTaskDone'), 1200);
    } catch (err: any) {
      const msg = err?.message || t('researchFailed');
      setErrorMsg(msg);
      useTaskStore.getState().failTask(taskId, msg);
    } finally {
      setIsResearching(false);
      setLiveStage(null);
    }
  };

  const handlePreviewGenderChange = (charId: string, nextGender: CharacterGender) => {
    if (!previewWork) return;
    setPreviewWork({
      ...previewWork,
      characters: previewWork.characters.map((c) => (c.id === charId ? { ...c, gender: nextGender } : c)),
    });
  };

  const handlePreviewRoleChange = (charId: string, nextRole: CharacterRole) => {
    if (!previewWork) return;
    setPreviewWork({
      ...previewWork,
      characters: previewWork.characters.map((c) => (c.id === charId ? { ...c, role: nextRole } : c)),
    });
  };

  const handlePreviewArabicNameChange = (charId: string, nextArabicName: string) => {
    if (!previewWork) return;
    setPreviewWork({
      ...previewWork,
      characters: previewWork.characters.map((c) => (c.id === charId ? { ...c, arabic_name: nextArabicName } : c)),
    });
  };

  const handleToggleApproveChar = (charId: string) => {
    setExcludedCharIds((prev) => {
      const next = new Set(prev);
      if (next.has(charId)) {
        next.delete(charId);
      } else {
        next.add(charId);
      }
      return next;
    });
  };

  const handleRemoveAlias = (charId: string, aliasToRemove: string) => {
    if (!previewWork) return;
    setPreviewWork({
      ...previewWork,
      characters: previewWork.characters.map((c) =>
        c.id === charId ? { ...c, aliases: c.aliases.filter((a) => a !== aliasToRemove) } : c
      ),
    });
  };

  const handleAddAlias = (charId: string) => {
    if (!previewWork) return;
    const raw = (newAliasInputs[charId] || '').trim();
    if (!raw) return;
    setPreviewWork({
      ...previewWork,
      characters: previewWork.characters.map((c) => {
        if (c.id !== charId) return c;
        const canonical = c.arabic_name.trim();
        if (raw === canonical || raw.toLowerCase() === c.source_name.trim().toLowerCase()) {
          return c;
        }
        const exists = c.aliases.some((a) => a.trim().toLowerCase() === raw.toLowerCase());
        if (exists) return c;
        return { ...c, aliases: [...c.aliases, raw] };
      }),
    });
    setNewAliasInputs((prev) => ({ ...prev, [charId]: '' }));
  };

  const handleApproveAndSave = async () => {
    if (!previewWork) return;
    setIsSaving(true);
    setErrorMsg(null);
    try {
      const approvedCharacters = previewWork.characters
        .filter((c) => !excludedCharIds.has(c.id))
        .map((c) => {
          const cleanArabic = c.arabic_name.trim();
          const seen = new Set<string>();
          const dedupAliases = c.aliases
            .map((a) => a.trim())
            .filter((a) => {
              if (!a || a === cleanArabic || a.toLowerCase() === c.source_name.trim().toLowerCase()) {
                return false;
              }
              const k = a.toLowerCase();
              if (seen.has(k)) return false;
              seen.add(k);
              return true;
            });
          return {
            ...c,
            arabic_name: cleanArabic,
            aliases: dedupAliases,
            is_locked: false,
          };
        });

      const approvedWork: WorkArchiveItem = {
        ...previewWork,
        characters: approvedCharacters,
        terms: previewWork.terms.map((tm) => ({ ...tm, is_locked: false })),
      };

      let finalWork: WorkArchiveItem;
      if (targetWorkId) {
        const res = await api.mergeWork(targetWorkId, approvedWork);
        finalWork = res.work;
        if (currentProject && finalWork) {
          await linkToProject(finalWork.id, currentProject.id);
        }
        if (res.merge_summary) {
          addToast(
            'success',
            t('researchMergedToast', {
              chars: res.merge_summary.added_characters,
              terms: res.merge_summary.added_terms,
              locked: res.merge_summary.skipped_locked_characters + res.merge_summary.skipped_locked_terms,
            })
          );
        }
      } else {
        const imported = await api.importWorksJson(approvedWork);
        finalWork = imported.works?.[0];
        if (!finalWork) {
          throw new Error(t('researchNoWorkReturned'));
        }
        if (currentProject) {
          await linkToProject(finalWork.id, currentProject.id);
        }
        addToast('success', t('researchSavedToast', { title: finalWork.arabic_title || finalWork.canonical_title }));
      }

      if (syncToSeriesBible && currentProject?.series_bible_id && finalWork) {
        await api.importSeriesBibleFromWork({
          work_id: finalWork.id,
          target_bible_id: currentProject.series_bible_id,
          bind_project_id: currentProject.id,
        }).catch(() => {});
      }

      await fetchWorks();
      if (finalWork) {
        await selectWork(finalWork.id);
      }
      onClose();
      if (finalWork) {
        openStudio(finalWork.id);
      }
    } catch (err: any) {
      setErrorMsg(err?.message || t('researchSaveFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  const unknownGenders = previewWork
    ? previewWork.characters.filter((c) => !c.gender || c.gender === 'unknown').length
    : 0;

  return (
    <div
      className="fixed inset-0 z-[55] bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={() => { if (!isResearching && !isSaving) onClose(); }}
    >
      <div
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-3xl max-h-[90vh] shadow-2xl overflow-hidden flex flex-col text-xs text-studio-primary"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2 font-bold text-sm text-studio-primary">
            <Globe className="w-4 h-4 text-brand-primary" />
            <span>{targetWorkId ? t('researchModalEnrichTitle') : t('researchModalNewTitle')}</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={isResearching || isSaving}
            className="p-1 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated disabled:opacity-40"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 flex flex-col gap-4 overflow-y-auto">
          {errorMsg && (
            <div className="p-2.5 rounded bg-rose-950/60 border border-rose-700/50 text-status-danger text-xs">
              {errorMsg}
            </div>
          )}

          {/* Search Form */}
          <form onSubmit={handleRunResearch} className="bg-obsidian-canvas border border-obsidian-border rounded-lg p-3.5 flex flex-col gap-3">
            <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
              <div className="md:col-span-2">
                <label className="text-[11px] text-studio-secondary mb-1 block">{t('researchQueryLabel')}</label>
                <input
                  type="text"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={t('researchQueryPlaceholder')}
                  className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-3 py-1.5 text-studio-primary outline-none focus:border-brand-primary"
                />
              </div>
              <div>
                <label className="text-[11px] text-studio-secondary mb-1 block">{t('researchMediaTypeLabel')}</label>
                <select
                  value={mediaType}
                  onChange={(e) => setMediaType(e.target.value as MediaWorkType)}
                  className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none"
                >
                  <option value="anime">{t('workTypeAnime')}</option>
                  <option value="series">{t('researchTypeSeriesLong')}</option>
                  <option value="movie">{t('workTypeMovie')}</option>
                  <option value="game">{t('researchTypeGameLong')}</option>
                  <option value="manga">{t('workTypeManga')}</option>
                  <option value="documentary">{t('workTypeDocumentary')}</option>
                  <option value="other">{t('workTypeOther')}</option>
                </select>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-4 text-[11px] text-studio-secondary">
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={useLlm}
                  onChange={(e) => setUseLlm(e.target.checked)}
                  className="accent-brand-primary"
                />
                <span>{t('researchUseAiSynth')}</span>
              </label>
              {currentProject && (
                <label className="flex items-center gap-1.5 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={useDialogue}
                    onChange={(e) => setUseDialogue(e.target.checked)}
                    className="accent-brand-primary"
                  />
                  <span>{t('researchAnalyzeSample')}</span>
                </label>
              )}
            </div>

            <div>
              <label className="text-[10px] text-studio-muted mb-1 block">{t('researchWikiUrlsLabel')}</label>
              <input
                type="text"
                value={customUrlsText}
                onChange={(e) => setCustomUrlsText(e.target.value)}
                placeholder="https://attackontitan.fandom.com"
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1 text-[11px] text-studio-secondary outline-none ltr-isolated"
              />
            </div>

            <div className="flex items-center justify-between pt-1">
              <span className="text-[10px] text-studio-muted">
                {t('researchSourcesNote')}
              </span>
              <button
                type="submit"
                disabled={isResearching || !query.trim()}
                className="px-4 py-1.5 rounded-md bg-brand-primary hover:bg-brand-hover disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5"
              >
                {isResearching ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Sparkles className="w-3.5 h-3.5" />}
                <span>{isResearching ? t('researchRunningBtn') : t('researchStartBtn')}</span>
              </button>
            </div>
          </form>

          {isResearching && liveStage && (
            <div className="flex items-center gap-2.5 p-3 rounded-lg bg-indigo-950/30 border border-indigo-700/40 text-accent-indigo text-xs">
              <Loader2 className="w-4 h-4 animate-spin text-brand-primary shrink-0" />
              <span>{liveStage}</span>
            </div>
          )}

          {/* Preview Results */}
          {previewWork && (
            <div className="flex flex-col gap-3 border border-emerald-700/40 bg-obsidian-canvas rounded-lg p-4">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <div className="flex items-center gap-2">
                    <CheckCircle2 className="w-4 h-4 text-emerald-400" />
                    <h4 className="font-bold text-sm text-studio-primary">
                      {previewWork.arabic_title || previewWork.canonical_title}
                    </h4>
                  </div>
                  <p className="text-[11px] text-studio-secondary mt-0.5 ltr-isolated">
                    {previewWork.canonical_title} • {previewWork.aliases.slice(0, 4).join(' • ')}
                  </p>
                </div>
                <span className="px-2 py-0.5 rounded bg-emerald-950/60 border border-emerald-700/40 text-emerald-300 text-[10px]">
                  {t('worksCountsCompact', { chars: previewWork.characters.length, terms: previewWork.terms.length })}
                </span>
              </div>

              {targetWorkId && (
                <div className="flex items-center gap-2 p-2 rounded bg-amber-950/30 border border-amber-700/40 text-status-warning text-[11px]">
                  <ShieldCheck className="w-4 h-4 shrink-0" />
                  <span>{t('researchMergeProtectNote')}</span>
                </div>
              )}

              {unknownGenders > 0 && (
                <div className="flex items-center gap-2 p-2 rounded bg-amber-950/40 border border-amber-700/50 text-status-warning text-[11px]">
                  <AlertTriangle className="w-4 h-4 shrink-0" />
                  <span>{t('researchUnknownGendersWarn', { count: unknownGenders })}</span>
                </div>
              )}

              <div className="flex items-center justify-between gap-2 text-[11px] text-studio-secondary px-1">
                <span>{t('researchApprovalNote')}</span>
                <span className="font-mono text-emerald-300 shrink-0">
                  {t('researchApprovedCount', {
                    approved: previewWork.characters.filter((c) => !excludedCharIds.has(c.id)).length,
                    total: previewWork.characters.length,
                  })}
                </span>
              </div>

              {/* Characters Preview */}
              <div className="max-h-72 overflow-y-auto flex flex-col gap-2">
                {previewWork.characters.map((ch) => {
                  const isApproved = !excludedCharIds.has(ch.id);
                  return (
                    <div
                      key={ch.id}
                      className={`flex flex-col gap-2 p-2.5 rounded bg-obsidian-card border transition-opacity ${
                        isApproved ? 'border-obsidian-border' : 'border-obsidian-border/50 opacity-50'
                      }`}
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-2 min-w-0 flex-1">
                          <input
                            type="checkbox"
                            checked={isApproved}
                            onChange={() => handleToggleApproveChar(ch.id)}
                            className="accent-emerald-500 shrink-0"
                          />
                          <input
                            type="text"
                            value={ch.arabic_name}
                            onChange={(e) => handlePreviewArabicNameChange(ch.id, e.target.value)}
                            placeholder={t('researchArabicNamePlaceholder')}
                            className="w-36 bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-xs font-semibold text-studio-primary outline-none focus:border-emerald-500"
                            dir="rtl"
                          />
                          <span className="text-[10px] text-studio-secondary ltr-isolated truncate">({ch.source_name})</span>
                        </div>
                        <div className="flex items-center gap-1.5 shrink-0">
                          <select
                            value={ch.role}
                            onChange={(e) => handlePreviewRoleChange(ch.id, e.target.value as CharacterRole)}
                            className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-primary outline-none"
                          >
                            <option value="main">{t('researchRoleMainBadge')}</option>
                            <option value="supporting">{t('researchRoleSupporting')}</option>
                            <option value="antagonist">{t('researchRoleAntagonist')}</option>
                            <option value="minor">{t('researchRoleMinor')}</option>
                          </select>
                          <select
                            value={ch.gender}
                            onChange={(e) => handlePreviewGenderChange(ch.id, e.target.value as CharacterGender)}
                            className={`bg-obsidian-hover border rounded px-2 py-1 text-[11px] outline-none ${
                              ch.gender === 'unknown' ? 'border-amber-500 text-amber-300' : 'border-obsidian-border text-studio-primary'
                            }`}
                          >
                            <option value="male">{t('charGenderMale')}</option>
                            <option value="female">{t('charGenderFemale')}</option>
                            <option value="neutral">{t('charGenderNeutral')}</option>
                            <option value="unknown">{t('charGenderUnknown')}</option>
                          </select>
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5 ps-6">
                        <span className="text-[10px] text-studio-muted">{t('researchVariantsLabel')}:</span>
                        {ch.aliases.length === 0 ? (
                          <span className="text-[10px] text-studio-muted italic">{t('researchNoVariants')}</span>
                        ) : (
                          ch.aliases.map((alias) => (
                            <span
                              key={alias}
                              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border text-[10px] text-studio-primary"
                            >
                              <span>{alias}</span>
                              <button
                                type="button"
                                onClick={() => handleRemoveAlias(ch.id, alias)}
                                className="text-studio-muted hover:text-rose-400"
                                aria-label={t('researchRemoveVariantAria', { alias })}
                              >
                                <X className="w-2.5 h-2.5" />
                              </button>
                            </span>
                          ))
                        )}
                        <div className="inline-flex items-center gap-1">
                          <input
                            type="text"
                            value={newAliasInputs[ch.id] || ''}
                            onChange={(e) => setNewAliasInputs((prev) => ({ ...prev, [ch.id]: e.target.value }))}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') {
                                e.preventDefault();
                                handleAddAlias(ch.id);
                              }
                            }}
                            placeholder={t('researchAddVariantPlaceholder')}
                            className="w-24 bg-obsidian-hover border border-obsidian-border rounded px-1.5 py-0.5 text-[10px] text-studio-primary outline-none focus:border-emerald-500"
                            dir="rtl"
                          />
                          <button
                            type="button"
                            onClick={() => handleAddAlias(ch.id)}
                            className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border text-[10px] text-emerald-300 hover:border-emerald-500"
                          >
                            {t('researchAddVariantBtn')}
                          </button>
                        </div>
                      </div>
                      {ch.speech_style && (
                        <p className="text-[10px] text-studio-secondary truncate ps-6">{ch.speech_style}</p>
                      )}
                    </div>
                  );
                })}
              </div>

              {/* Terms Preview */}
              {previewWork.terms.length > 0 && (
                <div className="flex flex-wrap gap-1.5 pt-1">
                  {previewWork.terms.slice(0, 10).map((term) => (
                    <span
                      key={term.id}
                      className="px-2 py-1 rounded bg-obsidian-card border border-obsidian-border text-[10px] text-studio-secondary"
                    >
                      {term.term} ➔ <strong className="text-emerald-400">{term.target}</strong>
                      {term.plural_target ? ` / ${term.plural_target}` : ''}
                    </span>
                  ))}
                </div>
              )}

              <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-obsidian-border">
                {currentProject?.series_bible_id ? (
                  <label className="flex items-center gap-1.5 text-[11px] text-studio-secondary cursor-pointer">
                    <input
                      type="checkbox"
                      checked={syncToSeriesBible}
                      onChange={(e) => setSyncToSeriesBible(e.target.checked)}
                      className="accent-emerald-500"
                    />
                    <span>{t('researchSyncBibleLabel')}</span>
                  </label>
                ) : (
                  <div />
                )}
                <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="px-4 py-1.5 rounded-md bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-secondary"
                >
                  {t('researchCloseBtn')}
                </button>
                <button
                  type="button"
                  onClick={handleApproveAndSave}
                  disabled={isSaving}
                  className="px-4 py-1.5 rounded-md bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-white font-bold flex items-center gap-1.5"
                >
                  {isSaving ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Link2 className="w-3.5 h-3.5" />}
                  <span>{targetWorkId ? t('researchMergeSaveBtn') : t('researchApproveSaveBtn')}</span>
                </button>
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
