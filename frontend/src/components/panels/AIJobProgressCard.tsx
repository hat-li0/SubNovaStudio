import React from 'react';
import { TranslationJob } from '../../core/types';
import { Play, Pause, XCircle, X, RotateCcw, Filter } from 'lucide-react';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  activeJob: TranslationJob;
  onPause: () => void;
  onResume: () => void;
  onCancel: () => void;
  onDismiss?: () => void;
  onRetryUntranslated?: () => void;
  onFilterUntranslated?: () => void;
}

export const AIJobProgressCard: React.FC<Props> = ({
  activeJob,
  onPause,
  onResume,
  onCancel,
  onDismiss,
  onRetryUntranslated,
  onFilterUntranslated,
}) => {
  const t = useI18nStore((s) => s.t);
  const toSafeCount = (v: unknown): number => {
    const n = Number(v);
    return Number.isFinite(n) && n > 0 ? Math.floor(n) : 0;
  };
  const totalCues = toSafeCount(activeJob.total_cues);
  const completedCount = toSafeCount(activeJob.completed_cues);
  const hasFiniteTranslated =
    activeJob.translated_cues !== undefined && Number.isFinite(Number(activeJob.translated_cues));
  const translatedCount = hasFiniteTranslated
    ? toSafeCount(activeJob.translated_cues)
    : completedCount;
  const skippedCount = toSafeCount(activeJob.skipped_cues);
  const rawUntranslated = toSafeCount(activeJob.untranslated_cues ?? activeJob.failed_cues);
  const untranslatedCount =
    activeJob.status === 'failed' && rawUntranslated === 0 && totalCues > translatedCount + skippedCount
      ? Math.max(0, totalCues - translatedCount - skippedCount)
      : rawUntranslated;
  const isTerminal =
    activeJob.status === 'completed' ||
    activeJob.status === 'failed' ||
    activeJob.status === 'cancelled';
  const displayedProgressCount =
    (activeJob.status === 'completed' && untranslatedCount > 0) ||
    (isTerminal && hasFiniteTranslated)
      ? translatedCount + skippedCount
      : Math.max(completedCount, translatedCount + skippedCount);
  const currentBatch = toSafeCount(activeJob.current_batch);
  const totalBatches = toSafeCount(activeJob.total_batches);
  const isPartialCompleted = activeJob.status === 'completed' && untranslatedCount > 0;

  const percent =
    totalCues > 0
      ? Math.min(100, Math.max(0, Math.round((displayedProgressCount / totalCues) * 100)))
      : 0;

  const isRunningOrPaused = activeJob.status === 'running' || activeJob.status === 'paused';

  const statusLabel = (() => {
    switch (activeJob.status) {
      case 'running':
        return t('jobStatusRunning');
      case 'paused':
        return t('jobStatusPaused');
      case 'completed':
        return isPartialCompleted ? t('jobStatusPartial') : t('jobStatusCompleted');
      case 'cancelled':
        return t('jobStatusCancelled');
      case 'failed':
        return t('jobStatusFailed');
      default:
        return t('jobStatusPending');
    }
  })();

  const progressBarClass = (() => {
    if (activeJob.status === 'failed') return 'bg-status-danger';
    if (activeJob.status === 'paused' || isPartialCompleted) return 'bg-status-warning';
    if (activeJob.status === 'completed') return 'bg-status-success';
    if (activeJob.status === 'running') return 'bg-accent-primary';
    return 'bg-studio-muted';
  })();

  return (
    <div className="bg-studio-canvas p-3 rounded-panel border border-studio-border flex flex-col gap-2">
      <div className="flex items-center justify-between text-xs gap-2">
        <span className="font-semibold text-studio-primary flex items-center gap-1">
          <span>{t('jobLabel')}</span>
          <span dir="ltr" className="ltr-isolated font-mono tabular-nums">#{activeJob.id}</span>
        </span>
        <span
          className={`px-2 py-0.5 rounded-badge text-[11px] font-medium border ${
            activeJob.status === 'running'
              ? 'bg-accent-soft border-accent-primary/35 text-accent-primary animate-pulse'
              : activeJob.status === 'paused'
              ? 'bg-status-warning/15 border-status-warning/35 text-status-warning'
              : isPartialCompleted
              ? 'bg-status-warning/15 border-status-warning/40 text-status-warning'
              : activeJob.status === 'completed'
              ? 'bg-status-success/15 border-status-success/35 text-status-success'
              : activeJob.status === 'failed'
              ? 'bg-status-danger/15 border-status-danger/35 text-status-danger'
              : 'bg-studio-elevated border-studio-border text-studio-secondary'
          }`}
        >
          {statusLabel}
        </span>
      </div>

      {/* Progress Bar */}
      <div className="w-full bg-studio-elevated rounded-full h-2 overflow-hidden">
        <div
          style={{ width: `${percent}%` }}
          className={`${progressBarClass} h-full transition-[width] duration-300 rounded-full`}
        />
      </div>

      <div className="flex items-center justify-between text-[11px] text-studio-secondary gap-2">
        <span className="flex items-center gap-1">
          <span dir="ltr" className="font-mono tabular-nums ltr-isolated text-studio-primary">
            {displayedProgressCount} / {totalCues}
          </span>
          <span>{t('jobCuesUnit')}</span>
          <span dir="ltr" className="font-mono tabular-nums ltr-isolated">({percent}%)</span>
        </span>
        <div className="flex items-center gap-2">
          <span className="flex items-center gap-1">
            <span>{t('jobBatchLabel')}</span>
            <span dir="ltr" className="font-mono tabular-nums ltr-isolated text-studio-primary">
              {currentBatch} / {totalBatches}
            </span>
          </span>
        </div>
      </div>

      {/* Honest 3-way Breakdown */}
      <div className="grid grid-cols-3 gap-1.5 text-center">
        <div className="px-1.5 py-1.5 rounded-control bg-status-success/10 border border-status-success/30 text-status-success">
          <div className="text-[11px] text-studio-secondary">{t('jobActuallyTranslated')}</div>
          <div dir="ltr" className="font-mono font-bold tabular-nums ltr-isolated text-xs">{translatedCount}</div>
        </div>
        <div className="px-1.5 py-1.5 rounded-control bg-studio-elevated border border-studio-border text-studio-primary">
          <div className="text-[11px] text-studio-secondary">{t('jobIntentionallySkipped')}</div>
          <div dir="ltr" className="font-mono font-bold tabular-nums ltr-isolated text-xs">{skippedCount}</div>
        </div>
        <div
          className={`px-1.5 py-1.5 rounded-control border ${
            untranslatedCount > 0
              ? 'bg-status-danger/15 border-status-danger/40 text-status-danger'
              : 'bg-studio-elevated border-studio-border text-studio-secondary'
          }`}
        >
          <div className="text-[11px] text-studio-secondary">{t('jobRemainingUntranslated')}</div>
          <div dir="ltr" className="font-mono font-bold tabular-nums ltr-isolated text-xs">{untranslatedCount}</div>
        </div>
      </div>

      {activeJob.error_message && (
        <div className="p-2 rounded-control bg-status-danger/15 border border-status-danger/40 text-status-danger text-[11px] leading-relaxed">
          {activeJob.error_message}
        </div>
      )}

      {!isRunningOrPaused && untranslatedCount > 0 && (onRetryUntranslated || onFilterUntranslated) && (
        <div className="flex items-center gap-1.5">
          {onRetryUntranslated && (
            <button
              type="button"
              onClick={onRetryUntranslated}
              className="flex-1 flex items-center justify-center gap-1.5 py-1.5 px-2.5 min-h-[44px] sm:min-h-0 rounded-control bg-status-warning/15 hover:bg-status-warning/25 text-status-warning border border-status-warning/40 text-xs font-semibold transition-colors"
            >
              <RotateCcw className="w-3.5 h-3.5 shrink-0" />
              <span>{t('jobRetryRemainingOnly')}</span>
            </button>
          )}
          {onFilterUntranslated && (
            <button
              type="button"
              onClick={onFilterUntranslated}
              title={t('jobShowUntranslatedTitle')}
              className="flex items-center justify-center gap-1.5 py-1.5 px-2.5 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover text-studio-primary border border-studio-border text-xs transition-colors"
            >
              <Filter className="w-3.5 h-3.5 text-status-warning shrink-0" />
              <span>{t('jobShowUntranslatedBtn')}</span>
            </button>
          )}
        </div>
      )}

      {/* Controls */}
      <div className="flex items-center gap-2 pt-1">
        {activeJob.status === 'running' ? (
          <button
            type="button"
            onClick={onPause}
            className="flex-1 flex items-center justify-center gap-1.5 py-1.5 min-h-[44px] sm:min-h-0 rounded-control bg-status-warning/15 hover:bg-status-warning/25 text-status-warning border border-status-warning/40 text-xs font-medium transition-colors"
          >
            <Pause className="w-3.5 h-3.5" />
            <span>{t('jobPause')}</span>
          </button>
        ) : activeJob.status === 'paused' ? (
          <button
            type="button"
            onClick={onResume}
            className="flex-1 flex items-center justify-center gap-1.5 py-1.5 min-h-[44px] sm:min-h-0 rounded-control bg-status-success/15 hover:bg-status-success/25 text-status-success border border-status-success/40 text-xs font-medium transition-colors"
          >
            <Play className="w-3.5 h-3.5" />
            <span>{t('jobResume')}</span>
          </button>
        ) : null}

        {isRunningOrPaused ? (
          <button
            type="button"
            onClick={onCancel}
            className="flex-1 flex items-center justify-center gap-1.5 py-1.5 min-h-[44px] sm:min-h-0 rounded-control bg-status-danger/15 hover:bg-status-danger/25 text-status-danger border border-status-danger/40 text-xs font-medium transition-colors"
          >
            <XCircle className="w-3.5 h-3.5" />
            <span>{t('jobCancel')}</span>
          </button>
        ) : onDismiss ? (
          <button
            type="button"
            onClick={onDismiss}
            className="flex-1 flex items-center justify-center gap-1.5 py-1.5 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover text-studio-primary border border-studio-border text-xs font-medium transition-colors"
          >
            <X className="w-3.5 h-3.5" />
            <span>{t('jobClose')}</span>
          </button>
        ) : null}
      </div>
    </div>
  );
};
