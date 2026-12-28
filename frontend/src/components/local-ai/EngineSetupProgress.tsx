import React from 'react';
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  Download,
  Loader2,
  Pause,
  Play,
  RotateCcw,
  Square,
  X,
} from 'lucide-react';
import type {
  BackendKind,
  DownloadPhase,
  DownloadProgressEvent,
  EngineLifecycleState,
  EngineStatusEvent,
} from '../../core/localAiTypes';
import { useI18nStore } from '../../store/i18nStore';

export interface EngineStatusBadgeProps {
  status: EngineStatusEvent | null;
  compact?: boolean;
  showNoticeBanner?: boolean;
}

function getBackendShortLabel(backend: BackendKind): string {
  switch (backend) {
    case 'cuda':
      return 'CUDA';
    case 'vulkan':
      return 'Vulkan';
    case 'cpu_avx2':
      return 'CPU AVX2';
    case 'cpu_no_avx':
    default:
      return 'CPU';
  }
}

function getLifecycleMeta(
  state: EngineLifecycleState,
  t: ReturnType<typeof useI18nStore.getState>['t']
): {
  label: string;
  badgeClasses: string;
  dotClasses: string;
  isAnimated: boolean;
} {
  switch (state) {
    case 'loading':
      return {
        label: t('localAiStateLoading'),
        badgeClasses:
          'border-brand-primary/40 bg-brand-primary/15 text-brand-primary',
        dotClasses: 'bg-brand-primary',
        isAnimated: true,
      };
    case 'ready':
      return {
        label: t('localAiStateReady'),
        badgeClasses:
          'border-signal-emerald/40 bg-signal-emerald/15 text-signal-emerald',
        dotClasses: 'bg-signal-emerald',
        isAnimated: false,
      };
    case 'auto_recovered':
      return {
        label: t('localAiStateAutoRecovered'),
        badgeClasses:
          'border-brand-primary/50 bg-brand-primary/15 text-status-warning',
        dotClasses: 'bg-brand-primary',
        isAnimated: false,
      };
    case 'stopped':
      return {
        label: t('localAiStateStopped'),
        badgeClasses: 'border-obsidian-subtle bg-obsidian-hover text-studio-secondary',
        dotClasses: 'bg-slate-400',
        isAnimated: false,
      };
    case 'error':
      return {
        label: t('localAiStateError'),
        badgeClasses: 'border-signal-rose/45 bg-signal-rose/15 text-signal-rose',
        dotClasses: 'bg-signal-rose',
        isAnimated: false,
      };
    case 'idle':
    default:
      return {
        label: t('localAiStateIdle'),
        badgeClasses: 'border-obsidian-border bg-obsidian-hover text-studio-secondary',
        dotClasses: 'bg-slate-400',
        isAnimated: false,
      };
  }
}

export const EngineStatusBadge: React.FC<EngineStatusBadgeProps> = ({
  status,
  compact = false,
  showNoticeBanner = false,
}) => {
  const { t, locale } = useI18nStore();
  const isAr = locale === 'ar';
  const state: EngineLifecycleState = status?.state ?? 'idle';
  const meta = getLifecycleMeta(state, t);
  const noticeText =
    (locale === 'en' && status?.notice_en?.trim()
      ? status.notice_en.trim()
      : status?.notice_ar?.trim()) || null;
  const shouldShowInlineBanner =
    showNoticeBanner &&
    Boolean(noticeText) &&
    (state === 'auto_recovered' || state === 'error' || Boolean(noticeText));

  return (
    <div className="flex flex-col gap-2">
      <div
        role="status"
        aria-live="polite"
        title={noticeText ?? undefined}
        className={`inline-flex w-fit items-center gap-2 rounded-lg border px-2.5 py-1 text-xs font-semibold ${meta.badgeClasses}`}
      >
        {meta.isAnimated ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        ) : state === 'auto_recovered' ? (
          <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
        ) : state === 'error' ? (
          <AlertCircle className="h-3.5 w-3.5" aria-hidden="true" />
        ) : state === 'ready' ? (
          <CheckCircle2 className="h-3.5 w-3.5" aria-hidden="true" />
        ) : (
          <span
            aria-hidden="true"
            className={`h-2 w-2 rounded-full ${meta.dotClasses}`}
          />
        )}

        <span>{meta.label}</span>

        {!compact && status?.backend && (
          <span className="ltr-isolated border-s border-current/25 ps-2 text-[11px] opacity-90">
            {getBackendShortLabel(status.backend)}
          </span>
        )}
      </div>

      {shouldShowInlineBanner && noticeText && (
        <div
          role={state === 'error' ? 'alert' : 'status'}
          className={`flex items-start gap-2 rounded-lg border px-3 py-2 text-xs ${
            state === 'error'
              ? 'border-signal-rose/40 bg-signal-rose/10 text-status-danger'
              : 'border-brand-primary/40 bg-brand-primary/10 text-status-warning'
          }`}
        >
          {state === 'error' ? (
            <AlertCircle
              className="mt-0.5 h-4 w-4 shrink-0 text-signal-rose"
              aria-hidden="true"
            />
          ) : (
            <AlertTriangle
              className="mt-0.5 h-4 w-4 shrink-0 text-brand-primary"
              aria-hidden="true"
            />
          )}
          <p className={`${isAr ? 'arabic-text ' : ''}leading-relaxed`}>
            {noticeText}
          </p>
        </div>
      )}
    </div>
  );
};

