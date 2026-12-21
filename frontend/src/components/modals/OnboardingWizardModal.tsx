import React, { useEffect, useState } from 'react';
import {
  CheckCircle2,
  Cpu,
  Globe,
  HardDrive,
  Info,
  Key,
  Loader2,
  Server,
  Sparkles,
  X,
  XCircle,
} from 'lucide-react';
import { api } from '../../services/api';
import {
  ConnectionTestResult,
  HardwareProfile,
  RecommendedSetupMode,
  SystemHealth,
  TranslationConfig,
} from '../../core/types';
import { DEFAULT_PROVIDER_ENDPOINTS, useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';

export const ONBOARDING_STORAGE_KEY = 'subnova_onboarding_completed_v1';

export function isOnboardingCompleted(): boolean {
  try {
    return localStorage.getItem(ONBOARDING_STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

export function markOnboardingCompleted(): void {
  try {
    localStorage.setItem(ONBOARDING_STORAGE_KEY, 'true');
  } catch {}
}

interface Props {
  isOpen: boolean;
  onClose: () => void;
}

type ProviderId = TranslationConfig['provider'];

const LOCAL_PROVIDERS: { id: ProviderId; label: string }[] = [
  { id: 'ollama', label: 'Ollama (Local)' },
  { id: 'lmstudio', label: 'LM Studio (Local)' },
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

export const OnboardingWizardModal: React.FC<Props> = ({ isOpen, onClose }) => {
  const { locale, dir, t, toggleLocale } = useI18nStore();
  const {
    config,
    endpoints,
    setProvider,
    setEndpointUrl,
    setApiKey,
    setAvailableModels,
    setAvailableModelDetails,
  } = useSettingsStore();

  const [step, setStep] = useState<0 | 1 | 2>(0);
  const [loadingProbe, setLoadingProbe] = useState(false);
  const [hardware, setHardware] = useState<HardwareProfile | null>(null);
  const [health, setHealth] = useState<SystemHealth | null>(null);
  const [selectedMode, setSelectedMode] = useState<RecommendedSetupMode>('cloud_byok');
  const [selectedProvider, setSelectedProvider] = useState<ProviderId>(config.provider || 'ollama');
  const [endpointInput, setEndpointInput] = useState<string>(
    endpoints[config.provider] || DEFAULT_PROVIDER_ENDPOINTS[config.provider] || ''
  );
  const [apiKeyInput, setApiKeyInput] = useState<string>('');
  const [isTesting, setIsTesting] = useState(false);
  const [testResult, setTestResult] = useState<ConnectionTestResult | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    setStep(0);
    setTestResult(null);
    setLoadingProbe(true);

    Promise.all([
      api.getHardwareProfile().catch(() => null),
      api.getHealth().catch(() => null),
    ]).then(([hw, hlth]) => {
      if (cancelled) return;
      setHardware(hw);
      setHealth(hlth);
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
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        markOnboardingCompleted();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  const isLocalProvider = selectedProvider === 'ollama' || selectedProvider === 'lmstudio';

  const handleModeChange = (mode: RecommendedSetupMode) => {
    setSelectedMode(mode);
    setTestResult(null);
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
    setEndpointInput(endpoints[prov] || DEFAULT_PROVIDER_ENDPOINTS[prov] || '');
  };

  const handleTestConnection = async () => {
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
      const msg = e instanceof Error ? e.message : 'Connection failed';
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

  const handleFinish = async () => {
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
    markOnboardingCompleted();
    useToastStore
      .getState()
      .addToast('success', t('onbSavedToast'));
    window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
    onClose();
  };

  const handleSkip = () => {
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

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-3 sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="onboarding-wizard-title"
    >
      <div className="w-full max-w-2xl max-h-[88vh] flex flex-col bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl overflow-hidden text-slate-100">
        {/* Header */}
        <div className="flex items-start justify-between gap-3 px-5 py-4 border-b border-obsidian-border shrink-0">
          <div className="min-w-0">
            <h2
              id="onboarding-wizard-title"
              className="text-base font-semibold text-slate-100 tracking-tight"
            >
              {t('onboardingTitle')}
            </h2>
            <p className="text-xs text-slate-400 mt-0.5">{t('onboardingSubtitle')}</p>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={toggleLocale}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md border border-obsidian-border bg-obsidian-canvas hover:bg-obsidian-hover text-xs text-slate-300 transition-colors"
            >
              <Globe className="w-3.5 h-3.5 text-brand-primary" />
              <span>{t('switchLang')}</span>
            </button>
            <button
              type="button"
              onClick={handleSkip}
              aria-label={t('closeBtn')}
              className="p-1.5 rounded-md text-slate-400 hover:text-slate-100 hover:bg-obsidian-hover transition-colors"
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
                onClick={() => setStep(idx as 0 | 1 | 2)}
                className={`py-2.5 px-3 flex items-center justify-center gap-1.5 border-b-2 transition-colors ${
                  active
                    ? 'border-brand-primary text-slate-100 font-semibold'
                    : done
                    ? 'border-emerald-500/70 text-emerald-300'
                    : 'border-transparent text-slate-500 hover:text-slate-300'
                }`}
              >
                <span className="tabular-nums text-[11px]">{idx + 1}.</span>
                <span className="truncate">{label}</span>
              </button>
            );
          })}
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4 text-xs">
          {step === 0 && (
            <div className="space-y-4">
              {loadingProbe ? (
                <div className="py-10 flex flex-col items-center justify-center gap-2 text-slate-400">
                  <Loader2 className="w-5 h-5 animate-spin text-brand-primary" />
                  <span>{t('onbInspectingHardware')}</span>
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="p-3 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-1">
                      <div className="flex items-center gap-1.5 text-slate-400">
                        <HardDrive className="w-3.5 h-3.5 text-brand-primary shrink-0" />
                        <span>{t('onboardingRamLabel')}</span>
                      </div>
                      <div className="text-sm font-semibold text-slate-100 tabular-nums">
                        {hardware ? formatGb(hardware.total_ram_mb) : '--'}
                      </div>
                      {hardware && (
                        <div className="text-[11px] text-slate-400 tabular-nums">
                          {t('onbAvailableRam', { size: formatGb(hardware.available_ram_mb) })}
                        </div>
                      )}
                    </div>

                    <div className="p-3 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-1 min-w-0">
                      <div className="flex items-center gap-1.5 text-slate-400">
                        <Cpu className="w-3.5 h-3.5 text-brand-primary shrink-0" />
                        <span>{t('onboardingGpuLabel')}</span>
                      </div>
                      {hardware && hardware.gpus.length > 0 ? (
                        <div className="space-y-0.5">
                          {hardware.gpus.slice(0, 2).map((gpu, i) => (
                            <div key={`${gpu.name}-${i}`} className="text-slate-100 font-medium truncate" title={gpu.name}>
                              {gpu.name}
                              {gpu.vram_mb ? (
                                <span className="text-slate-400 ms-1.5 tabular-nums">
                                  ({formatGb(gpu.vram_mb)})
                                </span>
                              ) : null}
                            </div>
                          ))}
                        </div>
                      ) : (
                        <div className="text-slate-400">{t('onboardingNoGpu')}</div>
                      )}
                    </div>
                  </div>

                  {/* Recommendation Banner */}
                  {hardware && (
                    <div className="p-3.5 rounded-lg bg-indigo-950/35 border border-indigo-500/40 space-y-1.5">
                      <div className="flex items-center justify-between gap-2 flex-wrap">
                        <span className="text-slate-300 font-medium">{t('onboardingRecommendedLabel')}</span>
                        <span className="text-indigo-300 font-semibold">
                          {hardware.recommended_mode === 'local_gpu'
                            ? t('onboardingModeLocal')
                            : t('onboardingModeCloud')}
                        </span>
                      </div>
                      <p className="text-slate-300 leading-relaxed">
                        {locale === 'ar'
                          ? hardware.recommendation_reason_ar
                          : hardware.recommendation_reason_en}
                      </p>
                      <div className="flex items-center gap-4 pt-1 text-[11px] text-slate-400 flex-wrap">
                        <span>
                          Ollama:{' '}
                          <span className={hardware.ollama_reachable ? 'text-emerald-400' : 'text-slate-500'}>
                            {hardware.ollama_reachable
                              ? t('onbServiceOnline')
                              : t('onbServiceOffline')}
                          </span>
                        </span>
                        <span>
                          LM Studio:{' '}
                          <span className={hardware.lmstudio_reachable ? 'text-emerald-400' : 'text-slate-500'}>
                            {hardware.lmstudio_reachable
                              ? t('onbServiceOnline')
                              : t('onbServiceOffline')}
                          </span>
                        </span>
                      </div>
                    </div>
                  )}

                  {/* Non-blocking FFmpeg/FFprobe Notice */}
                  {missingFfmpeg && (
                    <div className="p-3 rounded-lg bg-amber-950/35 border border-amber-500/35 flex items-start gap-2.5 text-amber-200">
                      <Info className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                      <div className="space-y-1 min-w-0">
                        <div className="font-semibold">{t('onboardingFfmpegNoticeTitle')}</div>
                        <p className="text-[11px] text-amber-200/90 leading-relaxed break-words">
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
              {/* Segmented Mode Control */}
              <div
                role="tablist"
                aria-label={t('onboardingStepProvider')}
                className="grid grid-cols-2 p-1 rounded-lg bg-obsidian-canvas border border-obsidian-border gap-1"
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={selectedMode === 'local_gpu'}
                  onClick={() => handleModeChange('local_gpu')}
                  className={`py-2 px-3 rounded-md font-medium transition-colors ${
                    selectedMode === 'local_gpu'
                      ? 'bg-indigo-600 text-white'
                      : 'text-slate-400 hover:text-slate-200'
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
                      : 'text-slate-400 hover:text-slate-200'
                  }`}
                >
                  {t('onboardingModeCloud')}
                </button>
              </div>

              {/* Provider Selector */}
              <div className="space-y-1.5">
                <label className="block text-slate-300 font-medium">
                  {t('onbSelectProvider')}
                </label>
                <select
                  value={selectedProvider}
                  onChange={(e) => handleProviderChange(e.target.value as ProviderId)}
                  className="w-full px-3 py-2 rounded-md bg-obsidian-canvas border border-obsidian-border text-slate-100 outline-none focus:border-brand-primary"
                >
                  {(selectedMode === 'local_gpu' ? LOCAL_PROVIDERS : CLOUD_PROVIDERS).map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.label}
                    </option>
                  ))}
                </select>
              </div>

              {/* Endpoint or API Key */}
              {isLocalProvider ? (
                <div className="space-y-1.5">
                  <label className="flex items-center gap-1.5 text-slate-300 font-medium">
                    <Server className="w-3.5 h-3.5 text-brand-primary" />
                    <span>{t('onbLocalEndpoint')}</span>
                  </label>
                  <input
                    type="text"
                    dir="ltr"
                    value={endpointInput}
                    onChange={(e) => setEndpointInput(e.target.value)}
                    placeholder={DEFAULT_PROVIDER_ENDPOINTS[selectedProvider] || 'http://127.0.0.1:11434'}
                    className="w-full px-3 py-2 rounded-md bg-obsidian-canvas border border-obsidian-border text-slate-100 outline-none focus:border-brand-primary font-mono"
                  />
                </div>
              ) : (
                <div className="space-y-1.5">
                  <label className="flex items-center gap-1.5 text-slate-300 font-medium">
                    <Key className="w-3.5 h-3.5 text-brand-primary" />
                    <span>{t('onbApiKeyLabel')}</span>
                  </label>
                  <input
                    type="password"
                    dir="ltr"
                    value={apiKeyInput}
                    onChange={(e) => setApiKeyInput(e.target.value)}
                    placeholder="sk-... / AIza..."
                    className="w-full px-3 py-2 rounded-md bg-obsidian-canvas border border-obsidian-border text-slate-100 outline-none focus:border-brand-primary font-mono"
                  />
                </div>
              )}

              {/* Test Connection */}
              <div className="space-y-2 pt-1">
                <button
                  type="button"
                  onClick={handleTestConnection}
                  disabled={isTesting}
                  className="w-full py-2 px-3 rounded-md bg-obsidian-hover hover:bg-slate-800 border border-obsidian-border text-slate-100 font-medium flex items-center justify-center gap-2 transition-colors disabled:opacity-50"
                >
                  {isTesting && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                  <span>{isTesting ? t('onboardingTesting') : t('onboardingTestConn')}</span>
                </button>

                {testResult && (
                  <div
                    className={`p-3 rounded-lg border flex items-start gap-2.5 ${
                      testResult.connected
                        ? 'bg-emerald-950/50 border-emerald-700/50 text-emerald-200'
                        : 'bg-rose-950/50 border-rose-700/50 text-rose-200'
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
                          ? t('onbModelsDetected', { count: testResult.models_count, ms: testResult.latency_ms })
                          : `${testResult.diagnostic_code} (${testResult.latency_ms} ms)`}
                      </div>
                    </div>
                  </div>
                )}
              </div>
            </div>
          )}

          {step === 2 && (
            <div className="py-4 space-y-4">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-lg bg-emerald-950/60 border border-emerald-700/50 flex items-center justify-center text-emerald-400 shrink-0">
                  <Sparkles className="w-5 h-5" />
                </div>
                <div>
                  <h3 className="text-sm font-semibold text-slate-100">{t('onboardingReadyTitle')}</h3>
                  <p className="text-xs text-slate-400 mt-0.5">{t('onboardingReadyDesc')}</p>
                </div>
              </div>

              <div className="p-3.5 rounded-lg bg-obsidian-canvas border border-obsidian-border space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-slate-400">{t('onboardingRecommendedLabel')}</span>
                  <span className="text-slate-100 font-medium">
                    {selectedMode === 'local_gpu' ? t('onboardingModeLocal') : t('onboardingModeCloud')}
                  </span>
                </div>
                <div className="flex items-center justify-between gap-2">
                  <span className="text-slate-400">{t('onboardingStepProvider')}</span>
                  <span className="text-brand-primary font-mono font-semibold uppercase">
                    {selectedProvider}
                  </span>
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30 shrink-0 flex-wrap">
          <button
            type="button"
            onClick={handleSkip}
            className="px-3 py-1.5 rounded-md text-slate-400 hover:text-slate-200 hover:bg-slate-800 text-xs transition-colors"
          >
            {t('onboardingSkip')}
          </button>

          <div className="flex items-center gap-2">
            {step > 0 && (
              <button
                type="button"
                onClick={() => setStep((s) => (s > 0 ? ((s - 1) as 0 | 1 | 2) : s))}
                className="px-3 py-1.5 rounded-md border border-obsidian-border bg-obsidian-canvas hover:bg-obsidian-hover text-slate-200 text-xs transition-colors"
              >
                {t('onboardingBack')}
              </button>
            )}
            {step < 2 ? (
              <button
                type="button"
                onClick={() => setStep((s) => (s < 2 ? ((s + 1) as 0 | 1 | 2) : s))}
                className="px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white font-medium text-xs transition-colors"
              >
                {t('onboardingNext')}
              </button>
            ) : (
              <button
                type="button"
                onClick={handleFinish}
                className="px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white font-medium text-xs transition-colors"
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
