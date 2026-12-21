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
  const translatedCount = activeJob.translated_cues ?? activeJob.completed_cues;
  const skippedCount = activeJob.skipped_cues ?? 0;
  const untranslatedCount = activeJob.untranslated_cues ?? activeJob.failed_cues ?? 0;
  const isPartialCompleted = activeJob.status === 'completed' && untranslatedCount > 0;

  const percent =
    activeJob.total_cues > 0
      ? Math.min(100, Math.max(0, Math.round(((translatedCount + skippedCount) / activeJob.total_cues) * 100)))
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

  return (
    <div className="bg-obsidian-canvas p-3 rounded-md border border-indigo-900/60 flex flex-col gap-2">
      <div className="flex items-center justify-between text-xs">
        <span className="font-semibold text-slate-200 flex items-center gap-1">
          <span>{t('jobLabel')}</span>
          <span className="ltr-isolated font-mono">#{activeJob.id}</span>
        </span>
        <span
          className={`px-1.5 py-0.5 rounded text-[10px] font-medium ${
            activeJob.status === 'running'
              ? 'bg-emerald-950 text-emerald-400 animate-pulse'
              : activeJob.status === 'paused'
              ? 'bg-amber-950 text-amber-300'
              : isPartialCompleted
              ? 'bg-amber-950 text-amber-300 border border-amber-700/50'
              : activeJob.status === 'completed'
              ? 'bg-indigo-950 text-indigo-300'
              : activeJob.status === 'failed'
              ? 'bg-rose-950 text-rose-300'
              : 'bg-slate-800 text-slate-400'
          }`}
        >
          {statusLabel}
        </span>
      </div>

      {/* Progress Bar */}
      <div className="w-full bg-obsidian-hover rounded-full h-2 overflow-hidden">
        <div
          style={{ width: `${percent}%` }}
          className="bg-indigo-500 h-full transition-[width] duration-300 rounded-full"
        />
      </div>

      <div className="flex items-center justify-between text-[11px] text-slate-400">
        <span className="flex items-center gap-1">
          <span className="font-mono ltr-isolated">
            {translatedCount} / {activeJob.total_cues}
          </span>
          <span>{t('jobCuesUnit')}</span>
          <span className="font-mono ltr-isolated">({percent}%)</span>
        </span>
        <div className="flex items-center gap-2">
          <span className="flex items-center gap-1">
            <span>{t('jobBatchLabel')}</span>
            <span className="font-mono ltr-isolated">
              {activeJob.current_batch} / {activeJob.total_batches}
            </span>
          </span>
        </div>
      </div>

      {/* Honest 3-way Breakdown */}
      <div className="grid grid-cols-3 gap-1 text-[10px] text-center">
        <div className="px-1.5 py-1 rounded bg-emerald-950/40 border border-emerald-800/40 text-emerald-300">
          <div className="text-[9px] text-slate-400">{t('jobActuallyTranslated')}</div>
          <div className="font-mono font-bold ltr-isolated">{translatedCount}</div>
        </div>
        <div className="px-1.5 py-1 rounded bg-slate-900/70 border border-slate-700/50 text-slate-300">
          <div className="text-[9px] text-slate-400">{t('jobIntentionallySkipped')}</div>
          <div className="font-mono font-bold ltr-isolated">{skippedCount}</div>
        </div>
        <div
          className={`px-1.5 py-1 rounded border ${
            untranslatedCount > 0
              ? 'bg-rose-950/60 border-rose-700/60 text-rose-300'
              : 'bg-slate-900/70 border-slate-700/50 text-slate-400'
          }`}
        >
          <div className="text-[9px] text-slate-400">{t('jobRemainingUntranslated')}</div>
          <div className="font-mono font-bold ltr-isolated">{untranslatedCount}</div>
        </div>
      </div>

      {activeJob.error_message && (
        <div className="p-2 rounded bg-rose-950/60 border border-rose-800/50 text-rose-300 text-[11px] leading-relaxed">
          {activeJob.error_message}
        </div>
      )}

      {!isRunningOrPaused && untranslatedCount > 0 && (onRetryUntranslated || onFilterUntranslated) && (
        <div className="flex items-center gap-1.5">
          {onRetryUntranslated && (
            <button
              type="button"
              onClick={onRetryUntranslated}
              className="flex-1 flex items-center justify-center gap-1 py-1.5 px-2 rounded bg-amber-950/80 hover:bg-amber-900/80 text-amber-200 border border-amber-700/50 text-[11px] font-semibold transition-colors"
            >
              <RotateCcw className="w-3 h-3 shrink-0" />
              <span>{t('jobRetryRemainingOnly')}</span>
            </button>
          )}
          {onFilterUntranslated && (
            <button
              type="button"
              onClick={onFilterUntranslated}
              title={t('jobShowUntranslatedTitle')}
              className="flex items-center justify-center gap-1 py-1.5 px-2 rounded bg-obsidian-hover hover:bg-slate-800 text-slate-200 border border-obsidian-border text-[11px] transition-colors"
            >
              <Filter className="w-3 h-3 text-amber-400 shrink-0" />
              <span>{t('jobShowUntranslatedBtn')}</span>
            </button>
          )}
        </div>
      )}

      {/* Controls */}
      <div className="flex items-center gap-2 pt-1">
        {activeJob.status === 'running' ? (
          <button
            onClick={onPause}
            className="flex-1 flex items-center justify-center gap-1 py-1 rounded bg-amber-950/70 hover:bg-amber-900/80 text-amber-300 border border-amber-800/40 text-xs transition-colors"
          >
            <Pause className="w-3 h-3" />
            <span>{t('jobPause')}</span>
          </button>
        ) : activeJob.status === 'paused' ? (
          <button
            onClick={onResume}
            className="flex-1 flex items-center justify-center gap-1 py-1 rounded bg-emerald-950/70 hover:bg-emerald-900/80 text-emerald-300 border border-emerald-800/40 text-xs transition-colors"
          >
            <Play className="w-3 h-3" />
            <span>{t('jobResume')}</span>
          </button>
        ) : null}

        {isRunningOrPaused ? (
          <button
            onClick={onCancel}
            className="flex-1 flex items-center justify-center gap-1 py-1 rounded bg-rose-950/70 hover:bg-rose-900/80 text-rose-300 border border-rose-800/40 text-xs transition-colors"
          >
            <XCircle className="w-3 h-3" />
            <span>{t('jobCancel')}</span>
          </button>
        ) : onDismiss ? (
          <button
            onClick={onDismiss}
            className="flex-1 flex items-center justify-center gap-1 py-1 rounded bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700 text-xs transition-colors"
          >
            <X className="w-3 h-3" />
            <span>{t('jobClose')}</span>
          </button>
        ) : null}
      </div>
    </div>
  );
};
