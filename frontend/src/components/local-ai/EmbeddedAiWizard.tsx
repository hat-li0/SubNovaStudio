import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Cloud, Info } from 'lucide-react';
import type {
  DownloadProgressEvent,
  EngineStatusEvent,
  HardwareCapabilities,
  ModelRecommendation,
} from '../../core/localAiTypes';
import {
  cancelDownload,
  formatLocalAiError,
  getEngineStatus,
  getRecommendation,
  isTauriRuntime,
  onDownloadProgress,
  onEngineNotice,
  onEngineStatus,
  pauseDownload,
  probeHardware,
  resumeDownload,
  setupEngineAndModel,
  startEngine,
  stopEngine,
  TAURI_UNAVAILABLE_AR,
} from './localAiIpc';
import { HardwareSummaryCard } from './HardwareSummaryCard';
import { ModelRecommendationCard } from './ModelRecommendationCard';
import {
  EngineSetupProgress,
  EngineStatusBadge,
} from './EngineSetupProgress';
import { ModelManagerPanel } from './ModelManagerPanel';
import { useI18nStore } from '../../store/i18nStore';
import { useSettingsStore, type EmbeddedBackendPref } from '../../store/settingsStore';
import type { BackendKind } from '../../core/localAiTypes';

function resolveBackendParams(
  pref: EmbeddedBackendPref,
  hw: HardwareCapabilities | null
): { preferCuda: boolean; backend?: BackendKind } {
  if (pref === 'cuda') {
    return { preferCuda: true, backend: 'cuda' };
  }
  if (pref === 'vulkan') {
    return { preferCuda: false, backend: 'vulkan' };
  }
  if (pref === 'cpu') {
    const cpuBackend: BackendKind = hw?.has_avx2 ? 'cpu_avx2' : 'cpu_no_avx';
    return { preferCuda: false, backend: cpuBackend };
  }
  // Auto: let Rust choose CUDA for NVIDIA, Vulkan for AMD/Intel, CPU otherwise
  return { preferCuda: Boolean(hw?.cuda_available), backend: undefined };
}

export interface EmbeddedAiWizardProps {
  onSwitchToCloud?: () => void;
  onEngineReady?: (modelId: string) => void;
  compact?: boolean;
}

