import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Gauge,
  Globe,
  HardDrive,
  Info,
  Key,
  Loader2,
  Play,
  Server,
  Sparkles,
  X,
  XCircle,
  Zap,
} from 'lucide-react';
import { api } from '../../services/api';
import {
  ConnectionTestResult,
  HardwareProfile,
  RecommendedSetupMode,
  SystemHealth,
  TranslationConfig,
} from '../../core/types';
import type {
  CatalogModel,
  DownloadProgressEvent,
  EngineStatusEvent,
  HardwareCapabilities,
  ModelRecommendation,
} from '../../core/localAiTypes';
import {
  formatLocalAiError,
  getRecommendation,
  isTauriRuntime,
  onDownloadProgress,
  onEngineStatus,
  probeHardware,
  setupEngineAndModel,
} from '../local-ai/localAiIpc';
import {
  DEFAULT_PROVIDER_ENDPOINTS,
  resolveBackendParams,
  useSettingsStore,
} from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';
import {
  ONBOARDING_STORAGE_KEY,
  isOnboardingCompleted,
  markOnboardingCompleted,
} from '../../core/onboarding';

export { ONBOARDING_STORAGE_KEY, isOnboardingCompleted, markOnboardingCompleted };

interface Props {
  isOpen: boolean;
  onClose: () => void;
}

type ProviderId = TranslationConfig['provider'];
type SetupChoice = 'embedded' | 'external';

const LOCAL_PROVIDERS: { id: ProviderId; labelAr: string; labelEn: string }[] = [
  { id: 'ollama', labelAr: 'Ollama (محلي)', labelEn: 'Ollama (Local)' },
  { id: 'lmstudio', labelAr: 'LM Studio (محلي)', labelEn: 'LM Studio (Local)' },
];

const CLOUD_PROVIDERS: { id: ProviderId; label: string }[] = [
  { id: 'gemini', label: 'Google Gemini' },
  { id: 'openai', label: 'OpenAI' },
  { id: 'claude', label: 'Anthropic Claude' },
  { id: 'openrouter', label: 'OpenRouter' },
  { id: 'deepseek', label: 'DeepSeek' },
];

function formatGb(mb: number): string {
  if (!Number.isFinite(mb) || mb <= 0) return '0.0 GB';
  return `${(mb / 1024).toFixed(1)} GB`;
}

function formatBytesGb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0.0 GB';
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

function formatModelSpeed(
  model: CatalogModel,
  locale: 'ar' | 'en',
  measuredLabel: string,
  estimatedLabel: string
): {
  isMeasured: boolean;
  label: string;
  range: string;
} {
  if (
    model.is_speed_measured &&
    typeof model.measured_tok_s === 'number' &&
    Number.isFinite(model.measured_tok_s) &&
    model.measured_tok_s > 0
  ) {
    return {
      isMeasured: true,
      label: measuredLabel,
      range: `~${Math.round(model.measured_tok_s)} tok/s`,
    };
  }
  const min = model.estimated_tok_s_min;
  const max = model.estimated_tok_s_max;
  let range = model.estimated_tok_s_hint || '--';
  if (
    typeof min === 'number' &&
    typeof max === 'number' &&
    Number.isFinite(min) &&
    Number.isFinite(max) &&
    min > 0 &&
    max > 0
  ) {
    const low = Math.round(Math.min(min, max));
    const high = Math.round(Math.max(min, max));
    range = low === high ? `${low} tok/s` : `${low}–${high} tok/s`;
  }
  const tierLabel =
    locale === 'en' && model.speed_tier_en
      ? model.speed_tier_en
      : model.speed_tier_ar || estimatedLabel;
  return {
    isMeasured: false,
    label: tierLabel,
    range,
  };
}

function isValidHttpUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw);
    return (parsed.protocol === 'http:' || parsed.protocol === 'https:') && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

