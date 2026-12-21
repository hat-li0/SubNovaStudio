import React, { useEffect, useMemo, useState } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useHistoryStore } from '../../store/historyStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useToastStore } from '../../store/toastStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { QcAutoFixSummary, QcIssue, QcIssueCategory } from '../../core/types';
import { ShieldCheck, AlertCircle, AlertTriangle, CheckCircle, Wand2, RefreshCw, BookCheck, Sparkles, Lock, CornerDownRight } from 'lucide-react';

export const QAInspector: React.FC = () => {
  const currentProject = useProjectStore((s) => s.currentProject);
  const cues = useProjectStore((s) => s.cues);
  const qaWarnings = useProjectStore((s) => s.qaWarnings);
  const activeJobStatus = useProjectStore((s) => s.activeJob?.status);
  const setQAWarnings = useProjectStore((s) => s.setQAWarnings);
  const setCues = useProjectStore((s) => s.setCues);
  const setActiveCueId = useProjectStore((s) => s.setActiveCueId);
  const seekTo = usePlayerStore((s) => s.seekTo);
  const t = useI18nStore((s) => s.t);
  const [isFixing, setIsFixing] = useState(false);
  const [isNormalizing, setIsNormalizing] = useState(false);
  const [isCondensing, setIsCondensing] = useState(false);
  const [condensingCueId, setCondensingCueId] = useState<number | null>(null);
  const [isLinting, setIsLinting] = useState(false);
  const [severityFilter, setSeverityFilter] = useState<'all' | 'error' | 'warning' | 'info'>('all');
  const [categoryFilter, setCategoryFilter] = useState<'all' | QcIssueCategory>('all');
  const [qcIssues, setQcIssues] = useState<QcIssue[]>([]);
  const [lastFixSummary, setLastFixSummary] = useState<QcAutoFixSummary | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [visibleLimit, setVisibleLimit] = useState(120);

  useEffect(() => {
    setVisibleLimit(120);
  }, [qaWarnings]);

  const runLint = async (showTask = false) => {
    if (!currentProject) return;
    setIsLinting(true);
    setErrorMessage(null);
    const taskId = showTask ? createTaskId('qa') : null;
    if (taskId) {
      useTaskStore.getState().startTask({
        id: taskId,
        kind: 'qa_lint',
        title: t('qaCheckingTitle'),
        stage: t('qaCheckingStage'),
        percent: null,
        mode: 'background',
        cancellable: false,
      });
    }
    try {
      await useProjectStore.getState().flushPendingSave();
      const [res, qcRes] = await Promise.all([
        api.lintProject(currentProject.id),
        api.scanProjectQc(currentProject.id).catch(() => null),
      ]);
      setQAWarnings(res.warnings);
      if (qcRes) {
        setQcIssues(qcRes.issues);
      }
      if (taskId) {
        useTaskStore.getState().completeTask(taskId, t('qaCheckDone', { count: qcRes ? qcRes.total_issues : res.warnings.length }), 1000);
      }
    } catch (e: any) {
      if (taskId) useTaskStore.getState().failTask(taskId, e.message);
      setErrorMessage(`Failed to lint project: ${e.message}`);
    } finally {
      setIsLinting(false);
    }
  };

  useEffect(() => {
    // Skip redundant server-side lint polling while a translation job is actively streaming batches
    if (!currentProject || cues.length === 0 || activeJobStatus === 'running') return;
    const timer = setTimeout(() => {
      runLint();
    }, 600);
    return () => clearTimeout(timer);
  }, [cues, currentProject?.id, activeJobStatus]);

  const handleAutoFix = async () => {
    if (!currentProject) return;
    setIsFixing(true);
    setErrorMessage(null);
    const taskId = createTaskId('qafix');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'qa_autofix',
      title: t('qaFixingTitle'),
      stage: t('qaFixingStage'),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      // Save current state to history for undo before applying auto-fix
      useHistoryStore.getState().pushState(cues);
      const fixRes = await api.autoFixProject(currentProject.id);
      // Grid updates arrive live via monotonic cue_delta WebSocket patches (no full-project reload).
      if (typeof fixRes.fixed_cues === 'number') {
        setLastFixSummary({
          project_id: fixRes.project_id || currentProject.id,
          scanned_cues: fixRes.scanned_cues ?? cues.length,
          fixed_cues: fixRes.fixed_cues,
          total_fixes: fixRes.total_fixes ?? fixRes.fixes_applied ?? 0,
          bidi_fixes: fixRes.bidi_fixes ?? 0,
          punctuation_fixes: fixRes.punctuation_fixes ?? 0,
          line_wrap_fixes: fixRes.line_wrap_fixes ?? 0,
          timing_fixes: fixRes.timing_fixes ?? 0,
          tag_repairs: fixRes.tag_repairs ?? 0,
          skipped_locked_cues: fixRes.skipped_locked_cues ?? 0,
          remaining_issues: fixRes.remaining_issues ?? 0,
        });
      }
      useTaskStore.getState().completeTask(taskId, t('qcSummaryFixed'), 800);
      runLint();
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e.message);
      setErrorMessage(`Auto-fix failed: ${e.message}`);
    } finally {
      setIsFixing(false);
    }
  };

  const handleNormalizeGlossary = async () => {
    if (!currentProject) return;
    setIsNormalizing(true);
    setErrorMessage(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      useHistoryStore.getState().pushState(cues);
      const res = await api.normalizeProjectGlossary(currentProject.id);
      setCues(res.cues);
      useToastStore.getState().addToast('success', t('qaNormalizedToast', { count: res.updated_cues }));
      runLint();
    } catch (e: any) {
      setErrorMessage(t('qaNormalizeFailed', { error: e.message }));
    } finally {
      setIsNormalizing(false);
    }
  };

  const cueById = useMemo(() => new Map(cues.map((c) => [c.id, c])), [cues]);

  const handleJumpToCue = (cueId: number) => {
    const target = cueById.get(cueId);
    if (target) {
      setActiveCueId(cueId);
      seekTo(target.start_ms);
    }
  };
  const isCondensableWarning = (type: string) => type === 'cps_too_high' || type === 'line_too_long';
  const highCpsCueIds = Array.from(
    new Set(
      qaWarnings
        .filter((w) => isCondensableWarning(w.type))
        .map((w) => w.cue_id)
        .filter((id) => {
          const cue = cueById.get(id);
          return Boolean(cue && cue.review_status !== 'locked' && cue.translated_text.trim());
        })
    )
  );

  const handleCondenseCues = async (rawCueIds: number[], singleCueId?: number) => {
    if (!currentProject) return;
    const unlockedIds = Array.from(new Set(rawCueIds)).filter((id) => {
      const cue = cueById.get(id);
      return Boolean(cue && cue.review_status !== 'locked' && cue.translated_text.trim());
    });
    if (unlockedIds.length === 0) {
      useToastStore.getState().addToast('info', t('qaAllLockedOrEmpty'));
      return;
    }

    if (singleCueId !== undefined) {
      setCondensingCueId(singleCueId);
    } else {
      setIsCondensing(true);
    }
    setErrorMessage(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      useHistoryStore.getState().pushState(cues);
      const aiConfig = useSettingsStore.getState().config;
      const res = await api.condenseProjectCues(currentProject.id, {
        cue_ids: unlockedIds,
        config: aiConfig,
      });
      setCues(res.cues, false);
      const notes: string[] = [t('qaCondensedCount', { count: res.updated_cues })];
      if (res.skipped_locked_ids.length > 0) {
        notes.push(t('qaSkippedLockedCount', { count: res.skipped_locked_ids.length }));
      }
      if (res.failed_ids.length > 0) {
        notes.push(t('qaFailedCount', { count: res.failed_ids.length }));
      }
      useToastStore
        .getState()
        .addToast(res.updated_cues > 0 ? 'success' : 'info', notes.join(' • '));
      runLint();
    } catch (e: any) {
      setErrorMessage(t('qaCondenseFailed', { error: e.message }));
    } finally {
      setCondensingCueId(null);
      setIsCondensing(false);
    }
  };

  const activeList: Array<{
    cue_id: number;
    severity: 'error' | 'warning' | 'info';
    category: QcIssueCategory;
    code: string;
    message: string;
    auto_fixable: boolean;
  }> = useMemo(() => {
    if (qcIssues.length > 0) {
      return qcIssues.map((i) => ({
        cue_id: i.cue_id,
        severity: i.severity,
        category: i.category,
        code: i.code,
        message: i.message,
        auto_fixable: i.auto_fixable,
      }));
    }
    return qaWarnings.map((w) => ({
      cue_id: w.cue_id,
      severity: w.severity,
      category:
        w.type === 'cps_too_high'
          ? 'cps'
          : w.type === 'line_too_long'
            ? 'cpl'
            : w.type === 'overlap'
              ? 'timing_overlap'
              : w.type === 'invalid_timing'
                ? 'negative_duration'
                : w.type === 'broken_tag'
                  ? 'ass_tag'
                  : w.type === 'glossary_mismatch' || w.type === 'forbidden_term'
                    ? 'glossary'
                    : 'other',
      code: w.type,
      message: w.message,
      auto_fixable: w.auto_fixable,
    }));
  }, [qcIssues, qaWarnings]);

  const categoryCounts = useMemo(() => {
    const counts: Partial<Record<QcIssueCategory, number>> = {};
    for (const item of activeList) {
      counts[item.category] = (counts[item.category] || 0) + 1;
    }
    return counts;
  }, [activeList]);

  const errorCount = activeList.filter((w) => w.severity === 'error').length;
  const warningCount = activeList.filter((w) => w.severity === 'warning').length;
  const filteredWarnings = activeList.filter(
    (w) =>
      (severityFilter === 'all' || w.severity === severityFilter) &&
      (categoryFilter === 'all' || w.category === categoryFilter)
  );

  const categoryBadges: Array<{ key: QcIssueCategory; label: string }> = [
    { key: 'cps', label: t('qcCatCps') },
    { key: 'cpl', label: t('qcCatCpl') },
    { key: 'timing_overlap', label: t('qcCatTimingOverlap') },
    { key: 'negative_duration', label: t('qcCatNegativeDuration') },
    { key: 'ass_tag', label: t('qcCatAssTag') },
    { key: 'arabic_rtl_bidi', label: t('qcCatArabicRtlBidi') },
    { key: 'line_balance', label: t('qcCatLineBalance') },
    { key: 'glossary', label: t('qcCatGlossary') },
  ];

  return (
    <div className="flex flex-col h-full bg-obsidian-card p-4 text-xs text-slate-300 gap-3.5 overflow-y-auto select-none">
      {/* Header */}
      <div className="flex items-center justify-between border-b border-obsidian-border pb-2">
        <div className="flex items-center gap-1.5 font-semibold text-slate-200">
          <ShieldCheck className="w-4 h-4 text-indigo-400" />
          <span>{t('qaPanelHeader')}</span>
        </div>
        <button
          onClick={() => runLint(true)}
          disabled={isLinting}
          className="text-slate-400 hover:text-slate-200 p-1 rounded hover:bg-obsidian-hover transition-colors"
          title={t('qaRescanTitle')}
        >
          <RefreshCw className={`w-3.5 h-3.5 ${isLinting ? 'animate-spin' : ''}`} />
        </button>
      </div>

      {/* Summary Score Badges */}
      {errorMessage && (
        <div className="p-2.5 rounded bg-rose-950/70 border border-rose-800/50 text-rose-300 text-[11px] flex items-center justify-between">
          <span>{errorMessage}</span>
          <button onClick={() => setErrorMessage(null)} className="text-rose-400 hover:text-white">✕</button>
        </div>
      )}
      <div className="grid grid-cols-3 gap-2">
        <div className="bg-obsidian-canvas p-2.5 rounded-md border border-obsidian-border flex flex-col items-center">
          <span className="text-[10px] text-slate-400">{t('qaStatErrors')}</span>
          <span className={`text-base font-mono font-bold ${errorCount > 0 ? 'text-rose-400' : 'text-slate-500'}`}>
            {errorCount}
          </span>
        </div>
        <div className="bg-obsidian-canvas p-2.5 rounded-md border border-obsidian-border flex flex-col items-center">
          <span className="text-[10px] text-slate-400">{t('qaStatWarnings')}</span>
          <span className={`text-base font-mono font-bold ${warningCount > 0 ? 'text-amber-400' : 'text-slate-500'}`}>
            {warningCount}
          </span>
        </div>
        <div className="bg-obsidian-canvas p-2.5 rounded-md border border-obsidian-border flex flex-col items-center">
          <span className="text-[10px] text-slate-400">{t('qaStatClean')}</span>
          <span className="text-base font-mono font-bold text-emerald-400">
            {Math.max(0, cues.length - new Set(qaWarnings.map((w) => w.cue_id)).size)}
          </span>
        </div>
      </div>

      {/* One-Click Auto Fix & Normalize Glossary Buttons */}
      <div className="flex flex-col gap-2">
        <button
          onClick={handleAutoFix}
          disabled={isFixing || activeList.length === 0}
          className="w-full py-2 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-semibold flex items-center justify-center gap-2 shadow-lg shadow-indigo-500/20 transition-all text-xs"
        >
          <Wand2 className="w-4 h-4" />
          <span>{isFixing ? t('inProgress') : t('qcAutoFixSafe')}</span>
        </button>

        {lastFixSummary && (
          <div className="p-2.5 rounded-md bg-emerald-950/40 border border-emerald-700/40 text-[11px] space-y-1.5">
            <div className="flex items-center justify-between text-emerald-300 font-semibold">
              <span>
                {t('qcSummaryFixed')}: {lastFixSummary.fixed_cues} ({lastFixSummary.total_fixes})
              </span>
              <button
                type="button"
                onClick={() => setLastFixSummary(null)}
                className="text-emerald-400 hover:text-white"
              >
                ✕
              </button>
            </div>
            <div className="flex flex-wrap gap-1.5 text-[10px] text-slate-300 tabular-nums">
              {lastFixSummary.bidi_fixes > 0 && (
                <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border">
                  {t('qcSummaryBidi')}: {lastFixSummary.bidi_fixes}
                </span>
              )}
              {lastFixSummary.punctuation_fixes > 0 && (
                <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border">
                  {t('qcSummaryPunct')}: {lastFixSummary.punctuation_fixes}
                </span>
              )}
              {lastFixSummary.line_wrap_fixes > 0 && (
                <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border">
                  {t('qcSummaryWrap')}: {lastFixSummary.line_wrap_fixes}
                </span>
              )}
              {lastFixSummary.timing_fixes > 0 && (
                <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border">
                  {t('qcSummaryTiming')}: {lastFixSummary.timing_fixes}
                </span>
              )}
              {lastFixSummary.tag_repairs > 0 && (
                <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border">
                  {t('qcSummaryTags')}: {lastFixSummary.tag_repairs}
                </span>
              )}
              <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border text-amber-300">
                {t('qcSummarySkippedLocked')}: {lastFixSummary.skipped_locked_cues}
              </span>
              <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border text-slate-400">
                {t('qcSummaryRemaining')}: {lastFixSummary.remaining_issues}
              </span>
            </div>
          </div>
        )}
        <button
          type="button"
          onClick={handleNormalizeGlossary}
          disabled={isNormalizing || !currentProject || cues.length === 0}
          className="w-full py-2 rounded-md bg-emerald-700/80 hover:bg-emerald-600 disabled:opacity-40 text-white font-semibold flex items-center justify-center gap-2 transition-all text-xs"
        >
          <BookCheck className="w-4 h-4" />
          <span>{isNormalizing ? t('qaNormalizing') : t('qaNormalizeAllBtn')}</span>
        </button>
        <button
          type="button"
          onClick={() => handleCondenseCues(highCpsCueIds)}
          disabled={isCondensing || condensingCueId !== null || !currentProject || highCpsCueIds.length === 0}
          className="w-full py-2 rounded-md bg-cyan-700/80 hover:bg-cyan-600 disabled:opacity-40 text-white font-semibold flex items-center justify-center gap-2 transition-all text-xs"
        >
          <Sparkles className="w-4 h-4" />
          <span>
            {isCondensing
              ? t('qaCondensingAi')
              : t('qaCondenseFastCuesBtn', { count: highCpsCueIds.length })}
          </span>
        </button>
      </div>

      {/* Categorized Auto-QC Badges */}
      {activeList.length > 0 && (
        <div className="flex items-center gap-1.5 flex-wrap">
          <button
            type="button"
            onClick={() => setCategoryFilter('all')}
            className={`px-2 py-0.5 rounded text-[10px] border transition-colors tabular-nums ${
              categoryFilter === 'all'
                ? 'bg-indigo-600/25 border-indigo-500 text-indigo-200 font-semibold'
                : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:text-slate-200'
            }`}
          >
            {t('qcCatAll')} ({activeList.length})
          </button>
          {categoryBadges.map(({ key, label }) => {
            const count = categoryCounts[key] || 0;
            if (count === 0) return null;
            return (
              <button
                key={key}
                type="button"
                onClick={() => setCategoryFilter(categoryFilter === key ? 'all' : key)}
                className={`px-2 py-0.5 rounded text-[10px] border transition-colors tabular-nums ${
                  categoryFilter === key
                    ? 'bg-indigo-600/25 border-indigo-500 text-indigo-200 font-semibold'
                    : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:text-slate-200'
                }`}
              >
                {label} ({count})
              </button>
            );
          })}
        </div>
      )}

      {/* Severity Filter Pills */}
      {activeList.length > 0 && (
        <div className="flex items-center gap-1.5 flex-wrap">
          {([
            ['all', t('qaFilterAll')],
            ['error', t('qaFilterError')],
            ['warning', t('qaFilterWarning')],
            ['info', t('qaFilterInfo')],
          ] as const).map(([sev, lbl]) => (
            <button
              key={sev}
              type="button"
              onClick={() => setSeverityFilter(sev)}
              className={`px-2 py-0.5 rounded text-[10px] border transition-colors ${
                severityFilter === sev
                  ? 'bg-brand-primary/20 border-brand-primary text-brand-primary font-bold'
                  : 'bg-obsidian-canvas border-obsidian-border text-slate-400'
              }`}
            >
              {lbl}
            </button>
          ))}
        </div>
      )}

      {/* Warnings & Errors List */}
      <div className="flex-1 flex flex-col gap-1.5 overflow-y-auto">
        {filteredWarnings.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-10 text-emerald-400 gap-2">
            <CheckCircle className="w-8 h-8 stroke-1" />
            <p className="font-medium text-slate-200">{t('qaNoViolationsView')}</p>
            <p className="text-[11px] text-slate-500">{t('qaAllAlignedDesc')}</p>
          </div>
        ) : (
          <>
            {filteredWarnings.slice(0, visibleLimit).map((warning, idx) => (
              <div
                key={idx}
                onClick={() => handleJumpToCue(warning.cue_id)}
                className="flex items-start gap-2.5 p-2 rounded bg-obsidian-canvas border border-obsidian-border hover:border-indigo-500/50 cursor-pointer transition-colors"
              >
                {warning.severity === 'error' ? (
                  <AlertCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
                ) : (
                  <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                )}
                <div className="flex-1 flex flex-col gap-0.5">
                  <div className="flex items-center justify-between gap-1.5">
                    <span className="font-mono text-indigo-400 font-semibold">{t('qaCueLabel', { id: warning.cue_id })}</span>
                    <div className="flex items-center gap-1">
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          handleJumpToCue(warning.cue_id);
                        }}
                        className="inline-flex items-center gap-0.5 text-[9px] px-1.5 py-0.5 rounded bg-obsidian-elevated hover:bg-indigo-600/30 text-indigo-300 border border-obsidian-border transition-colors"
                        title={t('qcJumpToCue')}
                      >
                        <CornerDownRight className="w-2.5 h-2.5" />
                        <span>{t('qcJumpToCue')}</span>
                      </button>
                      {(warning.category === 'cps' || warning.category === 'cpl') && (() => {
                        const targetCue = cueById.get(warning.cue_id);
                        if (targetCue?.review_status === 'locked') {
                          return (
                            <span className="inline-flex items-center gap-0.5 text-[9px] px-1.5 py-0.5 rounded bg-indigo-950/80 text-indigo-300 border border-indigo-700/50">
                              <Lock className="w-2.5 h-2.5" /> {t('qaLockedBadge')}
                            </span>
                          );
                        }
                        const busy = isCondensing || condensingCueId === warning.cue_id;
                        return (
                          <button
                            type="button"
                            disabled={busy}
                            onClick={(e) => {
                              e.stopPropagation();
                              handleCondenseCues([warning.cue_id], warning.cue_id);
                            }}
                            className="inline-flex items-center gap-1 text-[9px] px-1.5 py-0.5 rounded bg-cyan-950/80 hover:bg-cyan-900 text-cyan-200 border border-cyan-700/60 disabled:opacity-50 transition-colors"
                          >
                            <Sparkles className="w-2.5 h-2.5" />
                            <span>{condensingCueId === warning.cue_id ? t('qaCondensingShort') : t('qaCondenseShort')}</span>
                          </button>
                        );
                      })()}
                      {warning.auto_fixable && (
                        <span className="text-[9px] px-1 rounded bg-indigo-950 text-indigo-300 border border-indigo-800/40">
                          {t('qaAutoFixable')}
                        </span>
                      )}
                    </div>
                  </div>
                  <p className="text-[11px] text-slate-300 leading-normal">{warning.message}</p>
                </div>
              </div>
            ))}
            {filteredWarnings.length > visibleLimit && (
              <button
                type="button"
                onClick={() => setVisibleLimit((v) => v + 120)}
                className="py-2 rounded bg-obsidian-hover border border-obsidian-border text-indigo-300 hover:text-white text-[11px] font-medium transition-colors"
              >
                {t('qaShowMore', { count: qaWarnings.length - visibleLimit })}
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
};