export const EmbeddedAiWizard: React.FC<EmbeddedAiWizardProps> = ({
  onSwitchToCloud,
  onEngineReady,
  compact = false,
}) => {
  const { t, locale } = useI18nStore();
  const isAr = locale === 'ar';
  const [hardware, setHardware] = useState<HardwareCapabilities | null>(null);
  const [recommendation, setRecommendation] =
    useState<ModelRecommendation | null>(null);
  const [selectedModelId, setSelectedModelId] = useState<string | null>(null);
  const embeddedBackendPref = useSettingsStore((s) => s.embeddedBackendPref);
  const setEmbeddedBackendPref = useSettingsStore((s) => s.setEmbeddedBackendPref);
  const preferCuda =
    embeddedBackendPref === 'cuda' ||
    (embeddedBackendPref === 'auto' && Boolean(hardware?.cuda_available));
  const setPreferCuda = useCallback(
    (enabled: boolean) => {
      setEmbeddedBackendPref(enabled ? 'cuda' : 'vulkan');
    },
    [setEmbeddedBackendPref]
  );
  const [progress, setProgress] = useState<DownloadProgressEvent | null>(null);
  const [engineStatus, setEngineStatus] = useState<EngineStatusEvent | null>(
    null
  );
  const [loadingHardware, setLoadingHardware] = useState(true);
  const [loadingRec, setLoadingRec] = useState(true);
  const [isBusy, setIsBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [previewUnavailable, setPreviewUnavailable] = useState(false);
  const [activeTab, setActiveTab] = useState<'setup' | 'models'>('setup');

  const lastNotifiedReadyModelRef = useRef<string | null>(null);

  const loadInitialState = useCallback(async () => {
    if (!isTauriRuntime()) {
      setPreviewUnavailable(true);
      setLoadingHardware(false);
      setLoadingRec(false);
      return;
    }

    setPreviewUnavailable(false);
    setErrorMessage(null);
    setLoadingHardware(true);
    setLoadingRec(true);

    try {
      const [hwResult, recResult, statusResult] = await Promise.all([
        probeHardware(),
        getRecommendation(null),
        getEngineStatus().catch(() => null),
      ]);

      setHardware(hwResult);
      setRecommendation(recResult);
      setSelectedModelId(
        recResult.recommended_model?.id ?? recResult.all_models[0]?.id ?? null
      );
      if (statusResult) {
        setEngineStatus(statusResult);
      }
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    } finally {
      setLoadingHardware(false);
      setLoadingRec(false);
    }
  }, []);

  useEffect(() => {
    void loadInitialState();
  }, [loadInitialState]);

  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }

    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const subscribe = async () => {
      try {
        const unProgress = await onDownloadProgress((payload) => {
          if (!disposed) {
            setProgress(payload);
            if (payload.error) {
              setErrorMessage(payload.error);
            }
          }
        });
        const unStatus = await onEngineStatus((payload) => {
          if (!disposed) {
            setEngineStatus(payload);
          }
        });
        const unNotice = await onEngineNotice((payload) => {
          if (!disposed) {
            setEngineStatus((prev) => ({
              ...(prev ?? { state: 'idle' }),
              ...payload,
            }));
          }
        });

        if (disposed) {
          unProgress();
          unStatus();
          unNotice();
          return;
        }
        unlisteners.push(unProgress, unStatus, unNotice);
      } catch {
        // Ignore listener setup failure outside Tauri runtime
      }
    };

    void subscribe();

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, []);

  useEffect(() => {
    if (!onEngineReady || !engineStatus) {
      return;
    }
    const readyState =
      engineStatus.state === 'ready' || engineStatus.state === 'auto_recovered';
    const readyModelId = engineStatus.model_id ?? selectedModelId;

    if (
      readyState &&
      readyModelId &&
      lastNotifiedReadyModelRef.current !== readyModelId
    ) {
      lastNotifiedReadyModelRef.current = readyModelId;
      onEngineReady(readyModelId);
    } else if (!readyState) {
      lastNotifiedReadyModelRef.current = null;
    }
  }, [engineStatus, onEngineReady, selectedModelId]);

  const handleSelectModel = useCallback(async (modelId: string) => {
    setSelectedModelId(modelId);
    setErrorMessage(null);
    if (!isTauriRuntime()) {
      return;
    }
    try {
      setLoadingRec(true);
      const updated = await getRecommendation(modelId);
      setRecommendation(updated);
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    } finally {
      setLoadingRec(false);
    }
  }, []);

  const handleStartSetup = useCallback(async () => {
    if (!selectedModelId) {
      return;
    }
    setIsBusy(true);
    setErrorMessage(null);
    try {
      const { preferCuda: resolvedPreferCuda, backend: activeBackend } =
        resolveBackendParams(embeddedBackendPref, hardware);

      const status = await setupEngineAndModel({
        modelId: selectedModelId,
        preferCuda: resolvedPreferCuda,
        backend: activeBackend,
        ngl: recommendation?.suggested_ngl,
      });
      if (status) {
        setEngineStatus(status);
      }
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    } finally {
      setIsBusy(false);
    }
  }, [embeddedBackendPref, hardware, recommendation?.suggested_ngl, selectedModelId]);

  const handlePause = useCallback(async () => {
    try {
      await pauseDownload(progress?.task_id);
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    }
  }, [progress?.task_id]);

  const handleResume = useCallback(async () => {
    setErrorMessage(null);
    try {
      await resumeDownload(progress?.task_id);
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    }
  }, [progress?.task_id]);

  const handleCancel = useCallback(async () => {
    try {
      await cancelDownload(progress?.task_id);
      setProgress(null);
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    }
  }, [progress?.task_id]);

  const handleStartEngine = useCallback(async () => {
    setIsBusy(true);
    setErrorMessage(null);
    try {
      const { preferCuda: resolvedPreferCuda, backend: activeBackend } =
        resolveBackendParams(embeddedBackendPref, hardware);
      const status = await startEngine({
        modelId: selectedModelId ?? undefined,
        preferCuda: resolvedPreferCuda,
        backend: activeBackend,
        ngl: recommendation?.suggested_ngl,
      });
      setEngineStatus(status);
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    } finally {
      setIsBusy(false);
    }
  }, [embeddedBackendPref, hardware, recommendation?.suggested_ngl, selectedModelId]);

  const handleStopEngine = useCallback(async () => {
    setIsBusy(true);
    setErrorMessage(null);
    try {
      const status = await stopEngine();
      if (status) {
        setEngineStatus(status);
      } else {
        setEngineStatus((prev) => ({
          ...(prev ?? {}),
          state: 'stopped',
        }));
      }
    } catch (err) {
      setErrorMessage(formatLocalAiError(err));
    } finally {
      setIsBusy(false);
    }
  }, []);

  const activeModel =
    recommendation?.all_models.find((m) => m.id === selectedModelId) ??
    recommendation?.recommended_model ??
    null;

  const isDownloadRunning =
    progress?.phase === 'downloading' ||
    progress?.phase === 'verifying' ||
    progress?.phase === 'extracting' ||
    progress?.phase === 'self_testing';

  return (
    <div
      className={`w-full text-studio-primary ${compact ? 'space-y-3' : 'space-y-5'}`}
    >
      {/* Workspace Header */}
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2
            className={`font-bold text-studio-primary ${
              compact ? 'text-base' : 'text-xl'
            }`}
          >
            {t('localAiTitle')}
          </h2>
          <p className={`${isAr ? 'arabic-text ' : ''}mt-0.5 text-xs text-studio-secondary`}>
            {t('localAiSubtitle')}
          </p>
        </div>

        <div className="flex items-center gap-2.5">
          <EngineStatusBadge status={engineStatus} compact={compact} />
          {onSwitchToCloud && (
            <button
              type="button"
              onClick={onSwitchToCloud}
              className="inline-flex items-center gap-1.5 rounded-lg border border-obsidian-border bg-obsidian-hover px-3 py-1.5 text-xs font-medium text-studio-primary transition-colors duration-150 hover:border-signal-cyan/50 hover:text-signal-cyan"
            >
              <Cloud className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t('localAiCloudModeBtn')}</span>
            </button>
          )}
        </div>
      </header>

      {/* Non-Tauri browser preview notice */}
      {previewUnavailable && (
        <div
          role="status"
          className="flex items-start gap-2.5 rounded-xl border border-signal-cyan/35 bg-signal-cyan/10 px-4 py-3 text-xs text-accent-primary"
        >
          <Info
            className="mt-0.5 h-4 w-4 shrink-0 text-signal-cyan"
            aria-hidden="true"
          />
          <p className={`${isAr ? 'arabic-text ' : ''}leading-relaxed`}>
            {isAr
              ? TAURI_UNAVAILABLE_AR
              : 'Desktop runtime is unavailable in browser preview mode. Launch the SubNova Studio app to enable the local AI engine.'}
          </p>
        </div>
      )}

      {/* Sub-navigation Tabs */}
      <div
        role="tablist"
        aria-label={isAr ? 'أقسام المحرك المحلي' : 'Local AI sections'}
        className="flex items-center gap-1 rounded-xl border border-obsidian-border bg-obsidian-canvas p-1"
      >
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'setup'}
          onClick={() => setActiveTab('setup')}
          className={`flex-1 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors ${
            activeTab === 'setup'
              ? 'bg-obsidian-hover text-brand-primary shadow-sm'
              : 'text-studio-secondary hover:text-studio-primary'
          }`}
        >
          {t('localAiTabSetup')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'models'}
          onClick={() => setActiveTab('models')}
          className={`flex-1 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors ${
            activeTab === 'models'
              ? 'bg-obsidian-hover text-brand-primary shadow-sm'
              : 'text-studio-secondary hover:text-studio-primary'
          }`}
        >
          {t('localAiTabModels')}
        </button>
      </div>

      {activeTab === 'models' ? (
        <ModelManagerPanel
          compact={compact}
          onModelActivated={(id) => {
            setSelectedModelId(id);
            onEngineReady?.(id);
          }}
        />
      ) : (
        <>
          {/* Main Content Layout */}
          <div
            className={
              compact
                ? 'space-y-3'
                : 'grid grid-cols-1 gap-4 lg:grid-cols-12'
            }
          >
            <div className={compact ? '' : 'lg:col-span-5'}>
              <HardwareSummaryCard
                hardware={hardware}
                loading={loadingHardware}
                preferCuda={preferCuda}
                onToggleCuda={setPreferCuda}
                onRefresh={() => void loadInitialState()}
                cudaToggleDisabled={isBusy || isDownloadRunning}
                compact={compact}
              />
            </div>

            <div className={compact ? '' : 'lg:col-span-7'}>
              <ModelRecommendationCard
                recommendation={recommendation}
                selectedModelId={selectedModelId}
                onSelectModel={(id) => void handleSelectModel(id)}
                onSwitchToCloud={onSwitchToCloud}
                loading={loadingRec}
                disabled={isBusy || isDownloadRunning}
                compact={compact}
              />
            </div>
          </div>

          {/* Unified Engine Setup & Lifecycle Control */}
          <EngineSetupProgress
            progress={progress}
            engineStatus={engineStatus}
            selectedModelName={activeModel?.display_name ?? null}
            canStartSetup={Boolean(selectedModelId) && !previewUnavailable}
            isBusy={isBusy}
            onStartSetup={() => void handleStartSetup()}
            onPause={() => void handlePause()}
            onResume={() => void handleResume()}
            onCancel={() => void handleCancel()}
            onStartEngine={() => void handleStartEngine()}
            onStopEngine={() => void handleStopEngine()}
            errorMessage={errorMessage}
            compact={compact}
          />
        </>
      )}
    </div>
  );
};
