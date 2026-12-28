import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Activity,
  ChevronDown,
  ChevronUp,
  Info,
  RotateCcw,
} from 'lucide-react';
import type { TokenTelemetrySnapshot } from '../../core/localAiTypes';
import {
  getTokenTelemetry,
  isTauriRuntime,
  onTokenTelemetry,
  resetTokenTelemetry,
} from './localAiIpc';
import { useI18nStore } from '../../store/i18nStore';

const EMPTY_TELEMETRY: TokenTelemetrySnapshot = {
  last_completion_tokens: 0,
  last_prompt_tokens: 0,
  session_completion_tokens: 0,
  session_prompt_tokens: 0,
  tokens_per_second: 0,
  active_model: null,
  is_generating: false,
  is_actual_usage: false,
};

function formatInt(value: number): string {
  if (!Number.isFinite(value) || value < 0) {
    return '0';
  }
  return Math.round(value).toLocaleString('en-US');
}

export const TokenCounterWidget: React.FC = () => {
  const { t, locale } = useI18nStore();
  const isAr = locale === 'ar';
  const [telemetry, setTelemetry] =
    useState<TokenTelemetrySnapshot>(EMPTY_TELEMETRY);
  const [isCollapsed, setIsCollapsed] = useState<boolean>(false);
  const [isDetailsOpen, setIsDetailsOpen] = useState<boolean>(false);
  const [isResetting, setIsResetting] = useState<boolean>(false);
  const containerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }

    let isMounted = true;
    let unlisten: (() => void) | undefined;

    void getTokenTelemetry()
      .then((snapshot) => {
        if (isMounted && snapshot) {
          setTelemetry(snapshot);
        }
      })
      .catch(() => {
        // Keep zeroed fallback if engine telemetry has not initialized yet.
      });

    void onTokenTelemetry((snapshot) => {
      if (isMounted && snapshot) {
        setTelemetry(snapshot);
      }
    })
      .then((fn) => {
        if (isMounted) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {
        // Ignore event subscription errors in unsupported runtimes.
      });

    return () => {
      isMounted = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!isDetailsOpen) {
      return;
    }

    const handlePointerDown = (event: MouseEvent) => {
      if (
        containerRef.current &&
        !containerRef.current.contains(event.target as Node)
      ) {
        setIsDetailsOpen(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setIsDetailsOpen(false);
      }
    };

    document.addEventListener('mousedown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [isDetailsOpen]);

  const handleReset = useCallback(async () => {
    if (isResetting) {
      return;
    }
    setIsResetting(true);
    try {
      if (isTauriRuntime()) {
        const snapshot = await resetTokenTelemetry();
        setTelemetry(snapshot);
      } else {
        setTelemetry(EMPTY_TELEMETRY);
      }
    } catch {
      // Keep existing state if reset command fails.
    } finally {
      setIsResetting(false);
    }
  }, [isResetting]);

  const handleToggleCollapse = useCallback(() => {
    setIsCollapsed((prev) => {
      const next = !prev;
      if (next) {
        setIsDetailsOpen(false);
      }
      return next;
    });
  }, []);

  const speedText = `${(Number.isFinite(telemetry.tokens_per_second)
    ? Math.max(0, telemetry.tokens_per_second)
    : 0
  ).toFixed(1)} tok/s`;

  return (
    <div
      ref={containerRef}
      role="region"
      aria-label={t('tokenCounterLabel')}
      className="hidden sm:block fixed bottom-3 left-1/2 -translate-x-1/2 z-30 max-w-[calc(100vw-2rem)]"
    >
      {/* Expandable Details Popover */}
      {!isCollapsed && isDetailsOpen && (
        <div
          role="dialog"
          aria-label={isAr ? 'تفاصيل قياس التوكن' : 'Token usage details'}
          className="absolute bottom-full left-1/2 mb-2 w-72 -translate-x-1/2 rounded-panel border border-studio-border bg-studio-elevated p-3.5 text-xs text-studio-primary"
        >
          <div className="mb-2.5 flex items-center justify-between border-b border-obsidian-border pb-2">
            <span className="font-bold text-studio-primary">
              {isAr ? 'تفاصيل التوكن للجلسة' : 'Session token details'}
            </span>
            <span
              className={`rounded px-1.5 py-0.5 text-[11px] font-semibold ${
                telemetry.is_actual_usage
                  ? 'bg-signal-emerald/15 text-signal-emerald'
                  : 'bg-obsidian-hover text-studio-secondary'
              }`}
            >
              {telemetry.is_actual_usage
                ? isAr
                  ? 'قياس فعلي'
                  : 'Actual'
                : isAr
                  ? 'غير متاح'
                  : 'Unavailable'}
            </span>
          </div>

          <dl className="space-y-2">
            <div className="flex items-center justify-between gap-2">
              <dt className="text-studio-secondary">
                {`${t('tokenCounterPromptLabel')} (${isAr ? 'الجلسة' : 'session'})`}
              </dt>
              <dd className="ltr-isolated tabular-nums font-semibold text-studio-primary">
                {formatInt(telemetry.session_prompt_tokens)}
              </dd>
            </div>

            <div className="flex items-center justify-between gap-2">
              <dt className="text-studio-secondary">
                {`${t('tokenCounterPromptLabel')} (${isAr ? 'الأخير' : 'last'})`}
              </dt>
              <dd className="ltr-isolated tabular-nums font-semibold text-studio-primary">
                {formatInt(telemetry.last_prompt_tokens)}
              </dd>
            </div>

            <div className="flex items-center justify-between gap-2">
              <dt className="text-studio-secondary">{t('tokenCounterActiveModel')}</dt>
              <dd
                className="ltr-isolated max-w-[10.5rem] truncate font-semibold text-signal-cyan"
                title={telemetry.active_model ?? undefined}
              >
                {telemetry.active_model && telemetry.active_model.trim().length > 0
                  ? telemetry.active_model
                  : isAr
                    ? 'غير محدد'
                    : 'None'}
              </dd>
            </div>
          </dl>

          <p className={`mt-2.5 border-t border-obsidian-border pt-2 text-[11px] leading-relaxed text-studio-secondary ${isAr ? 'arabic-text' : ''}`}>
            {telemetry.is_actual_usage
              ? t('tokenCounterActualHint')
              : t('tokenCounterUnavailableHint')}
          </p>
        </div>
      )}

      {/* Collapsed Tiny Pill */}
      {isCollapsed ? (
        <button
          type="button"
          onClick={handleToggleCollapse}
          aria-expanded={false}
          aria-label={t('tokenCounterExpand')}
          className="inline-flex h-8 items-center gap-2 rounded-full border border-obsidian-border bg-obsidian-card px-3 text-xs font-semibold text-studio-primary shadow-lg transition-colors duration-150 ease-out hover:border-obsidian-subtle hover:bg-obsidian-hover hover:text-studio-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary"
        >
          <span
            aria-hidden="true"
            className={`h-2 w-2 rounded-full ${
              telemetry.is_generating
                ? 'bg-brand-primary animate-pulse'
                : 'bg-slate-500'
            }`}
          />
          <span>{t('tokenCounterPill')}</span>
          <ChevronUp className="h-3.5 w-3.5 text-studio-secondary" aria-hidden="true" />
        </button>
      ) : (
        /* Expanded Persistent Counter Pill */
        <div className="inline-flex items-center gap-2 rounded-full border border-obsidian-border bg-obsidian-card px-3 py-1.5 text-xs text-studio-primary shadow-xl">
          {/* Status Indicator Dot */}
          <span
            aria-hidden="true"
            title={
              telemetry.is_generating
                ? isAr
                  ? 'جارٍ التوليد'
                  : 'Generating'
                : t('localAiStateIdle')
            }
            className={`h-2 w-2 shrink-0 rounded-full ${
              telemetry.is_generating
                ? 'bg-brand-primary animate-pulse'
                : telemetry.is_actual_usage
                  ? 'bg-signal-emerald'
                  : 'bg-slate-500'
            }`}
          />

          {/* Label + Session Completion Tokens */}
          <div className="flex items-center gap-1.5 whitespace-nowrap">
            <span className="font-semibold text-studio-secondary">
              {t('tokenCounterLabel')}
            </span>
            <span className="ltr-isolated tabular-nums text-sm font-bold text-slate-50">
              {formatInt(telemetry.session_completion_tokens)}
            </span>
            {telemetry.last_completion_tokens > 0 && (
              <span className="ltr-isolated tabular-nums rounded-full border border-signal-emerald/30 bg-signal-emerald/15 px-1.5 py-0.5 text-[11px] font-semibold text-signal-emerald">
                +{formatInt(telemetry.last_completion_tokens)}
              </span>
            )}
          </div>

          <span className="h-3.5 w-px bg-obsidian-border" aria-hidden="true" />

          {/* Real Speed */}
          <div className="flex items-center gap-1 whitespace-nowrap text-studio-secondary">
            <Activity
              className="h-3.5 w-3.5 shrink-0 text-signal-cyan"
              aria-hidden="true"
            />
            <span className="ltr-isolated tabular-nums font-semibold text-studio-primary">
              {speedText}
            </span>
          </div>

          <span className="h-3.5 w-px bg-obsidian-border" aria-hidden="true" />

          {/* Popover Toggle */}
          <button
            type="button"
            onClick={() => setIsDetailsOpen((prev) => !prev)}
            aria-expanded={isDetailsOpen}
            aria-label={isAr ? 'عرض تفاصيل التوكن' : 'Show token details'}
            title={isAr ? 'تفاصيل التوكن' : 'Token details'}
            className={`inline-flex h-6 w-6 items-center justify-center rounded-full transition-colors duration-150 ease-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary ${
              isDetailsOpen
                ? 'bg-obsidian-hover text-brand-primary'
                : 'text-studio-secondary hover:bg-obsidian-hover hover:text-studio-primary'
            }`}
          >
            <Info className="h-3.5 w-3.5" aria-hidden="true" />
          </button>

          {/* 1-Click Reset Button */}
          <button
            type="button"
            onClick={() => void handleReset()}
            disabled={isResetting}
            className="inline-flex h-6 items-center gap-1 rounded-full border border-obsidian-border bg-obsidian-canvas px-2 text-[11px] font-semibold text-studio-secondary transition-colors duration-150 ease-out hover:border-obsidian-subtle hover:bg-obsidian-hover hover:text-studio-primary disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary"
          >
            <RotateCcw className="h-3 w-3" aria-hidden="true" />
            <span>{t('tokenCounterReset')}</span>
          </button>

          {/* Collapse Button */}
          <button
            type="button"
            onClick={handleToggleCollapse}
            aria-expanded={true}
            aria-label={t('tokenCounterCollapse')}
            title={t('tokenCounterCollapse')}
            className="inline-flex h-6 w-6 items-center justify-center rounded-full text-studio-secondary transition-colors duration-150 ease-out hover:bg-obsidian-hover hover:text-studio-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary"
          >
            <ChevronDown className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      )}
    </div>
  );
};

export default TokenCounterWidget;