export interface EngineSetupProgressProps {
  progress: DownloadProgressEvent | null;
  engineStatus: EngineStatusEvent | null;
  selectedModelName?: string | null;
  canStartSetup: boolean;
  isBusy?: boolean;
  onStartSetup: () => void;
  onPause?: () => void;
  onResume?: () => void;
  onCancel?: () => void;
  onStartEngine?: () => void;
  onStopEngine?: () => void;
  errorMessage?: string | null;
  compact?: boolean;
}

function getPhaseLabel(phase: DownloadPhase, isAr: boolean): string {
  switch (phase) {
    case 'pending':
      return isAr ? 'جارٍ التحضير للتنزيل' : 'Preparing download';
    case 'downloading':
      return isAr ? 'جارٍ تنزيل الملفات' : 'Downloading files';
    case 'verifying':
      return isAr ? 'جارٍ التحقق من سلامة الملفات' : 'Verifying file integrity';
    case 'extracting':
      return isAr
        ? 'جارٍ فك الضغط وتثبيت المحرك'
        : 'Extracting and installing engine';
    case 'self_testing':
      return isAr ? 'جارٍ الفحص الذاتي للمحرك' : 'Running engine self-test';
    case 'completed':
      return isAr ? 'اكتمل التجهيز بنجاح' : 'Setup completed successfully';
    case 'paused':
      return isAr ? 'التنزيل متوقف مؤقتاً' : 'Download paused';
    case 'cancelled':
      return isAr ? 'تم إلغاء التجهيز' : 'Setup cancelled';
    case 'failed':
      return isAr ? 'تعذر إكمال التجهيز' : 'Setup failed';
    default:
      return isAr ? 'جارٍ المعالجة' : 'Processing';
  }
}

function formatBytesGb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0.00 GB';
  }
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb < 0.1) {
    const mb = bytes / (1024 * 1024);
    return `${mb.toFixed(1)} MB`;
  }
  return `${gb.toFixed(2)} GB`;
}

function formatEta(etaSecs?: number | null): string | null {
  if (etaSecs == null || !Number.isFinite(etaSecs) || etaSecs < 0) {
    return null;
  }
  const total = Math.round(etaSecs);
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  if (hours > 0) {
    return `${hours}:${pad(mins)}:${pad(secs)}`;
  }
  return `${pad(mins)}:${pad(secs)}`;
}

