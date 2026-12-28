import React, { useEffect, useMemo, useRef, useState } from 'react';
import { History, X, Plus, Trash2, RotateCcw, Check, Lock, Loader2, AlertCircle } from 'lucide-react';
import { useProjectStore } from '../../store/projectStore';
import { useHistoryStore } from '../../store/historyStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import type { TranslationKey } from '../../core/locales';
import { api, ProjectSnapshot, ProjectSnapshotSummary } from '../../services/api';

interface Props {
  isOpen: boolean;
  onClose: () => void;
}

const TRIGGER_LABELS: Record<string, { labelKey: TranslationKey; cls: string }> = {
  manual: { labelKey: 'snapTriggerManual', cls: 'bg-studio-elevated text-studio-primary border-studio-border-strong/50' },
  auto_translate: { labelKey: 'snapTriggerTranslate', cls: 'bg-cyan-950/80 text-cyan-300 border-cyan-700/60' },
  auto_condense: { labelKey: 'snapTriggerCondense', cls: 'bg-indigo-950/80 text-indigo-300 border-indigo-700/60' },
  auto_review: { labelKey: 'snapTriggerReview', cls: 'bg-violet-950/80 text-violet-300 border-violet-700/60' },
  auto_qa_fix: { labelKey: 'snapTriggerQaFix', cls: 'bg-amber-950/80 text-amber-300 border-amber-700/60' },
  auto_glossary: { labelKey: 'snapTriggerGlossary', cls: 'bg-emerald-950/80 text-emerald-300 border-emerald-700/60' },
};