export const OnboardingWizardModal: React.FC<Props> = ({ isOpen, onClose }) => {
  const { locale, dir, t, toggleLocale } = useI18nStore();
  const isAr = locale === 'ar';
  const arTextClass = isAr ? 'arabic-text' : '';
  const {
    config,
    endpoints,
    setProvider,
    setModel,
    setEndpointUrl,
    setApiKey,
    setAvailableModels,
    setAvailableModelDetails,
  } = useSettingsStore();

  const [step, setStep] = useState<0 | 1 | 2>(0);
  const [loadingProbe, setLoadingProbe] = useState(false);
  const [hardware, setHardware] = useState<HardwareProfile | null>(null);
  const [health, setHealth] = useState<SystemHealth | null>(null);
  const [localHw, setLocalHw] = useState<HardwareCapabilities | null>(null);
  const [localRec, setLocalRec] = useState<ModelRecommendation | null>(null);

  const [setupChoice, setSetupChoice] = useState<SetupChoice>('embedded');
  const [selectedMode, setSelectedMode] = useState<RecommendedSetupMode>('cloud_byok');
  const [selectedProvider, setSelectedProvider] = useState<ProviderId>(
    config.provider === 'embedded' ? 'ollama' : config.provider || 'ollama'
  );
  const [endpointInput, setEndpointInput] = useState<string>(
    endpoints[config.provider] || DEFAULT_PROVIDER_ENDPOINTS[config.provider] || ''
  );
  const [apiKeyInput, setApiKeyInput] = useState<string>('');
  const [isTesting, setIsTesting] = useState(false);
  const [testResult, setTestResult] = useState<ConnectionTestResult | null>(null);
  const [endpointError, setEndpointError] = useState<string | null>(null);

  // Embedded 1-click setup state
  const [isSettingUpEmbedded, setIsSettingUpEmbedded] = useState(false);
  const [embeddedProgress, setEmbeddedProgress] = useState<DownloadProgressEvent | null>(null);
  const [embeddedStatus, setEmbeddedStatus] = useState<EngineStatusEvent | null>(null);
  const [embeddedError, setEmbeddedError] = useState<string | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    setStep(0);
    setTestResult(null);
    setEndpointError(null);
    setEmbeddedError(null);
    setEmbeddedProgress(null);
    setEmbeddedStatus(null);
    setIsSettingUpEmbedded(false);
    setLoadingProbe(true);

    const tauri = isTauriRuntime();
    Promise.all([
      api.getHardwareProfile().catch(() => null),
      api.getHealth().catch(() => null),
      tauri ? probeHardware().catch(() => null) : Promise.resolve(null),
      tauri ? getRecommendation(null).catch(() => null) : Promise.resolve(null),
    ]).then(([hw, hlth, lHw, lRec]) => {
      if (cancelled) return;
      setHardware(hw);
      setHealth(hlth);
      setLocalHw(lHw);
      setLocalRec(lRec);

      const canRecommendEmbedded = Boolean(
        lRec &&
          lRec.recommended_model &&
          lRec.tier !== 'tier0_cloud_recommended' &&
          !lRec.recommend_cloud_fallback
      );
      setSetupChoice(canRecommendEmbedded ? 'embedded' : 'external');

      if (hw) {
        setSelectedMode(hw.recommended_mode);
        const defaultProv =
          hw.recommended_mode === 'local_gpu'
            ? hw.lmstudio_reachable && !hw.ollama_reachable
              ? 'lmstudio'
              : 'ollama'
            : 'gemini';
        setSelectedProvider(defaultProv);
        setEndpointInput(
          endpoints[defaultProv] || DEFAULT_PROVIDER_ENDPOINTS[defaultProv] || ''
        );
      }
      setLoadingProbe(false);
    });

    return () => {
      cancelled = true;
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen || !isTauriRuntime()) return;
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const subscribe = async () => {
      try {
        const unProg = await onDownloadProgress((payload) => {
          if (!disposed) {
            setEmbeddedProgress(payload);
            if (payload.error) setEmbeddedError(payload.error);
          }
        });
        const unStat = await onEngineStatus((payload) => {
          if (!disposed) {
            setEmbeddedStatus(payload);
          }
        });
        if (disposed) {
          unProg();
          unStat();
          return;
        }
        unlisteners.push(unProg, unStat);
      } catch {
        // Ignore outside Tauri
      }
    };

    void subscribe();
    return () => {
      disposed = true;
      for (const fn of unlisteners) fn();
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isSettingUpEmbedded) {
        markOnboardingCompleted();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, isSettingUpEmbedded, onClose]);

  if (!isOpen) return null;

  const recommendedModel: CatalogModel | null =
    localRec?.recommended_model ?? localRec?.all_models?.[0] ?? null;
  const isTier0Cloud = Boolean(
    localRec &&
      (localRec.tier === 'tier0_cloud_recommended' || localRec.recommend_cloud_fallback)
  );
  const isLocalProvider = selectedProvider === 'ollama' || selectedProvider === 'lmstudio';

  const validateLocalEndpoint = (): boolean => {
    if (setupChoice !== 'external' || !isLocalProvider) {
      setEndpointError(null);
      return true;
    }
    const trimmed = endpointInput.trim();
    if (!trimmed || !isValidHttpUrl(trimmed)) {
      setEndpointError(
        isAr
          ? 'يرجى إدخال رابط خادم محلي صالح يبدأ بـ http:// أو https://'
          : 'Please enter a valid server URL starting with http:// or https://'
      );
      return false;
    }
    if (
      testResult &&
      !testResult.connected &&
      /invalid|malformed|url/i.test(testResult.diagnostic_code || '')
    ) {
      setEndpointError(
        (isAr ? testResult.message_ar : testResult.message_en) ||
          (isAr ? 'رابط الخادم المحلي غير صالح.' : 'Invalid local server endpoint URL.')
      );
      return false;
    }
    setEndpointError(null);
    return true;
  };

  const handleModeChange = (mode: RecommendedSetupMode) => {
    setSelectedMode(mode);
    setTestResult(null);
    setEndpointError(null);
    const nextProv: ProviderId =
      mode === 'local_gpu'
        ? hardware?.lmstudio_reachable && !hardware?.ollama_reachable
          ? 'lmstudio'
          : 'ollama'
        : 'gemini';
    setSelectedProvider(nextProv);
    setEndpointInput(endpoints[nextProv] || DEFAULT_PROVIDER_ENDPOINTS[nextProv] || '');
    setApiKeyInput('');
  };

  const handleProviderChange = (prov: ProviderId) => {
    setSelectedProvider(prov);
    setTestResult(null);
    setEndpointError(null);
    setEndpointInput(endpoints[prov] || DEFAULT_PROVIDER_ENDPOINTS[prov] || '');
  };

  const handleNext = () => {
    if (step === 1 && !validateLocalEndpoint()) return;
    setStep((s) => (s < 2 ? ((s + 1) as 0 | 1 | 2) : s));
  };

  const handleTestConnection = async () => {
    if (isLocalProvider && !validateLocalEndpoint()) return;
    setIsTesting(true);
    setTestResult(null);
    const trimmedEndpoint = endpointInput.trim();
    const trimmedKey = apiKeyInput.trim();
    try {
      if (trimmedKey) {
        await api.saveProviderKey(selectedProvider, trimmedKey);
        setProvider(selectedProvider);
        setApiKey(trimmedKey);
      }
      const res = await api.testConnection(
        selectedProvider,
        trimmedEndpoint || undefined,
        trimmedKey || undefined
      );
      setTestResult(res);
      if (res.available_models && res.available_models.length > 0) {
        setAvailableModels(res.available_models);
      }
      if (res.model_details) {
        setAvailableModelDetails(res.model_details);
      }
    } catch (e: unknown) {
      const msg =
        e instanceof Error
          ? e.message
          : isAr
            ? 'فشل الاتصال'
            : 'Connection failed';
      setTestResult({
        connected: false,
        diagnostic_code: 'unknown_error',
        message_en: msg,
        message_ar: msg,
        latency_ms: 0,
        error: msg,
        auth_required: false,
        available_models: [],
        model_details: [],
        models_count: 0,
      });
    } finally {
      setIsTesting(false);
    }
  };

  const handleOneClickEmbeddedSetup = async () => {
    if (!recommendedModel || isSettingUpEmbedded) return;
    setSetupChoice('embedded');
    setEndpointError(null);
    setIsSettingUpEmbedded(true);
    setEmbeddedError(null);

    const store = useSettingsStore.getState();
    store.setProvider('embedded');
    store.setModel(recommendedModel.id);
    if (!store.availableModels.includes(recommendedModel.id)) {
      store.setAvailableModels([...store.availableModels, recommendedModel.id]);
    }

    try {
      const { backend, preferCuda } = resolveBackendParams(store.embeddedBackendPref, localHw);
      const status = await setupEngineAndModel({
        modelId: recommendedModel.id,
        backend,
        preferCuda,
        ngl: localRec?.suggested_ngl,
      });
      if (status) {
        setEmbeddedStatus(status);
      }
      markOnboardingCompleted();
      useToastStore
        .getState()
        .addToast(
          'success',
          isAr
            ? 'تم تجهيز المحرك المدمج وتشغيل النموذج بنجاح'
            : 'Embedded engine prepared and model started successfully'
        );
      window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
      setStep(2);
    } catch (err) {
      setEmbeddedError(formatLocalAiError(err));
    } finally {
      setIsSettingUpEmbedded(false);
    }
  };

  const handleFinish = async () => {
    if (setupChoice === 'embedded') {
      setProvider('embedded');
      if (recommendedModel) {
        setModel(recommendedModel.id);
        const curModels = useSettingsStore.getState().availableModels;
        if (!curModels.includes(recommendedModel.id)) {
          setAvailableModels([...curModels, recommendedModel.id]);
        }
      }
    } else {
      if (isLocalProvider && !validateLocalEndpoint()) {
        setStep(1);
        return;
      }
      const trimmedEndpoint = endpointInput.trim();
      const trimmedKey = apiKeyInput.trim();
      setProvider(selectedProvider);
      if (trimmedEndpoint) {
        setEndpointUrl(trimmedEndpoint);
      }
      if (trimmedKey) {
        try {
          await api.saveProviderKey(selectedProvider, trimmedKey);
          setApiKey(trimmedKey);
        } catch {}
      }
    }
    markOnboardingCompleted();
    useToastStore.getState().addToast('success', t('onbSavedToast'));
    window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
    onClose();
  };

  const handleSkip = () => {
    if (isSettingUpEmbedded) return;
    markOnboardingCompleted();
    onClose();
  };

  const missingFfmpeg = health && (!health.ffmpeg.available || !health.ffprobe.available);
  const ffmpegHint =
    locale === 'ar'
      ? health?.ffmpeg.action_hint_ar ||
        health?.ffprobe.action_hint_ar ||
        t('onboardingFfmpegNoticeFallback')
      : health?.ffmpeg.action_hint_en ||
        health?.ffprobe.action_hint_en ||
        t('onboardingFfmpegNoticeFallback');

  const steps = [
    t('onboardingStepHardware'),
    t('onboardingStepProvider'),
    t('onboardingStepReady'),
  ];

  const primaryGpuName =
    localHw?.primary_gpu?.name || hardware?.gpus?.[0]?.name || null;
  const primaryGpuVramMb =
    localHw?.primary_gpu?.dedicated_vram_mb || hardware?.gpus?.[0]?.vram_mb || 0;
  const speedInfo = recommendedModel
    ? formatModelSpeed(
        recommendedModel,
        locale,
        t('localAiSpeedMeasured'),
        t('localAiSpeedEstimated')
      )
    : null;
  const recQualityLabel = localRec
    ? locale === 'en' && localRec.quality_label_en
      ? localRec.quality_label_en
      : localRec.quality_label_ar
    : '';
  const recVerdict = localRec
    ? locale === 'en' && localRec.verdict_en
      ? localRec.verdict_en
      : localRec.verdict_ar
    : '';
  const selectedQualityLabel = recommendedModel
    ? locale === 'en'
      ? localRec?.quality_label_en ||
        recommendedModel.quality_label_en ||
        localRec?.quality_label_ar ||
        recommendedModel.quality_label_ar
      : localRec?.quality_label_ar || recommendedModel.quality_label_ar
    : '';
  const progressLabel = embeddedProgress
    ? isAr
      ? embeddedProgress.item_label_ar
      : embeddedProgress.phase === 'verifying'
        ? 'Verifying...'
        : embeddedProgress.phase === 'extracting'
          ? 'Extracting...'
          : embeddedProgress.phase === 'self_testing'
            ? 'Self-testing...'
            : embeddedProgress.item_id || 'Downloading...'
    : '';

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-3 sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="onboarding-wizard-title"
    >
      <div className="w-[95vw] max-w-3xl max-h-[90vh] flex flex-col bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl overflow-hidden text-studio-primary">
        {/* Header */}
        <div className="flex items-start justify-between gap-3 px-5 py-4 border-b border-obsidian-border shrink-0">
          <div className="min-w-0">
            <h2
              id="onboarding-wizard-title"
              className="text-base font-semibold text-studio-primary tracking-tight"
            >
              {t('onboardingTitle')}
            </h2>
            <p className="text-xs text-studio-secondary mt-0.5">{t('onboardingSubtitle')}</p>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={toggleLocale}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md border border-obsidian-border bg-obsidian-canvas hover:bg-obsidian-hover text-xs text-studio-secondary transition-colors"
            >
              <Globe className="w-3.5 h-3.5 text-brand-primary" />
              <span>{t('switchLang')}</span>
            </button>
            <button
              type="button"
              onClick={handleSkip}
              disabled={isSettingUpEmbedded}
              aria-label={t('closeBtn')}
              className="p-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover transition-colors disabled:opacity-50"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Stepper */}
        <div className="grid grid-cols-3 border-b border-obsidian-border bg-obsidian-canvas/60 text-xs shrink-0">
          {steps.map((label, idx) => {
            const active = idx === step;
            const done = idx < step;
            return (
              <button
                key={label}
                type="button"
                disabled={isSettingUpEmbedded}
                onClick={() => setStep(idx as 0 | 1 | 2)}
                className={`py-2.5 px-3 flex items-center justify-center gap-1.5 border-b-2 transition-colors ${
                  active
                    ? 'border-brand-primary text-studio-primary font-semibold'
                    : done
                    ? 'border-emerald-500/70 text-emerald-300'
                    : 'border-transparent text-studio-muted hover:text-studio-secondary'
                }`}
              >
                <span className="tabular-nums text-[11px]">{idx + 1}.</span>
                <span className="truncate">{label}</span>
              </button>
            );
          })}
        </div>

        {/* Body */}
        <div className="flex-1 min-h-0 overflow-y-auto px-5 py-4 space-y-4 text-xs">
          {step === 0 && (
            <div className="space-y-4">
              {loadingProbe ? (
                <div className="py-10 flex flex-col items-center justify-center gap-2 text-studio-secondary">
                  <Loader2 className="w-5 h-5 animate-spin text-brand-primary" />
                  <span>{t('onbInspectingHardware')}</span>
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="p-3.5 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-1">
                      <div className="flex items-center gap-1.5 text-studio-secondary">
                        <HardDrive className="w-3.5 h-3.5 text-brand-primary shrink-0" />
                        <span>{t('onboardingRamLabel')}</span>
                      </div>
                      <div className="text-sm font-semibold text-studio-primary ltr-isolated tabular-nums">
                        {localHw
                          ? formatGb(localHw.total_ram_mb)
                          : hardware
                            ? formatGb(hardware.total_ram_mb)
                            : '--'}
                      </div>
                      {(localHw || hardware) && (
                        <div className="text-[11px] text-studio-secondary tabular-nums">
                          {t('onbAvailableRam', {
                            size: formatGb(
                              localHw?.available_ram_mb ?? hardware?.available_ram_mb ?? 0
                            ),
                          })}
                        </div>
                      )}
                    </div>

                    <div className="p-3.5 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-1 min-w-0">
                      <div className="flex items-center gap-1.5 text-studio-secondary">
                        <Cpu className="w-3.5 h-3.5 text-brand-primary shrink-0" />
                        <span>{t('onboardingGpuLabel')}</span>
                      </div>
                      {primaryGpuName ? (
                        <div className="space-y-0.5">
                          <div
                            className="text-studio-primary font-medium truncate ltr-isolated"
                            title={primaryGpuName}
                          >
                            {primaryGpuName}
                          </div>
                          {primaryGpuVramMb > 0 && (
                            <div className="text-[11px] text-signal-cyan ltr-isolated tabular-nums font-medium">
                              VRAM: {formatGb(primaryGpuVramMb)}
                            </div>
                          )}
                        </div>
                      ) : (
                        <div className="text-studio-secondary">{t('onboardingNoGpu')}</div>
                      )}
                    </div>
                  </div>

                  {/* Embedded Local AI Recommendation Summary when available */}
                  {localRec && (
                    <div
                      className="p-4 rounded-lg bg-obsidian-canvas border border-brand-primary/35 space-y-2"
                    >
                      <div className="flex items-center justify-between gap-2 flex-wrap">
                        <span className="flex items-center gap-1.5 text-studio-primary font-semibold">
                          <Sparkles className="w-4 h-4 text-brand-primary shrink-0" />
                          <span>
                            {isAr
                              ? 'تقييم المحرك المدمج لجهازك'
                              : 'Embedded Engine Assessment'}
                          </span>
                        </span>
                        <span className="rounded-md border border-brand-primary/40 bg-brand-primary/15 px-2 py-0.5 text-[11px] font-semibold text-brand-primary">
                          {recQualityLabel}
                        </span>
                      </div>
                      <p className={`text-studio-secondary leading-relaxed ${arTextClass}`}>
                        {recVerdict}
                      </p>
                      {recommendedModel && (
                        <div className="flex flex-wrap items-center gap-x-4 gap-y-1 pt-1 text-[11px] text-studio-secondary">
                          <span>
                            {isAr ? 'النموذج المرشح:' : 'Recommended model:'}{' '}
                            <span className="ltr-isolated font-semibold text-studio-primary">
                              {recommendedModel.display_name}
                            </span>
                          </span>
                          <span className="ltr-isolated tabular-nums text-studio-secondary">
                            {formatBytesGb(recommendedModel.size_bytes)}
                          </span>
                        </div>
                      )}
                    </div>
                  )}

                  {/* Legacy Recommendation Banner (fallback when browser preview) */}
                  {!localRec && hardware && (
                    <div className="p-3.5 rounded-lg bg-indigo-950/35 border border-indigo-500/40 space-y-1.5">
                      <div className="flex items-center justify-between gap-2 flex-wrap">
                        <span className="text-studio-secondary font-medium">
                          {t('onboardingRecommendedLabel')}
                        </span>
                        <span className="text-indigo-300 font-semibold">
                          {hardware.recommended_mode === 'local_gpu'
                            ? t('onboardingModeLocal')
                            : t('onboardingModeCloud')}
                        </span>
                      </div>
                      <p className="text-studio-secondary leading-relaxed">
                        {locale === 'ar'
                          ? hardware.recommendation_reason_ar
                          : hardware.recommendation_reason_en}
                      </p>
                    </div>
                  )}

                  {/* Non-blocking FFmpeg/FFprobe Notice */}
                  {missingFfmpeg && (
                    <div className="p-3 rounded-lg bg-amber-950/35 border border-amber-500/35 flex items-start gap-2.5 text-status-warning">
                      <Info className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                      <div className="space-y-1 min-w-0">
                        <div className="font-semibold">{t('onboardingFfmpegNoticeTitle')}</div>
                        <p className="text-[11px] text-status-warning/90 leading-relaxed break-words">
                          {ffmpegHint}
                        </p>
                      </div>
                    </div>
                  )}
                </>
              )}
            </div>
          )}

          {step === 1 && (
            <div className="space-y-4">
              {/* Two Choice Cards */}
              <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
                {/* Card 1: Embedded Engine */}
                <div
                  role="button"
                  tabIndex={0}
                  onClick={() => {
                    setSetupChoice('embedded');
                    setEndpointError(null);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      setSetupChoice('embedded');
                      setEndpointError(null);
                    }
                  }}
                  className={`flex flex-col justify-between gap-3 rounded-xl border p-4 text-start transition-colors cursor-pointer ${
                    setupChoice === 'embedded'
                      ? 'border-brand-primary bg-obsidian-canvas ring-1 ring-brand-primary/40'
                      : 'border-obsidian-border bg-obsidian-canvas/60 hover:border-obsidian-subtle'
                  }`}
                >
                  <div className="space-y-2.5">
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-brand-primary/15 text-brand-primary">
                          <Zap className="h-4 w-4" aria-hidden="true" />
                        </div>
                        <h3 className={`text-sm font-bold text-studio-primary ${arTextClass}`}>
                          {isAr
                            ? 'المحرك المدمج (موصى به — جاهز بضغطة زر)'
                            : 'Embedded Engine (Recommended — 1-Click Setup)'}
                        </h3>
                      </div>
                    </div>

                    <p className={`text-xs text-studio-secondary leading-relaxed ${arTextClass}`}>
                      {isAr
                        ? 'يعمل مباشرة داخل التطبيق دون الحاجة لتثبيت برامج خارجية أو مفاتيح API.'
                        : 'Runs directly inside the app with no external software or API keys required.'}
                    </p>

                    {/* Hardware & Recommended Model Details */}
                    <div className="space-y-1.5 rounded-lg border border-obsidian-border bg-obsidian-card/80 p-3 text-xs">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-studio-secondary">
                          {isAr ? 'البطاقة الرسومية:' : 'GPU:'}
                        </span>
                        <span className="ltr-isolated truncate font-medium text-studio-primary max-w-[190px]">
                          {primaryGpuName
                            ? primaryGpuVramMb > 0
                              ? `${primaryGpuName} (${formatGb(primaryGpuVramMb)})`
                              : primaryGpuName
                            : isAr
                              ? 'المعالج فقط (CPU)'
                              : 'CPU only'}
                        </span>
                      </div>

                      {recommendedModel ? (
                        <>
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-studio-secondary">
                              {isAr ? 'النموذج المختار:' : 'Selected model:'}
                            </span>
                            <span className="ltr-isolated font-semibold text-studio-primary truncate">
                              {recommendedModel.display_name}
                            </span>
                          </div>
                          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                            <span className="rounded border border-signal-cyan/40 bg-signal-cyan/15 px-2 py-0.5 text-[11px] font-semibold text-signal-cyan">
                              {selectedQualityLabel}
                            </span>
                            {speedInfo && (
                              <span
                                className={`inline-flex items-center gap-1 text-[11px] font-medium ${
                                  speedInfo.isMeasured
                                    ? 'text-signal-emerald'
                                    : 'text-studio-secondary'
                                }`}
                              >
                                <Gauge className="h-3 w-3 shrink-0" aria-hidden="true" />
                                <span>{speedInfo.label}</span>
                                <span className="ltr-isolated tabular-nums font-semibold">
                                  {speedInfo.range}
                                </span>
                                {!speedInfo.isMeasured && (
                                  <span className="text-studio-secondary">
                                    ({t('localAiSpeedEstimated')})
                                  </span>
                                )}
                              </span>
                            )}
                          </div>
                        </>
                      ) : (
                        <div className={`text-studio-secondary ${arTextClass}`}>
                          {isTauriRuntime()
                            ? isAr
                              ? 'سيتم اختيار النموذج الأنسب من الإعدادات.'
                              : 'The best-fit model will be selected from Settings.'
                            : isAr
                              ? 'متاح داخل تطبيق سطح المكتب SubNova Studio.'
                              : 'Available in the SubNova Studio desktop app.'}
                        </div>
                      )}
                    </div>

                    {isTier0Cloud && (
                      <div className="flex items-start gap-2 rounded-lg border border-amber-500/40 bg-amber-950/30 p-2.5 text-[11px] text-status-warning">
                        <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5 text-amber-400" />
                        <span className={arTextClass}>
                          {isAr
                            ? 'موارد جهازك محدودة للتشغيل المحلي؛ نوصي باختيار المزوّد السحابي لسرعة وجودة أعلى.'
                            : 'Your hardware is limited for local inference; we recommend a cloud provider for better speed and quality.'}
                        </span>
                      </div>
                    )}
                  </div>

                  {/* Direct 1-click setup CTA */}
                  {recommendedModel && isTauriRuntime() && (
                    <div className="space-y-2 pt-1">
                      <button
                        type="button"
                        disabled={isSettingUpEmbedded}
                        onClick={(e) => {
                          e.stopPropagation();
                          void handleOneClickEmbeddedSetup();
                        }}
                        className="w-full inline-flex items-center justify-center gap-2 rounded-lg bg-brand-primary px-3.5 py-2 text-xs font-bold text-obsidian-canvas transition-colors hover:bg-brand-hover disabled:opacity-60"
                      >
                        {isSettingUpEmbedded ? (
                          <>
                            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                            <span>
                              {isAr
                                ? 'جاري تجهيز المحرك وتنزيل النموذج...'
                                : 'Setting up engine and downloading model...'}
                            </span>
                          </>
                        ) : (
                          <>
                            <Play className="h-3.5 w-3.5" aria-hidden="true" />
                            <span>
                              {isAr
                                ? 'تجهيز وتشغيل المحرك الآن'
                                : 'Setup & Start Engine Now'}
                            </span>
                          </>
                        )}
                      </button>

                      {embeddedProgress && isSettingUpEmbedded && (
                        <div className="space-y-1 rounded-lg border border-obsidian-border bg-obsidian-card p-2.5">
                          <div className="flex items-center justify-between text-[11px] text-studio-secondary">
                            <span className="truncate">{progressLabel}</span>
                            <span className="ltr-isolated tabular-nums font-semibold text-brand-primary">
                              {Math.round(embeddedProgress.percent)}%
                            </span>
                          </div>
                          <div className="h-1.5 w-full overflow-hidden rounded-full bg-obsidian-hover">
                            <div
                              className="h-full bg-brand-primary transition-all duration-200"
                              style={{ width: `${Math.min(100, Math.max(0, embeddedProgress.percent))}%` }}
                            />
                          </div>
                        </div>
                      )}

                      {embeddedError && (
                        <div
                          role="alert"
                          className={`rounded-lg border border-signal-rose/40 bg-signal-rose/10 p-2 text-[11px] text-status-danger ${arTextClass}`}
                        >
                          {embeddedError}
                        </div>
                      )}
                    </div>
                  )}
                </div>

                {/* Card 2: External or Cloud Provider */}
                <div
                  role="button"
                  tabIndex={0}
                  onClick={() => setSetupChoice('external')}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      setSetupChoice('external');
                    }
                  }}
                  className={`flex flex-col justify-between gap-3 rounded-xl border p-4 text-start transition-colors cursor-pointer ${
                    setupChoice === 'external'
                      ? 'border-signal-cyan bg-obsidian-canvas ring-1 ring-signal-cyan/40'
                      : 'border-obsidian-border bg-obsidian-canvas/60 hover:border-obsidian-subtle'
                  }`}
                >
                  <div className="space-y-2.5">
                    <div className="flex items-center gap-2">
                      <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-signal-cyan/15 text-signal-cyan">
                        <Server className="h-4 w-4" aria-hidden="true" />
                      </div>
                      <h3 className={`text-sm font-bold text-studio-primary ${arTextClass}`}>
                        {isAr
                          ? 'مزوّد خارجي أو كلاود (LM Studio / Ollama / Gemini)'
                          : 'External or Cloud Provider (LM Studio / Ollama / Gemini)'}
                      </h3>
                    </div>

                    <p className={`text-xs text-studio-secondary leading-relaxed ${arTextClass}`}>
                      {isAr
                        ? 'مسار مباشر للمستخدمين المتقدمين أو الأجهزة ذات الذاكرة المحدودة للربط مع خادم محلي جاهز أو واجهات السحابة.'
                        : 'Direct path for advanced users or memory-constrained PCs to connect to an external local server or cloud APIs.'}
                    </p>

                    <div className="space-y-1.5 rounded-lg border border-obsidian-border bg-obsidian-card/80 p-3 text-[11px] text-studio-secondary">
                      <div className="flex items-center justify-between">
                        <span className="ltr-isolated">Ollama</span>
                        <span
                          className={
                            hardware?.ollama_reachable ? 'text-signal-emerald font-semibold' : 'text-studio-muted'
                          }
                        >
                          {hardware?.ollama_reachable
                            ? t('onbServiceOnline')
                            : t('onbServiceOffline')}
                        </span>
                      </div>
                      <div className="flex items-center justify-between">
                        <span className="ltr-isolated">LM Studio</span>
                        <span
                          className={
                            hardware?.lmstudio_reachable ? 'text-signal-emerald font-semibold' : 'text-studio-muted'
                          }
                        >
                          {hardware?.lmstudio_reachable
                            ? t('onbServiceOnline')
                            : t('onbServiceOffline')}
                        </span>
                      </div>
                      <div className="flex items-center justify-between">
                        <span>{isAr ? 'واجهات السحابة' : 'Cloud APIs'}</span>
                        <span className="ltr-isolated text-signal-cyan">Gemini / OpenAI / Claude</span>
                      </div>
                    </div>
                  </div>

                  <div className="text-[11px] font-semibold text-signal-cyan">
                    {setupChoice === 'external'
                      ? isAr
                        ? 'تم الاختيار — أكمل الإعدادات بالأسفل'
                        : 'Selected — complete setup below'
                      : isAr
                        ? 'اضغط لاختيار مزوّد خارجي أو سحابي'
                        : 'Click to choose an external or cloud provider'}
                  </div>
                </div>
              </div>

              {/* External / Cloud Configuration Flow */}
              {setupChoice === 'external' && (
                <div className="space-y-4 rounded-xl border border-obsidian-border bg-obsidian-canvas/70 p-4">
                  {/* Segmented Mode Control */}
                  <div
                    role="tablist"
                    aria-label={t('onboardingStepProvider')}
                    className="grid grid-cols-2 p-1 rounded-lg bg-obsidian-card border border-obsidian-border gap-1"
                  >
                    <button
                      type="button"
                      role="tab"
                      aria-selected={selectedMode === 'local_gpu'}
                      onClick={() => handleModeChange('local_gpu')}
                      className={`py-2 px-3 rounded-md font-medium transition-colors ${
                        selectedMode === 'local_gpu'
                          ? 'bg-indigo-600 text-white'
                          : 'text-studio-secondary hover:text-studio-primary'
                      }`}
                    >
                      {t('onboardingModeLocal')}
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={selectedMode === 'cloud_byok'}
                      onClick={() => handleModeChange('cloud_byok')}
                      className={`py-2 px-3 rounded-md font-medium transition-colors ${
                        selectedMode === 'cloud_byok'
                          ? 'bg-indigo-600 text-white'
                          : 'text-studio-secondary hover:text-studio-primary'
                      }`}
                    >
                      {t('onboardingModeCloud')}
                    </button>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    {/* Provider Selector */}
                    <div className="space-y-1.5">
                      <label className="block text-studio-secondary font-medium">
                        {t('onbSelectProvider')}
                      </label>
                      <select
                        value={selectedProvider}
                        onChange={(e) => handleProviderChange(e.target.value as ProviderId)}
                        className="w-full px-3 py-2 rounded-md bg-obsidian-card border border-obsidian-border text-studio-primary outline-none focus:border-brand-primary"
                      >
                        {(selectedMode === 'local_gpu' ? LOCAL_PROVIDERS : CLOUD_PROVIDERS).map(
                          (p) => (
                            <option key={p.id} value={p.id}>
                              {'label' in p ? p.label : isAr ? p.labelAr : p.labelEn}
                            </option>
                          )
                        )}
                      </select>
                    </div>

                    {/* Endpoint or API Key */}
                    {isLocalProvider ? (
                      <div className="space-y-1.5">
                        <label className="flex items-center gap-1.5 text-studio-secondary font-medium">
                          <Server className="w-3.5 h-3.5 text-brand-primary" />
                          <span>{t('onbLocalEndpoint')}</span>
                        </label>
                        <input
                          type="text"
                          dir="ltr"
                          value={endpointInput}
                          onChange={(e) => {
                            setEndpointInput(e.target.value);
                            setEndpointError(null);
                            if (testResult && !testResult.connected) {
                              setTestResult(null);
                            }
                          }}
                          placeholder={
                            DEFAULT_PROVIDER_ENDPOINTS[selectedProvider] ||
                            'http://127.0.0.1:11434'
                          }
                          aria-invalid={Boolean(endpointError)}
                          className={`w-full px-3 py-2 rounded-md bg-obsidian-card border text-studio-primary outline-none font-mono ${
                            endpointError
                              ? 'border-rose-500 focus:border-rose-400'
                              : 'border-obsidian-border focus:border-brand-primary'
                          }`}
                        />
                        {endpointError && (
                          <p role="alert" className="text-[11px] text-rose-400">
                            {endpointError}
                          </p>
                        )}
                      </div>
                    ) : (
                      <div className="space-y-1.5">
                        <label className="flex items-center gap-1.5 text-studio-secondary font-medium">
                          <Key className="w-3.5 h-3.5 text-brand-primary" />
                          <span>{t('onbApiKeyLabel')}</span>
                        </label>
                        <input
                          type="password"
                          dir="ltr"
                          value={apiKeyInput}
                          onChange={(e) => setApiKeyInput(e.target.value)}
                          placeholder="sk-... / AIza..."
                          className="w-full px-3 py-2 rounded-md bg-obsidian-card border border-obsidian-border text-studio-primary outline-none focus:border-brand-primary font-mono"
                        />
                      </div>
                    )}
                  </div>

                  {/* Test Connection */}
                  <div className="space-y-2 pt-1">
                    <button
                      type="button"
                      onClick={handleTestConnection}
                      disabled={isTesting}
                      className="w-full py-2 px-3 rounded-md bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary font-medium flex items-center justify-center gap-2 transition-colors disabled:opacity-50"
                    >
                      {isTesting && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                      <span>{isTesting ? t('onboardingTesting') : t('onboardingTestConn')}</span>
                    </button>

                    {testResult && (
                      <div
                        className={`p-3 rounded-lg border flex items-start gap-2.5 ${
                          testResult.connected
                            ? 'bg-emerald-950/50 border-emerald-700/50 text-status-success'
                            : 'bg-rose-950/50 border-rose-700/50 text-status-danger'
                        }`}
                      >
                        {testResult.connected ? (
                          <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
                        ) : (
                          <XCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
                        )}
                        <div className="space-y-0.5 min-w-0">
                          <div className="font-medium break-words">
                            {locale === 'ar' ? testResult.message_ar : testResult.message_en}
                          </div>
                          <div className="text-[11px] opacity-80 tabular-nums">
                            {testResult.connected
                              ? t('onbModelsDetected', {
                                  count: testResult.models_count,
                                  ms: testResult.latency_ms,
                                })
                              : `${testResult.diagnostic_code} (${testResult.latency_ms} ms)`}
                          </div>
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}

          {step === 2 && (
            <div className="py-4 space-y-4">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-lg bg-emerald-950/60 border border-emerald-700/50 flex items-center justify-center text-emerald-400 shrink-0">
                  <Sparkles className="w-5 h-5" />
                </div>
                <div>
                  <h3 className="text-sm font-semibold text-studio-primary">
                    {t('onboardingReadyTitle')}
                  </h3>
                  <p className="text-xs text-studio-secondary mt-0.5">{t('onboardingReadyDesc')}</p>
                </div>
              </div>

              <div className="p-3.5 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-studio-secondary">{t('onboardingRecommendedLabel')}</span>
                  <span className="text-studio-primary font-medium">
                    {setupChoice === 'embedded'
                      ? isAr
                        ? 'المحرك المدمج (SubNova Embedded)'
                        : 'SubNova Embedded Engine'
                      : selectedMode === 'local_gpu'
                        ? t('onboardingModeLocal')
                        : t('onboardingModeCloud')}
                  </span>
                </div>
                <div className="flex items-center justify-between gap-2">
                  <span className="text-studio-secondary">{t('onboardingStepProvider')}</span>
                  <span className="text-brand-primary font-mono font-semibold uppercase ltr-isolated">
                    {setupChoice === 'embedded' ? 'EMBEDDED' : selectedProvider}
                  </span>
                </div>
                {setupChoice === 'embedded' && recommendedModel && (
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-studio-secondary">
                      {isAr ? 'النموذج النشط' : 'Active model'}
                    </span>
                    <span className="text-emerald-300 font-semibold ltr-isolated">
                      {recommendedModel.display_name}
                    </span>
                  </div>
                )}
                {embeddedStatus?.state === 'ready' && (
                  <div className="flex items-center gap-1.5 text-emerald-300 text-[11px] pt-1">
                    <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                    <span>
                      {isAr
                        ? 'المحرك المدمج يعمل وجاهز للترجمة فوراً.'
                        : 'The embedded engine is running and ready to translate.'}
                    </span>
                  </div>
                )}
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30 shrink-0 flex-wrap">
          <button
            type="button"
            disabled={isSettingUpEmbedded}
            onClick={handleSkip}
            className="px-3 py-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated text-xs transition-colors disabled:opacity-50"
          >
            {t('onboardingSkip')}
          </button>

          <div className="flex items-center gap-2">
            {step > 0 && (
              <button
                type="button"
                disabled={isSettingUpEmbedded}
                onClick={() => setStep((s) => (s > 0 ? ((s - 1) as 0 | 1 | 2) : s))}
                className="px-3 py-1.5 rounded-md border border-obsidian-border bg-obsidian-canvas hover:bg-obsidian-hover text-studio-primary text-xs transition-colors disabled:opacity-50"
              >
                {t('onboardingBack')}
              </button>
            )}
            {step < 2 ? (
              <button
                type="button"
                disabled={isSettingUpEmbedded}
                onClick={handleNext}
                className="px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white font-medium text-xs transition-colors disabled:opacity-50"
              >
                {t('onboardingNext')}
              </button>
            ) : (
              <button
                type="button"
                disabled={isSettingUpEmbedded}
                onClick={handleFinish}
                className="px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white font-medium text-xs transition-colors disabled:opacity-50"
              >
                {t('onboardingFinish')}
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
