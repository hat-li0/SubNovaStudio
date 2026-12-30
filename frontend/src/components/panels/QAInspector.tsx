import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useHistoryStore } from '../../store/historyStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useToastStore } from '../../store/toastStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { api, CueAlternative } from '../../services/api';
import { getArabicFontCssFamily } from '../../core/arabicFonts';
import {
  getLanguageDirection,
  isArabicLanguage,
  isAutoLanguage,
  isRtlLanguage,
} from '../../core/languages';
import { QcAutoFixSummary, QcIssue, QcIssueCategory } from '../../core/types';
import { ShieldCheck, AlertCircle, AlertTriangle, CheckCircle, Wand2, RefreshCw, BookCheck, Sparkles, Lock, CornerDownRight, Keyboard, Check, Edit3, RotateCcw, ChevronLeft, ChevronRight, Loader2 } from 'lucide-react';

export const QAInspector: React.FC = () => {
  const currentProject = useProjectStore((s) => s.currentProject);
  const detectedSourceLang = useProjectStore((s) => s.detectedSourceLang);
  const cues = useProjectStore((s) => s.cues);
  const qaWarnings = useProjectStore((s) => s.qaWarnings);
  const activeJobStatus = useProjectStore((s) => s.activeJob?.status);
  const setQAWarnings = useProjectStore((s) => s.setQAWarnings);
  const setCues = useProjectStore((s) => s.setCues);
  const setActiveCueId = useProjectStore((s) => s.setActiveCueId);
  const seekTo = usePlayerStore((s) => s.seekTo);
  const arabicFont = usePlayerStore((s) => s.arabicFont);
  const config = useSettingsStore((s) => s.config);
  const t = useI18nStore((s) => s.t);

  const rawSourceLang = currentProject?.source_lang || config.source_lang || 'English';
  const effectiveSourceLang =
    isAutoLanguage(rawSourceLang) && detectedSourceLang ? detectedSourceLang : rawSourceLang;
  const sourceLang = isAutoLanguage(effectiveSourceLang) ? 'English' : effectiveSourceLang;
  const targetLang = currentProject?.target_lang || config.target_lang || 'Arabic';
  const sourceDir = getLanguageDirection(sourceLang);
  const targetDir = getLanguageDirection(targetLang);
  const sourceUsesArabicFont = isArabicLanguage(sourceLang) || isRtlLanguage(sourceLang);
  const targetUsesArabicFont = isArabicLanguage(targetLang) || isRtlLanguage(targetLang);
  const [isFixing, setIsFixing] = useState(false);
  const [isNormalizing, setIsNormalizing] = useState(false);
  const [isCondensing, setIsCondensing] = useState(false);
  const [condensingCueId, setCondensingCueId] = useState<number | null>(null);
  const [isLinting, setIsLinting] = useState(false);
  const [severityFilter, setSeverityFilter] = useState<'all' | 'error' | 'warning' | 'info'>('all');
  const [categoryFilter, setCategoryFilter] = useState<'all' | QcIssueCategory>('all');
  const [qcIssues, setQcIssues] = useState<QcIssue[]>([]);
  const [checkDiacritics, setCheckDiacritics] = useState(false);
  const [lastFixSummary, setLastFixSummary] = useState<QcAutoFixSummary | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [visibleLimit, setVisibleLimit] = useState(120);

  // Keyboard-First QA Review Mode state
  const [isReviewMode, setIsReviewMode] = useState(false);
  const [reviewIndex, setReviewIndex] = useState(0);
  const [isEditingInline, setIsEditingInline] = useState(false);
  const [inlineDraft, setInlineDraft] = useState('');
  const [reviewAlts, setReviewAlts] = useState<CueAlternative[]>([]);
  const [isLoadingAlts, setIsLoadingAlts] = useState(false);
  const [altsError, setAltsError] = useState<string | null>(null);
  const inlineEditorRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    setVisibleLimit(120);
  }, [qaWarnings]);

  const runLint = async (showTask = false, diacriticsOverride?: boolean) => {
    if (!currentProject) return;
    const useDiacritics = diacriticsOverride !== undefined ? diacriticsOverride : checkDiacritics;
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
        api.scanProjectQc(currentProject.id, { checkDiacritics: useDiacritics }).catch(() => null),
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
      setErrorMessage(t('qaLintFailedMsg', { error: e.message }));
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
      setErrorMessage(t('qaAutoFixFailedMsg', { error: e.message }));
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
      const normalizedQc = qcIssues.map((i) => ({
        cue_id: i.cue_id,
        severity: i.severity,
        category:
          i.code === 'gender_mismatch' || i.category === 'gender_mismatch'
            ? ('gender_mismatch' as QcIssueCategory)
            : i.category,
        code: i.code,
        message: i.message,
        auto_fixable: i.auto_fixable,
      }));
      const seenGenderCueIds = new Set(
        normalizedQc.filter((x) => x.category === 'gender_mismatch').map((x) => x.cue_id)
      );
      for (const w of qaWarnings) {
        if (w.type === 'gender_mismatch' && !seenGenderCueIds.has(w.cue_id)) {
          seenGenderCueIds.add(w.cue_id);
          normalizedQc.push({
            cue_id: w.cue_id,
            severity: w.severity,
            category: 'gender_mismatch',
            code: w.type,
            message: w.message,
            auto_fixable: w.auto_fixable,
          });
        }
      }
      return normalizedQc;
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
                    : w.type === 'gender_mismatch'
                      ? 'gender_mismatch'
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
    { key: 'gender_mismatch', label: t('qcCatGenderMismatch') },
    { key: 'cps', label: t('qcCatCps') },
    { key: 'cpl', label: t('qcCatCpl') },
    { key: 'timing_overlap', label: t('qcCatTimingOverlap') },
    { key: 'negative_duration', label: t('qcCatNegativeDuration') },
    { key: 'ass_tag', label: t('qcCatAssTag') },
    { key: 'arabic_rtl_bidi', label: t('qcCatArabicRtlBidi') },
    { key: 'arabic_diacritics', label: t('qaCategoryDiacritics') },
    { key: 'line_balance', label: t('qcCatLineBalance') },
    { key: 'glossary', label: t('qcCatGlossary') },
  ];

  // Clamp reviewIndex when filteredWarnings changes
  useEffect(() => {
    if (filteredWarnings.length === 0) {
      setReviewIndex(0);
    } else if (reviewIndex >= filteredWarnings.length) {
      setReviewIndex(filteredWarnings.length - 1);
    }
  }, [filteredWarnings.length, reviewIndex]);

  const activeReviewIssue = isReviewMode ? filteredWarnings[reviewIndex] ?? null : null;
  const activeReviewCue = activeReviewIssue ? cueById.get(activeReviewIssue.cue_id) ?? null : null;

  const startPreRollPlayback = useCallback((startMs: number) => {
    const preRollMs = Math.max(0, startMs - 500);
    const player = usePlayerStore.getState();
    player.seekTo(preRollMs);
    player.setIsPlaying(true);
  }, []);

  // Auto-Pre-roll Loop on active review cue change & imperative playerStore subscription
  useEffect(() => {
    if (!isReviewMode || !activeReviewCue) return;
    setActiveCueId(activeReviewCue.id);
    setIsEditingInline(false);
    setInlineDraft(activeReviewCue.translated_text);
    setReviewAlts([]);
    setAltsError(null);
    startPreRollPlayback(activeReviewCue.start_ms);

    const cueStart = activeReviewCue.start_ms;
    const cueEnd = activeReviewCue.end_ms;
    const unsub = usePlayerStore.subscribe((state) => {
      if (state.isPlaying && state.currentTimeMs >= cueEnd + 300) {
        usePlayerStore.getState().seekTo(Math.max(0, cueStart - 500));
      }
    });
    return () => {
      unsub();
    };
  }, [isReviewMode, activeReviewCue?.id, activeReviewCue?.start_ms, activeReviewCue?.end_ms, setActiveCueId, startPreRollPlayback]);

  const goNextIssue = useCallback(() => {
    if (filteredWarnings.length <= 1) return;
    setReviewIndex((idx) => (idx + 1) % filteredWarnings.length);
  }, [filteredWarnings.length]);

  const goPrevIssue = useCallback(() => {
    if (filteredWarnings.length <= 1) return;
    setReviewIndex((idx) => (idx - 1 + filteredWarnings.length) % filteredWarnings.length);
  }, [filteredWarnings.length]);

  const handleAcceptCue = useCallback(
    (overrideText?: string) => {
      if (!activeReviewCue) return;
      const patch =
        overrideText !== undefined
          ? { translated_text: overrideText, review_status: 'reviewed' as const }
          : { review_status: 'reviewed' as const };
      useProjectStore.getState().updateCue(activeReviewCue.id, patch);
      setIsEditingInline(false);
      useToastStore.getState().addToast('success', t('qaReviewSavedToast'), { durationMs: 1800 });
      goNextIssue();
    },
    [activeReviewCue, goNextIssue, t]
  );

  const handleOpenInlineEdit = useCallback(() => {
    if (!activeReviewCue) return;
    setInlineDraft(activeReviewCue.translated_text);
    setIsEditingInline(true);
    requestAnimationFrame(() => {
      inlineEditorRef.current?.focus();
    });
  }, [activeReviewCue]);

  const handleLoadAlternatives = useCallback(async () => {
    if (!currentProject || !activeReviewCue || isLoadingAlts) return;
    setIsLoadingAlts(true);
    setAltsError(null);
    try {
      const aiConfig = useSettingsStore.getState().config;
      const res = await api.generateCueAlternatives(currentProject.id, activeReviewCue.id, aiConfig);
      if (res.locked) {
        setAltsError(t('altLockedHint'));
        setReviewAlts([]);
      } else {
        setReviewAlts(res.alternatives.slice(0, 3));
        if (res.alternatives.length === 0) {
          setAltsError(t('altEmpty'));
        }
      }
    } catch (e: any) {
      setAltsError(e?.message || t('altConnectError'));
    } finally {
      setIsLoadingAlts(false);
    }
  }, [currentProject, activeReviewCue, isLoadingAlts, t]);

  const handleApplyAlternative = useCallback(
    (translation: string) => {
      if (!activeReviewCue) return;
      useProjectStore.getState().updateCue(activeReviewCue.id, { translated_text: translation });
      setInlineDraft(translation);
      useToastStore.getState().addToast('success', t('gridAltApplied'), { durationMs: 1800 });
    },
    [activeReviewCue, t]
  );

  const handleReplayOrTogglePlay = useCallback(() => {
    if (!activeReviewCue) return;
    const player = usePlayerStore.getState();
    if (player.isPlaying) {
      player.setIsPlaying(false);
    } else {
      startPreRollPlayback(activeReviewCue.start_ms);
    }
  }, [activeReviewCue, startPreRollPlayback]);

  // Global keyboard handler while Review Mode is active
  useEffect(() => {
    if (!isReviewMode) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tagName = target?.tagName?.toLowerCase();
      const isInputFocused =
        tagName === 'input' ||
        tagName === 'textarea' ||
        tagName === 'select' ||
        Boolean(target?.isContentEditable);

      if (isInputFocused) {
        if (e.key === 'Escape') {
          e.preventDefault();
          target?.blur();
          setIsEditingInline(false);
        } else if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && isEditingInline) {
          e.preventDefault();
          target?.blur();
          handleAcceptCue(inlineDraft);
        }
        return;
      }

      if (e.ctrlKey || e.metaKey || e.altKey) return;

      const key = e.key.toLowerCase();
      if (e.key === 'Enter' || key === 'a') {
        e.preventDefault();
        handleAcceptCue();
      } else if (key === 'e') {
        e.preventDefault();
        handleOpenInlineEdit();
      } else if (key === 'r') {
        e.preventDefault();
        handleLoadAlternatives();
      } else if (key === 'n' || key === 'j') {
        e.preventDefault();
        goNextIssue();
      } else if (key === 'p' || key === 'k') {
        e.preventDefault();
        goPrevIssue();
      } else if (e.key === ' ') {
        e.preventDefault();
        handleReplayOrTogglePlay();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        if (isEditingInline) {
          setIsEditingInline(false);
        } else {
          setIsReviewMode(false);
        }
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    isReviewMode,
    isEditingInline,
    inlineDraft,
    handleAcceptCue,
    handleOpenInlineEdit,
    handleLoadAlternatives,
    goNextIssue,
    goPrevIssue,
    handleReplayOrTogglePlay,
  ]);

  return (
    <div className="flex flex-col h-full bg-obsidian-card p-4 text-xs text-studio-secondary gap-3.5 overflow-y-auto select-none">
      {/* Header */}
      <div className="flex items-center justify-between border-b border-obsidian-border pb-2 gap-2">
        <div className="flex items-center gap-1.5 font-semibold text-studio-primary min-w-0">
          <ShieldCheck className="w-4 h-4 text-indigo-400 shrink-0" />
          <span className="truncate">{t('qaPanelHeader')}</span>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => {
              const next = !isReviewMode;
              setIsReviewMode(next);
              if (next) setReviewIndex(0);
            }}
            disabled={!isReviewMode && filteredWarnings.length === 0}
            className={`inline-flex items-center gap-1 px-2 py-1 rounded text-[10px] font-semibold border transition-colors disabled:opacity-40 ${
              isReviewMode
                ? 'bg-amber-600/25 border-amber-500/60 text-status-warning hover:bg-amber-600/35'
                : 'bg-obsidian-hover border-obsidian-border text-studio-secondary hover:text-studio-primary hover:border-indigo-500/50'
            }`}
          >
            <Keyboard className="w-3 h-3" />
            <span>{isReviewMode ? t('qaReviewModeExit') : t('qaReviewModeBtn')}</span>
          </button>
          <button
            onClick={() => runLint(true)}
            disabled={isLinting}
            className="text-studio-secondary hover:text-studio-primary p-1 rounded hover:bg-obsidian-hover transition-colors"
            title={t('qaRescanTitle')}
          >
            <RefreshCw className={`w-3.5 h-3.5 ${isLinting ? 'animate-spin' : ''}`} />
          </button>
        </div>
      </div>

      {/* Disambiguation Diacritics Opt-In Toggle */}
      <label className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-md bg-obsidian-canvas border border-obsidian-border cursor-pointer hover:border-studio-border transition-colors">
        <span className="text-[11px] text-studio-secondary font-medium">{t('qaDiacriticsToggle')}</span>
        <input
          type="checkbox"
          checked={checkDiacritics}
          onChange={(e) => {
            const next = e.target.checked;
            setCheckDiacritics(next);
            runLint(false, next);
          }}
          className="accent-indigo-500 w-3.5 h-3.5 cursor-pointer"
        />
      </label>

      {/* Keyboard-First QA Review Mode Stage */}
      {isReviewMode && (
        <div className="p-3 rounded-lg bg-obsidian-canvas border border-amber-500/40 flex flex-col gap-2.5">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 text-amber-300 font-semibold text-[11px]">
              <Keyboard className="w-3.5 h-3.5" />
              <span>{t('qaReviewPreRoll')}</span>
            </div>
            {filteredWarnings.length > 0 && (
              <span className="px-2 py-0.5 rounded bg-amber-950/70 border border-amber-700/50 text-status-warning text-[10px] font-mono tabular-nums">
                {reviewIndex + 1} / {filteredWarnings.length}
              </span>
            )}
          </div>

          {!activeReviewIssue || !activeReviewCue ? (
            <p className="text-[11px] text-studio-secondary text-center py-3">{t('qaReviewEmpty')}</p>
          ) : (
            <>
              <div className="flex items-center justify-between gap-2 text-[11px]">
                <span className="font-mono text-indigo-400 font-semibold">
                  {t('qaCueLabel', { id: activeReviewCue.id })}
                </span>
                <span className="text-[10px] text-amber-300 truncate">{activeReviewIssue.message}</span>
              </div>

              <div
                dir={sourceDir}
                style={sourceUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                className={`p-2 rounded bg-obsidian-card border border-obsidian-border text-[11px] text-studio-secondary text-start ${
                  sourceUsesArabicFont ? 'arabic-text' : sourceDir === 'ltr' ? 'font-sans ltr-isolated' : 'font-sans'
                }`}
              >
                {activeReviewCue.text}
              </div>

              {isEditingInline ? (
                <div className="flex flex-col gap-1.5">
                  <textarea
                    ref={inlineEditorRef}
                    value={inlineDraft}
                    onChange={(e) => setInlineDraft(e.target.value)}
                    rows={2}
                    dir={targetDir}
                    style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                    className={`w-full bg-obsidian-hover border border-indigo-500/60 rounded px-2.5 py-1.5 text-xs text-studio-primary outline-none resize-none text-start ${
                      targetUsesArabicFont ? 'font-arabic arabic-text' : 'font-sans'
                    }`}
                  />
                  <div className="flex items-center justify-end gap-1.5">
                    <button
                      type="button"
                      onClick={() => setIsEditingInline(false)}
                      className="px-2 py-1 rounded bg-obsidian-hover border border-obsidian-border text-studio-secondary text-[10px]"
                    >
                      {t('confirmCancel')}
                    </button>
                    <button
                      type="button"
                      onClick={() => handleAcceptCue(inlineDraft)}
                      className="px-2.5 py-1 rounded bg-emerald-600 hover:bg-emerald-500 text-white font-semibold text-[10px] inline-flex items-center gap-1"
                    >
                      <Check className="w-3 h-3" />
                      <span>{t('qaReviewAccept')} (Ctrl+Enter)</span>
                    </button>
                  </div>
                </div>
              ) : (
                <div
                  dir={targetDir}
                  style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                  onDoubleClick={handleOpenInlineEdit}
                  className={`p-2 rounded bg-obsidian-hover/60 border border-obsidian-border text-xs text-studio-primary min-h-[2.25rem] text-start ${
                    targetUsesArabicFont ? 'font-arabic arabic-text' : 'font-sans'
                  }`}
                >
                  {activeReviewCue.translated_text || t('clickToTranslate')}
                </div>
              )}

              {/* AI Alternatives Pills */}
              {(isLoadingAlts || altsError || reviewAlts.length > 0) && (
                <div className="flex flex-col gap-1.5 pt-0.5">
                  {isLoadingAlts && (
                    <div className="flex items-center gap-1.5 text-[10px] text-cyan-300">
                      <Loader2 className="w-3 h-3 animate-spin" />
                      <span>{t('altGenerating')}</span>
                    </div>
                  )}
                  {altsError && <p className="text-[10px] text-rose-300">{altsError}</p>}
                  {reviewAlts.length > 0 && (
                    <div className="flex flex-col gap-1">
                      {reviewAlts.map((alt, idx) => (
                        <button
                          key={idx}
                          type="button"
                          onClick={() => handleApplyAlternative(alt.translation)}
                          className="text-start p-1.5 rounded bg-cyan-950/40 hover:bg-cyan-900/50 border border-cyan-700/40 text-[11px] text-studio-primary transition-colors flex items-start gap-2"
                        >
                          <span className="px-1.5 py-0.2 rounded bg-cyan-900/80 text-accent-primary font-mono text-[9px] shrink-0 mt-0.5">
                            {idx + 1}
                          </span>
                          <span
                            dir={targetDir}
                            style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                            className={`flex-1 text-start ${targetUsesArabicFont ? 'font-arabic arabic-text' : 'font-sans'}`}
                          >
                            {alt.translation}
                          </span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {/* Compact Action Controls */}
              <div className="flex items-center flex-wrap gap-1.5 pt-0.5">
                <button
                  type="button"
                  onClick={() => handleAcceptCue(isEditingInline ? inlineDraft : undefined)}
                  className="px-2 py-1 rounded bg-emerald-600 hover:bg-emerald-500 text-white font-semibold text-[10px] inline-flex items-center gap-1"
                >
                  <Check className="w-3 h-3" />
                  <span>{t('qaReviewAccept')}</span>
                </button>
                <button
                  type="button"
                  onClick={handleOpenInlineEdit}
                  className="px-2 py-1 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary text-[10px] inline-flex items-center gap-1"
                >
                  <Edit3 className="w-3 h-3" />
                  <span>{t('qaReviewEdit')}</span>
                </button>
                <button
                  type="button"
                  disabled={isLoadingAlts}
                  onClick={handleLoadAlternatives}
                  className="px-2 py-1 rounded bg-cyan-950/70 hover:bg-cyan-900/70 border border-cyan-700/50 text-accent-primary text-[10px] inline-flex items-center gap-1 disabled:opacity-50"
                >
                  <Sparkles className="w-3 h-3" />
                  <span>{t('qaReviewAlternatives')}</span>
                </button>
                <button
                  type="button"
                  onClick={handleReplayOrTogglePlay}
                  className="px-2 py-1 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary text-[10px] inline-flex items-center gap-1"
                >
                  <RotateCcw className="w-3 h-3" />
                  <span>{t('qaReviewReplay')}</span>
                </button>
                <div className="flex items-center gap-1 ms-auto">
                  <button
                    type="button"
                    onClick={goPrevIssue}
                    title={t('qaReviewPrev')}
                    className="p-1 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-secondary"
                  >
                    <ChevronRight className="w-3.5 h-3.5 rtl:rotate-0 ltr:rotate-180" />
                  </button>
                  <button
                    type="button"
                    onClick={goNextIssue}
                    title={t('qaReviewNext')}
                    className="p-1 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-secondary"
                  >
                    <ChevronLeft className="w-3.5 h-3.5 rtl:rotate-0 ltr:rotate-180" />
                  </button>
                </div>
              </div>

              {/* Compact RTL-safe Hotkey Legend */}
              <div className="text-[10px] text-studio-secondary border-t border-obsidian-border pt-1.5 leading-relaxed">
                {t('qaReviewShortcuts')}
              </div>
            </>
          )}
        </div>
      )}

      {/* Summary Score Badges */}
      {errorMessage && (
        <div className="p-2.5 rounded bg-rose-950/70 border border-rose-800/50 text-rose-300 text-[11px] flex items-center justify-between">
          <span>{errorMessage}</span>
          <button onClick={() => setErrorMessage(null)} className="text-rose-400 hover:text-rose-100">✕</button>
        </div>
      )}
      <div className="grid grid-cols-3 gap-2">
        <div className="bg-obsidian-canvas p-2.5 rounded-md border border-obsidian-border flex flex-col items-center">
          <span className="text-[10px] text-studio-secondary">{t('qaStatErrors')}</span>
          <span className={`text-base font-mono font-bold ${errorCount > 0 ? 'text-rose-400' : 'text-studio-muted'}`}>
            {errorCount}
          </span>
        </div>
        <div className="bg-obsidian-canvas p-2.5 rounded-md border border-obsidian-border flex flex-col items-center">
          <span className="text-[10px] text-studio-secondary">{t('qaStatWarnings')}</span>
          <span className={`text-base font-mono font-bold ${warningCount > 0 ? 'text-amber-400' : 'text-studio-muted'}`}>
            {warningCount}
          </span>
        </div>
        <div className="bg-obsidian-canvas p-2.5 rounded-md border border-obsidian-border flex flex-col items-center">
          <span className="text-[10px] text-studio-secondary">{t('qaStatClean')}</span>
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
                className="text-emerald-400 hover:text-emerald-100"
              >
                ✕
              </button>
            </div>
            <div className="flex flex-wrap gap-1.5 text-[10px] text-studio-secondary tabular-nums">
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
              <span className="px-1.5 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border text-studio-secondary">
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
                ? 'bg-indigo-600/25 border-indigo-500 text-accent-indigo font-semibold'
                : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:text-studio-primary'
            }`}
          >
            {t('qcCatAll')} ({activeList.length})
          </button>
          {categoryBadges.map(({ key, label }) => {
            const count = categoryCounts[key] || 0;
            if (count === 0 && key !== 'gender_mismatch') return null;
            return (
              <button
                key={key}
                type="button"
                onClick={() => setCategoryFilter(categoryFilter === key ? 'all' : key)}
                className={`px-2 py-0.5 rounded text-[10px] border transition-colors tabular-nums ${
                  categoryFilter === key
                    ? 'bg-indigo-600/25 border-indigo-500 text-accent-indigo font-semibold'
                    : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:text-studio-primary'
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
                  : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary'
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
            <p className="font-medium text-studio-primary">{t('qaNoViolationsView')}</p>
            <p className="text-[11px] text-studio-muted">{t('qaAllAlignedDesc')}</p>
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
                <div className="flex-1 flex flex-col gap-1 min-w-0">
                  <div className="flex items-center justify-between gap-1.5 flex-wrap">
                    <div className="flex items-center gap-1.5">
                      <span className="font-mono text-indigo-400 font-semibold">{t('qaCueLabel', { id: warning.cue_id })}</span>
                      {warning.category === 'gender_mismatch' && (
                        <span className="px-1.5 py-0.5 rounded-badge bg-status-warning/15 border border-status-warning/40 text-status-warning text-[10px] font-semibold">
                          {t('qcCatGenderMismatch')}
                        </span>
                      )}
                    </div>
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
                            className="inline-flex items-center gap-1 text-[9px] px-1.5 py-0.5 rounded bg-cyan-950/80 hover:bg-cyan-900 text-accent-primary border border-cyan-700/60 disabled:opacity-50 transition-colors"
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
                  <p className="text-[11px] text-studio-secondary leading-normal">{warning.message}</p>
                  {(() => {
                    const targetCue = cueById.get(warning.cue_id);
                    const previewText = targetCue?.translated_text?.trim();
                    if (!previewText) return null;
                    return (
                      <div
                        dir={targetDir}
                        style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                        className={`text-[11px] text-studio-primary/90 truncate px-2 py-1 rounded bg-obsidian-hover/60 border border-obsidian-border/60 text-start ${
                          targetUsesArabicFont ? 'arabic-text' : 'font-sans'
                        }`}
                      >
                        {previewText}
                      </div>
                    );
                  })()}
                </div>
              </div>
            ))}
            {filteredWarnings.length > visibleLimit && (
              <button
                type="button"
                onClick={() => setVisibleLimit((v) => v + 120)}
                className="py-2 rounded bg-obsidian-hover border border-obsidian-border text-accent-indigo hover:text-studio-primary text-[11px] font-medium transition-colors"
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