function formatSnapshotTime(unixSec: number, locale: string): string {
  try {
    return new Date(unixSec * 1000).toLocaleString(locale === 'ar' ? 'ar-SA' : 'en-US', {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
  } catch {
    return '';
  }
}

export const SnapshotDiffModal: React.FC<Props> = ({ isOpen, onClose }) => {
  const { locale, dir, t } = useI18nStore();
  const currentProject = useProjectStore((s) => s.currentProject);
  const cues = useProjectStore((s) => s.cues);
  const setCues = useProjectStore((s) => s.setCues);
  const addToast = useToastStore((s) => s.addToast);
  const listReqRef = useRef(0);

  const [snapshots, setSnapshots] = useState<ProjectSnapshotSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [activeSnapshot, setActiveSnapshot] = useState<ProjectSnapshot | null>(null);
  const [newLabel, setNewLabel] = useState('');
  const [changedOnly, setChangedOnly] = useState(true);
  const [visibleLimit, setVisibleLimit] = useState(150);

  const [loadingList, setLoadingList] = useState(false);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadList = async (keepSelection = true) => {
    if (!currentProject) return;
    const reqId = ++listReqRef.current;
    setLoadingList(true);
    setError(null);
    try {
      const res = await api.listSnapshots(currentProject.id);
      if (reqId !== listReqRef.current) return;
      const list = res.snapshots || [];
      setSnapshots(list);
      if (!keepSelection || !selectedId || !list.some((s) => s.id === selectedId)) {
        setSelectedId(list[0]?.id || null);
      }
    } catch (e: any) {
      if (reqId !== listReqRef.current) return;
      setError(e?.message || t('snapLoadFailed'));
    } finally {
      if (reqId === listReqRef.current) setLoadingList(false);
    }
  };

  useEffect(() => {
    if (!isOpen || !currentProject) return;
    setVisibleLimit(150);
    loadList(false);
    return () => {
      listReqRef.current += 1;
    };
  }, [isOpen, currentProject?.id]);

  useEffect(() => {
    if (!isOpen || !currentProject || !selectedId) {
      setActiveSnapshot(null);
      return;
    }
    let alive = true;
    setLoadingDetail(true);
    setError(null);
    api
      .getSnapshot(currentProject.id, selectedId)
      .then((snap) => {
        if (alive) {
          setActiveSnapshot(snap);
          setVisibleLimit(150);
        }
      })
      .catch((e: any) => {
        if (alive) setError(e?.message || t('snapDetailFailed'));
      })
      .finally(() => {
        if (alive) setLoadingDetail(false);
      });
    return () => {
      alive = false;
    };
  }, [isOpen, currentProject?.id, selectedId]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, onClose]);

  const diffRows = useMemo(() => {
    if (!activeSnapshot) return [];
    const curMap = new Map(cues.map((c) => [c.id, c]));
    return activeSnapshot.cues
      .map((entry) => {
        const cur = curMap.get(entry.cue_id);
        if (!cur) return null;
        const isChanged = (cur.translated_text || '') !== (entry.translated_text || '');
        const isLocked = cur.review_status === 'locked';
        return {
          cueId: entry.cue_id,
          sourceText: cur.text,
          snapshotText: entry.translated_text,
          currentText: cur.translated_text,
          isChanged,
          isLocked,
        };
      })
      .filter((r): r is NonNullable<typeof r> => Boolean(r));
  }, [activeSnapshot, cues]);

  const changedRows = useMemo(() => diffRows.filter((r) => r.isChanged), [diffRows]);
  const unlockedChangedCount = useMemo(
    () => changedRows.filter((r) => !r.isLocked).length,
    [changedRows]
  );
  const lockedChangedCount = changedRows.length - unlockedChangedCount;
  const displayedRows = changedOnly ? changedRows : diffRows;

  if (!isOpen) return null;

  const handleCreateManual = async () => {
    if (!currentProject) return;
    setBusyAction('create');
    setError(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      const label = newLabel.trim() || t('snapManualDefaultLabel', { time: new Date().toLocaleTimeString(locale === 'ar' ? 'ar-SA' : 'en-US', { hour: '2-digit', minute: '2-digit' }) });
      const res = await api.createSnapshot(currentProject.id, {
        label,
        trigger_type: 'manual',
      });
      setNewLabel('');
      await loadList(false);
      setSelectedId(res.snapshot.id);
      addToast('success', t('snapSavedToast'));
    } catch (e: any) {
      setError(e?.message || t('snapSaveFailed'));
    } finally {
      setBusyAction(null);
    }
  };

  const handleDelete = async (snapshotId: string) => {
    if (!currentProject) return;
    setBusyAction(`del:${snapshotId}`);
    try {
      await api.deleteSnapshot(currentProject.id, snapshotId);
      await loadList(true);
      addToast('info', t('snapDeletedToast'));
    } catch (e: any) {
      setError(e?.message || t('snapDeleteFailed'));
    } finally {
      setBusyAction(null);
    }
  };

  const handleRestore = async (cueIds?: number[]) => {
    if (!currentProject || !activeSnapshot) return;
    setBusyAction(cueIds ? `pick:${cueIds[0]}` : 'restore_all');
    setError(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      useHistoryStore.getState().pushState(cues);
      const res = await api.restoreSnapshot(currentProject.id, activeSnapshot.id, cueIds);
      setCues(res.cues, false);
      const parts = [t('snapRestoredCount', { count: res.restored_count })];
      if (res.skipped_locked_ids.length > 0) {
        parts.push(t('snapSkippedLockedCount', { count: res.skipped_locked_ids.length }));
      }
      addToast(res.restored_count > 0 ? 'success' : 'info', parts.join(' • '));
    } catch (e: any) {
      setError(e?.message || t('snapRestoreFailed'));
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-label={t('snapModalAria')}
        className="w-full max-w-5xl h-[82vh] bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl flex flex-col overflow-hidden text-xs text-studio-primary"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between px-4 py-3 border-b border-obsidian-border bg-obsidian-canvas">
          <div className="flex items-center gap-2 font-bold text-sm text-studio-primary">
            <History className="w-4 h-4 text-brand-primary" />
            <span>{t('snapModalTitle')}</span>
            <span className="text-[10px] font-mono text-studio-secondary ltr-isolated">
              ({snapshots.length}/10)
            </span>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t('snapCloseAria')}
            className="p-1.5 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {error && (
          <div className="mx-4 mt-2.5 p-2 rounded bg-rose-950/70 border border-rose-800/50 text-status-danger flex items-center justify-between text-[11px]">
            <span className="flex items-center gap-1.5">
              <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
              {error}
            </span>
            <button type="button" onClick={() => setError(null)} className="text-rose-300 hover:text-rose-100">
              ✕
            </button>
          </div>
        )}

        <div className="flex-1 flex overflow-hidden min-h-0">
          {/* Snapshots Sidebar */}
          <aside className="w-72 shrink-0 border-e border-obsidian-border flex flex-col bg-obsidian-canvas/60">
            <div className="p-3 border-b border-obsidian-border flex flex-col gap-2">
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  value={newLabel}
                  onChange={(e) => setNewLabel(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && handleCreateManual()}
                  placeholder={t('snapManualPlaceholder')}
                  className="flex-1 bg-obsidian-card border border-obsidian-border focus:border-brand-primary rounded px-2 py-1.5 text-[11px] outline-none"
                />
                <button
                  type="button"
                  disabled={!currentProject || busyAction === 'create'}
                  onClick={handleCreateManual}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold text-[11px] shrink-0"
                >
                  {busyAction === 'create' ? <Loader2 className="w-3 h-3 animate-spin" /> : <Plus className="w-3 h-3" />}
                  <span>{t('snapSaveBtn')}</span>
                </button>
              </div>
              <p className="text-[10px] text-studio-muted">
                {t('snapRetentionHint')}
              </p>
            </div>

            <div className="flex-1 overflow-y-auto p-2 flex flex-col gap-1.5">
              {loadingList ? (
                <div className="flex items-center justify-center py-8 text-studio-secondary gap-2">
                  <Loader2 className="w-4 h-4 animate-spin" />
                  <span>{t('snapLoading')}</span>
                </div>
              ) : snapshots.length === 0 ? (
                <div className="py-10 px-3 text-center text-studio-muted text-[11px]">
                  {t('snapEmpty')}
                </div>
              ) : (
                snapshots.map((snap) => {
                  const isActive = snap.id === selectedId;
                  const meta = TRIGGER_LABELS[snap.trigger_type] || TRIGGER_LABELS.manual;
                  return (
                    <div
                      key={snap.id}
                      onClick={() => setSelectedId(snap.id)}
                      className={`p-2.5 rounded-lg border cursor-pointer transition-colors flex flex-col gap-1 ${
                        isActive
                          ? 'bg-brand-primary/15 border-brand-primary/60'
                          : 'bg-obsidian-card border-obsidian-border hover:border-studio-border-strong'
                      }`}
                    >
                      <div className="flex items-start justify-between gap-2">
                        <span className="font-semibold text-studio-primary leading-snug line-clamp-2">
                          {snap.label}
                        </span>
                        <button
                          type="button"
                          disabled={busyAction === `del:${snap.id}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            handleDelete(snap.id);
                          }}
                          title={t('snapDeleteTitle')}
                          className="p-0.5 rounded text-studio-muted hover:text-rose-400 shrink-0"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                      <div className="flex items-center justify-between gap-1 text-[10px]">
                        <span className={`px-1.5 py-0.5 rounded border ${meta.cls}`}>{t(meta.labelKey)}</span>
                        <span className="text-studio-secondary">{formatSnapshotTime(snap.created_at, locale)}</span>
                      </div>
                      {snap.model_info && (
                        <span className="text-[10px] font-mono text-studio-muted truncate ltr-isolated">
                          {snap.model_info}
                        </span>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </aside>

          {/* Diff Pane */}
          <section className="flex-1 flex flex-col overflow-hidden min-w-0">
            <div className="px-4 py-2.5 border-b border-obsidian-border bg-obsidian-card flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-3">
                <label className="inline-flex items-center gap-1.5 cursor-pointer text-[11px] text-studio-secondary">
                  <input
                    type="checkbox"
                    checked={changedOnly}
                    onChange={(e) => setChangedOnly(e.target.checked)}
                    className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
                  />
                  <span>{t('snapChangedOnly')}</span>
                </label>
                {activeSnapshot && (
                  <span className="text-[11px] text-studio-secondary font-mono ltr-isolated">
                    {changedRows.length} / {diffRows.length}
                  </span>
                )}
                {lockedChangedCount > 0 && (
                  <span className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-indigo-950/70 text-indigo-300 border border-indigo-700/50">
                    <Lock className="w-2.5 h-2.5" />
                    <span>{t('snapLockedSkipCount', { count: lockedChangedCount })}</span>
                  </span>
                )}
              </div>

              <button
                type="button"
                disabled={!activeSnapshot || unlockedChangedCount === 0 || busyAction === 'restore_all'}
                onClick={() => handleRestore()}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-semibold text-[11px]"
              >
                {busyAction === 'restore_all' ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <RotateCcw className="w-3.5 h-3.5" />
                )}
                <span>{t('snapRestoreUnlocked', { count: unlockedChangedCount })}</span>
              </button>
            </div>

            <div className="flex-1 overflow-y-auto p-3 flex flex-col gap-2">
              {loadingDetail ? (
                <div className="flex items-center justify-center py-16 text-studio-secondary gap-2">
                  <Loader2 className="w-5 h-5 animate-spin" />
                  <span>{t('snapDiffing')}</span>
                </div>
              ) : !activeSnapshot ? (
                <div className="flex items-center justify-center py-16 text-studio-muted">
                  {t('snapSelectPrompt')}
                </div>
              ) : displayedRows.length === 0 ? (
                <div className="flex flex-col items-center justify-center py-16 text-emerald-400 gap-1.5">
                  <Check className="w-7 h-7" />
                  <span className="text-studio-primary font-medium">{t('snapNoDiff')}</span>
                </div>
              ) : (
                <>
                  {displayedRows.slice(0, visibleLimit).map((row) => (
                    <div
                      key={row.cueId}
                      className={`rounded-lg border p-2.5 flex flex-col gap-1.5 ${
                        row.isLocked
                          ? 'bg-indigo-950/20 border-indigo-800/50'
                          : row.isChanged
                          ? 'bg-obsidian-canvas border-amber-700/40'
                          : 'bg-obsidian-canvas/40 border-obsidian-border/60'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-2 min-w-0">
                          <span className="font-mono text-[10px] text-indigo-400 font-semibold shrink-0 ltr-isolated">
                            #{row.cueId}
                          </span>
                          <span className="text-[11px] text-studio-secondary truncate ltr-isolated">
                            {row.sourceText}
                          </span>
                        </div>
                        {row.isLocked ? (
                          <span className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-indigo-950/80 text-indigo-300 border border-indigo-700/50 shrink-0">
                            <Lock className="w-2.5 h-2.5" /> {t('snapLockedBadge')}
                          </span>
                        ) : row.isChanged ? (
                          <button
                            type="button"
                            disabled={busyAction === `pick:${row.cueId}`}
                            onClick={() => handleRestore([row.cueId])}
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-brand-primary/20 hover:bg-brand-primary/35 border border-brand-primary/50 text-brand-primary font-semibold text-[10px] shrink-0"
                          >
                            <Check className="w-3 h-3" />
                            <span>{t('snapApplyThis')}</span>
                          </button>
                        ) : null}
                      </div>

                      <div className="grid grid-cols-1 md:grid-cols-2 gap-2 text-[12px]">
                        <div className="p-2 rounded bg-emerald-950/25 border border-emerald-800/40">
                          <div className="text-[9px] text-emerald-400 mb-0.5">{t('snapInSnapshot')}</div>
                          <div className="leading-relaxed text-status-success whitespace-pre-wrap">
                            {row.snapshotText || <span className="text-studio-muted italic">{t('snapEmptyVal')}</span>}
                          </div>
                        </div>
                        <div className="p-2 rounded bg-obsidian-card border border-obsidian-border">
                          <div className="text-[9px] text-studio-secondary mb-0.5">{t('snapCurrent')}</div>
                          <div className="leading-relaxed text-studio-primary whitespace-pre-wrap">
                            {row.currentText || <span className="text-studio-muted italic">{t('snapEmptyVal')}</span>}
                          </div>
                        </div>
                      </div>
                    </div>
                  ))}
                  {displayedRows.length > visibleLimit && (
                    <button
                      type="button"
                      onClick={() => setVisibleLimit((v) => v + 150)}
                      className="py-2 rounded bg-obsidian-hover border border-obsidian-border text-accent-indigo hover:text-studio-primary text-[11px]"
                    >
                      {t('snapShowMore', { count: displayedRows.length - visibleLimit })}
                    </button>
                  )}
                </>
              )}
            </div>
          </section>
        </div>
      </div>
    </div>
  );
};