export const EngineSetupProgress: React.FC<EngineSetupProgressProps> = ({
  progress,
  engineStatus,
  selectedModelName,
  canStartSetup,
  isBusy = false,
  onStartSetup,
  onPause,
  onResume,
  onCancel,
  onStartEngine,
  onStopEngine,
  errorMessage,
  compact = false,
}) => {
  const { t, locale } = useI18nStore();
  const isAr = locale === 'ar';
  const phase = progress?.phase ?? null;
  const isDownloading = phase === 'downloading' || phase === 'pending';
  const isPaused = phase === 'paused';
  const isPostDownload =
    phase === 'verifying' || phase === 'extracting' || phase === 'self_testing';
  const isActiveProgress = isDownloading || isPaused || isPostDownload;
  const isFailed = phase === 'failed' || Boolean(errorMessage);

  const engineState = engineStatus?.state ?? 'idle';
  const isEngineRunning =
    engineState === 'ready' || engineState === 'auto_recovered';
  const isEngineLoading = engineState === 'loading';

  const clampedPercent = Math.max(
    0,
    Math.min(100, Number.isFinite(progress?.percent) ? progress!.percent : 0)
  );
  const etaFormatted = formatEta(progress?.eta_secs);
  const activeError = progress?.error || errorMessage || null;
  const hasEngineNotice = Boolean(
    engineStatus?.notice_ar?.trim() || engineStatus?.notice_en?.trim()
  );
  const showItemLabel = Boolean(
    progress?.item_label_ar &&
      (isAr || !/[\u0600-\u06FF]/.test(progress.item_label_ar))
  );

  return (
    <section
      aria-label={
        isAr ? 'تجهيز وتشغيل المحرك المحلي' : 'Local AI engine setup and control'
      }
      className={`rounded-xl border border-obsidian-border bg-obsidian-card ${
        compact ? 'p-4' : 'p-5'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 className="text-base font-semibold text-studio-primary">
            {isAr ? 'تجهيز المحرك المحلي' : 'Local AI Engine Setup'}
          </h3>
          {selectedModelName && (
            <p className="mt-0.5 text-xs text-studio-secondary">
              {isAr ? 'النموذج المحدد:' : 'Selected model:'}{' '}
              <span className="ltr-isolated inline-block font-medium text-studio-primary">
                {selectedModelName}
              </span>
            </p>
          )}
        </div>

        <EngineStatusBadge status={engineStatus} compact={compact} />
      </div>

      {/* Engine notice banner when auto-recovered or error */}
      {hasEngineNotice &&
        (engineState === 'auto_recovered' || engineState === 'error') && (
          <div className="mt-3">
            <EngineStatusBadge
              status={engineStatus}
              compact
              showNoticeBanner
            />
          </div>
        )}

      {/* Unified progress panel when active, completed, paused, or failed */}
      {progress && (isActiveProgress || phase === 'completed' || phase === 'failed') && (
        <div className="mt-4 space-y-3 border-t border-obsidian-border pt-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="min-w-0">
              <div className="text-sm font-semibold text-studio-primary">
                {getPhaseLabel(progress.phase, isAr)}
              </div>
              {showItemLabel && (
                <div className="mt-0.5 text-xs text-studio-secondary">
                  {progress.item_label_ar}
                </div>
              )}
            </div>

            <span className="ltr-isolated tabular-nums text-sm font-bold text-brand-primary">
              {clampedPercent.toFixed(1)}%
            </span>
          </div>

          {/* Progress Bar */}
          <div
            role="progressbar"
            aria-label={getPhaseLabel(progress.phase, isAr)}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(clampedPercent)}
            className="relative h-2.5 w-full overflow-hidden rounded-full bg-obsidian-hover"
          >
            {isPostDownload ? (
              <div className="subnova-indeterminate-bar h-full rounded-full bg-brand-primary" />
            ) : (
              <div
                className={`h-full rounded-full transition-[width] duration-200 ease-out ${
                  phase === 'failed'
                    ? 'bg-signal-rose'
                    : phase === 'completed'
                      ? 'bg-signal-emerald'
                      : isPaused
                        ? 'bg-amber-500/60'
                        : 'bg-brand-primary'
                }`}
                style={{ width: `${clampedPercent}%` }}
              />
            )}
          </div>

          {/* Live Telemetry Row */}
          <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1.5 text-xs text-studio-secondary">
            <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
              {progress.total_bytes > 0 && (
                <span className="ltr-isolated tabular-nums text-studio-secondary">
                  {formatBytesGb(progress.downloaded_bytes)} /{' '}
                  {formatBytesGb(progress.total_bytes)}
                </span>
              )}

              {isDownloading && progress.speed_mb_s > 0 && (
                <span className="ltr-isolated tabular-nums font-medium text-signal-cyan">
                  {progress.speed_mb_s.toFixed(1)} MB/s
                </span>
              )}
            </div>

            {isDownloading && etaFormatted && (
              <div className="flex items-center gap-1 text-studio-secondary">
                <span>{isAr ? 'الوقت المتبقي:' : 'ETA:'}</span>
                <span className="ltr-isolated tabular-nums font-medium text-studio-primary">
                  {etaFormatted}
                </span>
              </div>
            )}
          </div>

          {/* Pause / Resume / Cancel controls */}
          {isActiveProgress && (
            <div className="flex flex-wrap items-center gap-2 pt-1">
              {isDownloading && onPause && (
                <button
                  type="button"
                  onClick={onPause}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-obsidian-subtle bg-obsidian-hover px-3 py-1.5 text-xs font-medium text-studio-primary transition-colors duration-150 hover:border-brand-primary/60"
                >
                  <Pause className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t('localAiPauseBtn')}</span>
                </button>
              )}

              {isPaused && onResume && (
                <button
                  type="button"
                  onClick={onResume}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-brand-primary px-3 py-1.5 text-xs font-semibold text-obsidian-canvas transition-colors duration-150 hover:bg-brand-hover"
                >
                  <Play className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t('localAiResumeBtn')}</span>
                </button>
              )}

              {onCancel && (
                <button
                  type="button"
                  onClick={onCancel}
                  disabled={isPostDownload}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-signal-rose/40 bg-signal-rose/10 px-3 py-1.5 text-xs font-medium text-signal-rose transition-colors duration-150 hover:bg-signal-rose/20 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <X className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t('localAiCancelBtn')}</span>
                </button>
              )}
            </div>
          )}
        </div>
      )}

      {/* Error Message Banner */}
      {isFailed && activeError && (
        <div
          role="alert"
          className="mt-4 flex items-start gap-2.5 rounded-lg border border-signal-rose/40 bg-signal-rose/10 px-3.5 py-3 text-xs text-status-danger"
        >
          <AlertCircle
            className="mt-0.5 h-4 w-4 shrink-0 text-signal-rose"
            aria-hidden="true"
          />
          <p className={`${isAr ? 'arabic-text ' : ''}leading-relaxed`}>
            {activeError}
          </p>
        </div>
      )}

      {/* Primary Action Footer */}
      {!isActiveProgress && (
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-obsidian-border pt-4">
          {isEngineRunning ? (
            <>
              <div className="text-xs text-studio-secondary">
                {isAr
                  ? 'المحرك المحلي يعمل وجاهز لاستقبال مهام الترجمة.'
                  : 'Local engine is running and ready for translation jobs.'}
                {engineStatus?.port && (
                  <span className="ltr-isolated tabular-nums ms-1.5 text-studio-secondary">
                    (127.0.0.1:{engineStatus.port})
                  </span>
                )}
              </div>
              {onStopEngine && (
                <button
                  type="button"
                  onClick={onStopEngine}
                  disabled={isBusy}
                  className="inline-flex items-center gap-2 rounded-lg border border-signal-rose/45 bg-signal-rose/10 px-4 py-2 text-xs font-semibold text-signal-rose transition-colors duration-150 hover:bg-signal-rose/20 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Square className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t('localAiStopEngineBtn')}</span>
                </button>
              )}
            </>
          ) : (
            <div className="flex w-full flex-wrap items-center justify-between gap-3">
              <button
                type="button"
                onClick={onStartSetup}
                disabled={!canStartSetup || isBusy || isEngineLoading}
                className="inline-flex items-center justify-center gap-2 rounded-lg bg-brand-primary px-5 py-2.5 text-sm font-bold text-obsidian-canvas transition-colors duration-150 hover:bg-brand-hover disabled:cursor-not-allowed disabled:opacity-50"
              >
                {isBusy || isEngineLoading ? (
                  <Loader2
                    className="h-4 w-4 animate-spin"
                    aria-hidden="true"
                  />
                ) : isFailed ? (
                  <RotateCcw className="h-4 w-4" aria-hidden="true" />
                ) : (
                  <Download className="h-4 w-4" aria-hidden="true" />
                )}
                <span>
                  {isFailed
                    ? isAr
                      ? 'إعادة المحاولة'
                      : 'Retry'
                    : t('localAiSetupAndStartBtn')}
                </span>
              </button>

              {engineState === 'stopped' && onStartEngine && (
                <button
                  type="button"
                  onClick={onStartEngine}
                  disabled={isBusy || isEngineLoading}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-obsidian-subtle bg-obsidian-hover px-3.5 py-2 text-xs font-medium text-studio-primary transition-colors duration-150 hover:border-brand-primary/60 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Play className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t('localAiStartEngineBtn')}</span>
                </button>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  );
};
