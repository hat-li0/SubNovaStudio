import React, { useState, useEffect, useCallback, useRef, useMemo } from 'react';
import {
  DEFAULT_PROVIDER_ENDPOINTS,
  sanitizeStylePreset,
  useSettingsStore,
  type EmbeddedBackendPref,
} from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { getCurrentAppVersion, checkForAppUpdate, UNKNOWN_APP_VERSION } from '../../services/updater';
import {
  StylePreset,
  SupportBundleReport,
  SystemHealth,
  TranslationConfig,
  TranslationPresetId,
} from '../../core/types';
import { SUPPORT_LINKS, openExternalLink } from '../../core/links';
import { APP_THEMES } from '../../core/themes';
import { ARABIC_FONTS } from '../../core/arabicFonts';
import { isTauriRuntime, probeHardware, getEngineStatus } from '../local-ai/localAiIpc';
import type { EngineStatusEvent, HardwareCapabilities } from '../../core/localAiTypes';
import { EmbeddedAiWizard } from '../local-ai/EmbeddedAiWizard';
import { ModelManagerPanel } from '../local-ai/ModelManagerPanel';
import {
  Archive,
  Check,
  Copy,
  Cpu,
  ExternalLink,
  FolderOpen,
  Gauge,
  GitBranch,
  HardDrive,
  Heart,
  Info,
  Key,
  Languages,
  Loader2,
  Palette,
  RefreshCw,
  Save,
  Search,
  Server,
  Settings,
  SlidersHorizontal,
  Sparkles,
  Tag,
  Trash2,
  Wand2,
  Wrench,
  X,
  XCircle,
} from 'lucide-react';

export type ProviderSettingsTab =
  | 'appearance'
  | 'providers'
  | 'embedded_ai'
  | 'translation'
  | 'performance'
  | 'export_workspace'
  // Legacy aliases accepted by custom events
  | 'provider'
  | 'models'
  | 'advanced';

type CanonicalTab =
  | 'appearance'
  | 'providers'
  | 'embedded_ai'
  | 'translation'
  | 'performance'
  | 'export_workspace';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onOpenOnboarding?: () => void;
  onOpenSupportModal?: () => void;
}

const STYLE_PRESET_CHOICES: ReadonlyArray<{
  value: StylePreset;
  labelAr: string;
  labelEn: string;
}> = [
  { value: 'faithful_source', labelAr: 'أمين للنص الأصلي', labelEn: 'Faithful to Source' },
  {
    value: 'modern_standard_arabic',
    labelAr: 'عربية فصحى معاصرة',
    labelEn: 'Modern Standard Arabic',
  },
  { value: 'cinematic', labelAr: 'سينمائي ودرامي', labelEn: 'Cinematic' },
  { value: 'anime_casual', labelAr: 'أنمي وحوار طبيعي', labelEn: 'Anime & Casual' },
  { value: 'documentary', labelAr: 'وثائقي وموجز', labelEn: 'Documentary' },
  { value: 'custom', labelAr: 'مخصص', labelEn: 'Custom' },
];

const PROVIDER_OPTIONS: Array<{ id: TranslationConfig['provider']; label: string; local: boolean }> = [
  { id: 'embedded', label: 'Embedded AI (Built-in)', local: true },
  { id: 'ollama', label: 'Ollama', local: true },
  { id: 'lmstudio', label: 'LM Studio', local: true },
  { id: 'llamacpp', label: 'llama.cpp Server', local: true },
  { id: 'vllm', label: 'vLLM', local: true },
  { id: 'gemini', label: 'Google Gemini', local: false },
  { id: 'openai', label: 'OpenAI', local: false },
  { id: 'claude', label: 'Anthropic Claude', local: false },
  { id: 'deepseek', label: 'DeepSeek', local: false },
  { id: 'groq', label: 'Groq', local: false },
  { id: 'openrouter', label: 'OpenRouter', local: false },
];

function normalizeSettingsTab(value: unknown): CanonicalTab | null {
  const raw =
    typeof value === 'string'
      ? value
      : value && typeof value === 'object' && 'tab' in value
        ? String((value as { tab?: unknown }).tab ?? '')
        : '';
  switch (raw) {
    case 'appearance':
      return 'appearance';
    case 'provider':
    case 'providers':
      return 'providers';
    case 'models':
    case 'embedded_ai':
      return 'embedded_ai';
    case 'translation':
      return 'translation';
    case 'performance':
      return 'performance';
    case 'advanced':
    case 'export_workspace':
      return 'export_workspace';
    default:
      return null;
  }
}

const BACKEND_LABEL: Record<string, string> = {
  cuda: 'CUDA',
  vulkan: 'Vulkan',
  cpu_avx2: 'CPU AVX2',
  cpu_no_avx: 'CPU',
};

export const ProviderSettingsModal: React.FC<Props> = ({
  isOpen,
  onClose,
  onOpenOnboarding,
  onOpenSupportModal,
}) => {
  const { locale, t, setLocale } = useI18nStore();
  const isAr = locale === 'ar';
  const arTextClass = isAr ? 'arabic-text' : '';

  const {
    config,
    presets,
    apiKeys,
    endpoints,
    reducedVisualEffects,
    theme,
    embeddedBackendPref,
    setTheme,
    setEmbeddedBackendPref,
    setProvider,
    setModel,
    setEndpointUrl,
    setApiKey,
    setAvailableModels,
    setAvailableModelDetails,
    setReducedVisualEffects,
    setSmoothPcMode,
    setGpuYieldMs,
    setConcurrency,
    setLocalNumBatch,
    setLocalNumCtx,
    setTranslationPreset,
    setStylePreset,
    setBidiRlmAnchor,
    setSkipSongs,
    setSkipSigns,
    setUseTranslationCache,
    setCustomInstruction,
    setArabicFontName,
  } = useSettingsStore();

  const [activeTab, setActiveTab] = useState<CanonicalTab>('appearance');
  const [searchQuery, setSearchQuery] = useState('');
  const [draftProvider, setDraftProvider] = useState(config.provider);
  const [embeddedSubView, setEmbeddedSubView] = useState<'setup' | 'models'>('setup');
  const wasOpenRef = useRef(false);
  const draftEmbeddedModelRef = useRef<string | null>(null);
  const initialSnapshotRef = useRef<{
    provider: typeof config.provider;
    model: string;
    endpoint_url: string;
  } | null>(null);

  const currentProviderKey = apiKeys[config.provider] ?? config.api_key ?? '';
  const currentProviderEndpoint = endpoints[config.provider] ?? config.endpoint_url ?? '';
  const [localEndpoint, setLocalEndpoint] = useState(currentProviderEndpoint);
  const [localApiKey, setLocalApiKey] = useState(currentProviderKey);
  const [disableWebviewGpu, setDisableWebviewGpu] = useState(true);
  const [lowerBackendPriority, setLowerBackendPriority] = useState(true);
  const [localReducedFx, setLocalReducedFx] = useState(reducedVisualEffects);
  const [localSmoothPcMode, setLocalSmoothPcMode] = useState(config.smooth_pc_mode !== false);
  const [localGpuYieldMs, setLocalGpuYieldMs] = useState(config.gpu_yield_ms ?? 150);
  const [restartRequired, setRestartRequired] = useState(false);
  const [vaultKeyInfo, setVaultKeyInfo] = useState<{ configured: boolean; masked: string } | null>(null);
  const [hardware, setHardware] = useState<HardwareCapabilities | null>(null);
  const [engineStatus, setEngineStatus] = useState<EngineStatusEvent | null>(null);
  const [testResult, setTestResult] = useState<{
    connected: boolean;
    error?: string;
    count?: number;
    latencyMs?: number;
    diagnosticCode?: string;
  } | null>(null);
  const [isTesting, setIsTesting] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isExportingBundle, setIsExportingBundle] = useState(false);
  const [bundleReport, setBundleReport] = useState<SupportBundleReport | null>(null);
  const [systemHealth, setSystemHealth] = useState<SystemHealth | null>(null);
  const [appVersion, setAppVersion] = useState<string>(UNKNOWN_APP_VERSION);
  const [isCheckingUpdate, setIsCheckingUpdate] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<{
    status: 'up_to_date' | 'unsupported' | 'error';
    message: string;
    technicalDetail?: string;
  } | null>(null);
  const [copiedUpdateError, setCopiedUpdateError] = useState(false);

  const syncEmbeddedModelReady = useCallback((modelId: string) => {
    const store = useSettingsStore.getState();
    setDraftProvider('embedded');
    draftEmbeddedModelRef.current = modelId;
    if (store.config.provider === 'embedded') {
      store.setModel(modelId);
    }
    if (!store.availableModels.includes(modelId)) {
      store.setAvailableModels([...store.availableModels, modelId]);
    }
  }, []);

  const handleCancel = useCallback(() => {
    const snap = initialSnapshotRef.current;
    if (snap) {
      const store = useSettingsStore.getState();
      if (store.config.provider !== snap.provider) {
        store.setProvider(snap.provider);
      }
      if (store.config.model !== snap.model) {
        store.setModel(snap.model);
      }
      if (store.config.endpoint_url !== snap.endpoint_url) {
        store.setEndpointUrl(snap.endpoint_url);
      }
    }
    draftEmbeddedModelRef.current = null;
    onClose();
  }, [onClose]);

  useEffect(() => {
    const onTabEvent = (e: Event) => {
      const detail = (e as CustomEvent).detail;
      const nextTab = normalizeSettingsTab(detail);
      if (nextTab) {
        setActiveTab(nextTab);
        if (detail === 'models' || (detail && typeof detail === 'object' && detail.tab === 'models')) {
          setEmbeddedSubView('models');
        }
      }
    };
    window.addEventListener('subnova:open-settings-tab', onTabEvent);
    window.addEventListener('subnova:open-provider-settings', onTabEvent);
    return () => {
      window.removeEventListener('subnova:open-settings-tab', onTabEvent);
      window.removeEventListener('subnova:open-provider-settings', onTabEvent);
    };
  }, []);

  useEffect(() => {
    if (isOpen && !wasOpenRef.current) {
      const state = useSettingsStore.getState();
      initialSnapshotRef.current = {
        provider: state.config.provider,
        model: state.config.model,
        endpoint_url: state.config.endpoint_url ?? '',
      };
      draftEmbeddedModelRef.current = null;
      setDraftProvider(state.config.provider);
      setLocalReducedFx(state.reducedVisualEffects);
      setLocalSmoothPcMode(state.config.smooth_pc_mode !== false);
      setLocalGpuYieldMs(state.config.gpu_yield_ms ?? 150);
      setSearchQuery('');
      setTestResult(null);
      setBundleReport(null);
      setUpdateStatus(null);
      setCopiedUpdateError(false);
      getCurrentAppVersion().then(setAppVersion).catch(() => {});
      api.getHealth().then(setSystemHealth).catch(() => {});
      api
        .getDesktopPrefs()
        .then((prefs) => {
          setDisableWebviewGpu(Boolean(prefs.disable_webview_gpu));
          setLowerBackendPriority(Boolean(prefs.lower_backend_priority));
          setRestartRequired(Boolean(prefs.restart_required));
        })
        .catch(() => {});
      if (isTauriRuntime()) {
        probeHardware().then(setHardware).catch(() => {});
        getEngineStatus().then(setEngineStatus).catch(() => {});
      }
    }
    wasOpenRef.current = isOpen;
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    const state = useSettingsStore.getState();
    const activeKey =
      state.apiKeys[draftProvider] ??
      (draftProvider === state.config.provider ? state.config.api_key ?? '' : '');
    const activeEndpoint =
      state.endpoints[draftProvider] ??
      DEFAULT_PROVIDER_ENDPOINTS[draftProvider] ??
      '';
    setLocalEndpoint(activeEndpoint);
    setLocalApiKey(activeKey);
    setTestResult(null);
    api
      .getProviderKeys()
      .then((res) => {
        if (cancelled) return;
        const info = res.keys?.[draftProvider.toLowerCase()] || null;
        setVaultKeyInfo(info?.configured ? info : null);
      })
      .catch(() => {
        if (!cancelled) setVaultKeyInfo(null);
      });
    return () => {
      cancelled = true;
    };
  }, [isOpen, draftProvider]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isSaving) handleCancel();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, isSaving, handleCancel]);

  const categories = useMemo(
    () => [
      {
        id: 'appearance' as CanonicalTab,
        label: isAr ? 'المظهر واللغة' : 'Appearance & Language',
        icon: Palette,
        keywords: 'theme dark light oled obsidian language arabic english font appearance مظهر سمة ثيم لغة خط عربي إنجليزي أوبسيديان فاتح داكن',
      },
      {
        id: 'providers' as CanonicalTab,
        label: isAr ? 'مزوّدو الذكاء الاصطناعي' : 'AI Providers & Keys',
        icon: Server,
        keywords: 'provider api key endpoint ollama lmstudio openai gemini claude deepseek groq openrouter vllm llamacpp مزود مفتاح رابط خادم اتصال',
      },
      {
        id: 'embedded_ai' as CanonicalTab,
        label: isAr ? 'المحرك المدمج والعتاد' : 'Embedded AI & GPU',
        icon: Cpu,
        keywords: 'embedded local ai gpu cuda vulkan cpu nvidia amd intel auto backend model manager idle unload محرك مدمج كرت شاشة نماذج تحميل تلقائي',
      },
      {
        id: 'translation' as CanonicalTab,
        label: isAr ? 'الترجمة والجودة' : 'Translation & Quality',
        icon: Sparkles,
        keywords: 'translation preset quality style msa rlm bidi u+200f skip songs signs cache glossary bible instruction ترجمة جودة نمط أغاني لافتات كاش ذاكرة',
      },
      {
        id: 'performance' as CanonicalTab,
        label: isAr ? 'الأداء وسلاسة الجهاز' : 'Performance & Hardware',
        icon: Gauge,
        keywords: 'performance smooth pc mode gpu yield cooldown concurrency batch ctx webview priority motion reduced effects أداء سلاسة استراحة أولوية مؤثرات',
      },
      {
        id: 'export_workspace' as CanonicalTab,
        label: isAr ? 'التصدير والحفظ' : 'Export & Workspace',
        icon: Wrench,
        keywords: 'export workspace logs support bundle update onboarding github gpl license backup تصدير حفظ سجل تحديثات دعم معالج رخصة',
      },
    ],
    [isAr]
  );

  const normalizedQuery = searchQuery.trim().toLowerCase();
  const filteredCategories = useMemo(() => {
    if (!normalizedQuery) return categories;
    return categories.filter(
      (cat) =>
        cat.label.toLowerCase().includes(normalizedQuery) ||
        cat.keywords.toLowerCase().includes(normalizedQuery)
    );
  }, [categories, normalizedQuery]);

  useEffect(() => {
    if (normalizedQuery && filteredCategories.length > 0) {
      if (!filteredCategories.some((c) => c.id === activeTab)) {
        setActiveTab(filteredCategories[0].id);
      }
    }
  }, [normalizedQuery, filteredCategories, activeTab]);

  if (!isOpen) return null;

  const handleTest = async () => {
    setIsTesting(true);
    setTestResult(null);
    const trimmedEndpoint = localEndpoint.trim();
    const trimmedKey = localApiKey.trim();
    const taskId = createTaskId('testconn');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'ai_models',
      title: t('provTestingTitle'),
      stage: t('provTestingStage', { provider: draftProvider.toUpperCase() }),
      percent: null,
      mode: 'background',
      cancellable: false,
    });
    try {
      const res = await api.testConnection(draftProvider, trimmedEndpoint, trimmedKey);
      if (res.available_models && res.available_models.length > 0) {
        setAvailableModels(res.available_models);
      }
      if (res.model_details) {
        setAvailableModelDetails(res.model_details);
      }
      setTestResult({
        connected: res.connected,
        error: (locale === 'ar' ? res.message_ar : res.message_en) || res.error || undefined,
        count: res.available_models?.length || res.models_count,
        latencyMs: res.latency_ms,
        diagnosticCode: res.diagnostic_code,
      });
      if (res.connected) {
        useTaskStore.getState().completeTask(taskId, t('provConnectedDone'), 900);
      } else {
        useTaskStore.getState().failTask(taskId, res.error || t('provConnectFailed'));
      }
      window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
    } catch (e: unknown) {
      const msg =
        e instanceof Error
          ? e.message
          : isAr
            ? 'فشل الاتصال'
            : 'Connection failed';
      useTaskStore.getState().failTask(taskId, msg);
      setTestResult({ connected: false, error: msg });
    } finally {
      setIsTesting(false);
    }
  };

  const handleDeleteStoredKey = async () => {
    try {
      await api.deleteProviderKey(draftProvider);
      if (draftProvider === config.provider) {
        setApiKey('');
      }
      setLocalApiKey('');
      setVaultKeyInfo(null);
      useToastStore.getState().addToast('info', t('provKeyDeleted'));
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : t('provKeyDeleteFailed');
      useToastStore.getState().addToast('error', msg);
    }
  };

  const handleSave = async () => {
    setIsSaving(true);
    const trimmedEndpoint = localEndpoint.trim();
    const trimmedKey = localApiKey.trim();
    try {
      if (draftProvider !== useSettingsStore.getState().config.provider) {
        setProvider(draftProvider);
      }
      if (draftProvider === 'embedded' && draftEmbeddedModelRef.current) {
        setModel(draftEmbeddedModelRef.current);
      }
      if (draftProvider !== 'embedded') {
        setEndpointUrl(trimmedEndpoint);
      }
      setReducedVisualEffects(localReducedFx);
      const currentSmooth = useSettingsStore.getState().config.smooth_pc_mode !== false;
      if (localSmoothPcMode !== currentSmooth) {
        setSmoothPcMode(localSmoothPcMode);
      }
      if (localGpuYieldMs !== (useSettingsStore.getState().config.gpu_yield_ms ?? 150)) {
        setGpuYieldMs(localGpuYieldMs);
      }

      if (trimmedKey && draftProvider !== 'embedded') {
        setApiKey(trimmedKey);
        await api.saveProviderKey(draftProvider, trimmedKey);
      }

      const saved = await api.updateDesktopPrefs({
        disable_webview_gpu: disableWebviewGpu,
        lower_backend_priority: lowerBackendPriority,
      });
      setRestartRequired(Boolean(saved.restart_required));
      window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
      useToastStore.getState().addToast('success', t('provSettingsSaved'));
      initialSnapshotRef.current = null;
      draftEmbeddedModelRef.current = null;
      onClose();
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : t('provConnectFailed');
      useToastStore.getState().addToast('error', t('provSettingsSavePartialFail', { error: msg }));
    } finally {
      setIsSaving(false);
    }
  };

  const activeResolvedBackend = hardware
    ? embeddedBackendPref === 'auto'
      ? hardware.recommended_backend
      : embeddedBackendPref === 'cpu'
        ? hardware.has_avx2
          ? 'cpu_avx2'
          : 'cpu_no_avx'
        : embeddedBackendPref
    : embeddedBackendPref === 'auto'
      ? 'vulkan'
      : embeddedBackendPref;

  const detectedGpuName = hardware?.primary_gpu?.name || (isAr ? 'غير مكتشف (معالج CPU)' : 'None detected (CPU)');
  const resolvedBackendLabel = BACKEND_LABEL[activeResolvedBackend] || activeResolvedBackend.toUpperCase();

  const backendOptions: Array<{
    id: EmbeddedBackendPref;
    label: string;
    desc: string;
  }> = [
    {
      id: 'auto',
      label: isAr ? 'تلقائي (موصى به)' : 'Auto (Recommended)',
      desc: isAr
        ? 'CUDA لبطاقات NVIDIA و Vulkan لبطاقات AMD و Intel'
        : 'CUDA for NVIDIA, Vulkan for AMD & Intel',
    },
    {
      id: 'cuda',
      label: 'CUDA',
      desc: isAr ? 'فرض تسريع NVIDIA CUDA' : 'Force NVIDIA CUDA acceleration',
    },
    {
      id: 'vulkan',
      label: 'Vulkan',
      desc: isAr ? 'متوافق مع NVIDIA و AMD و Intel' : 'Compatible with NVIDIA, AMD & Intel',
    },
    {
      id: 'cpu',
      label: 'CPU',
      desc: isAr ? 'تشغيل على المعالج فقط (بدون كرت)' : 'CPU-only execution fallback',
    },
  ];

  const isLocalProvider = ['ollama', 'lmstudio', 'llamacpp', 'vllm', 'embedded'].includes(
    draftProvider
  );

  return (
    <div
      className="fixed inset-0 z-50 bg-black/60 backdrop-blur-[2px] flex items-center justify-center p-2 sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="provider-settings-modal-title"
      onClick={() => {
        if (!isSaving) handleCancel();
      }}
    >
      <div
        className="w-full max-w-full sm:max-w-5xl h-[88dvh] max-h-[820px] flex flex-col bg-studio-elevated border border-studio-border rounded-panel shadow-2xl overflow-hidden text-studio-primary"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Top Header with Quick Search */}
        <div className="shrink-0 flex flex-wrap items-center justify-between gap-3 px-4 sm:px-5 py-3 border-b border-studio-border bg-studio-surface">
          <div className="flex items-center gap-2.5 min-w-0">
            <Settings className="w-5 h-5 text-accent-primary shrink-0" aria-hidden="true" />
            <div className="min-w-0">
              <h2
                id="provider-settings-modal-title"
                className="text-base font-bold text-studio-primary truncate"
              >
                {t('provModalTitle')}
              </h2>
            </div>
          </div>

          <div className="flex items-center gap-2 flex-1 sm:flex-initial justify-end">
            <div className="relative flex-1 sm:w-64 max-w-xs">
              <Search
                className="w-3.5 h-3.5 text-studio-muted absolute start-3 top-1/2 -translate-y-1/2 pointer-events-none"
                aria-hidden="true"
              />
              <input
                type="text"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder={isAr ? 'ابحث في الإعدادات...' : 'Search settings...'}
                aria-label={isAr ? 'ابحث في الإعدادات' : 'Search settings'}
                className="w-full ps-8 pe-7 py-1.5 rounded-control bg-studio-canvas border border-studio-border text-xs text-studio-primary placeholder:text-studio-muted outline-none focus:border-accent-primary"
              />
              {searchQuery && (
                <button
                  type="button"
                  onClick={() => setSearchQuery('')}
                  aria-label={isAr ? 'مسح البحث' : 'Clear search'}
                  className="absolute end-2 top-1/2 -translate-y-1/2 text-studio-muted hover:text-studio-primary"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>

            <button
              type="button"
              onClick={handleCancel}
              aria-label={isAr ? 'إغلاق الإعدادات' : 'Close settings'}
              className="p-2 min-h-[36px] min-w-[36px] flex items-center justify-center rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Two-Pane Body */}
        <div className="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
          {/* Start-side Category Navigation */}
          <nav
            role="tablist"
            aria-label={isAr ? 'أقسام الإعدادات' : 'Settings categories'}
            className="shrink-0 md:w-60 border-b md:border-b-0 md:border-e border-studio-border bg-studio-canvas/70 p-2 md:p-3 flex md:flex-col gap-1 overflow-x-auto md:overflow-y-auto"
          >
            {filteredCategories.length === 0 ? (
              <div className="px-3 py-4 text-xs text-studio-muted text-center">
                {isAr ? 'لا توجد أقسام مطابقة' : 'No matching settings'}
              </div>
            ) : (
              filteredCategories.map((cat) => {
                const Icon = cat.icon;
                const selected = activeTab === cat.id;
                return (
                  <button
                    key={cat.id}
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    onClick={() => setActiveTab(cat.id)}
                    className={`flex items-center gap-2.5 px-3 py-2.5 rounded-control text-xs font-semibold whitespace-nowrap md:whitespace-normal text-start transition-colors shrink-0 md:w-full ${
                      selected
                        ? 'bg-accent-soft text-accent-primary border border-accent-primary/40'
                        : 'text-studio-secondary border border-transparent hover:bg-studio-hover hover:text-studio-primary'
                    }`}
                  >
                    <Icon className="w-4 h-4 shrink-0" aria-hidden="true" />
                    <span className="truncate">{cat.label}</span>
                  </button>
                );
              })
            )}
          </nav>

          {/* Content Pane */}
          <div className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden p-4 sm:p-6 bg-studio-surface text-xs text-studio-primary">
            {/* Category 1: Appearance & Language */}
            {activeTab === 'appearance' && (
              <div className="space-y-6">
                <div className="space-y-1">
                  <h3 className="text-sm font-bold text-studio-primary flex items-center gap-2">
                    <Palette className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                    <span>{isAr ? 'المظهر واللغة' : 'Appearance & Language'}</span>
                  </h3>
                  <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                    {isAr
                      ? 'اختر السمة المناسبة لبيئة عملك مع الحفاظ على هوية ألوان SubNova Studio.'
                      : 'Choose the studio theme that fits your workspace while keeping SubNova brand accents.'}
                  </p>
                </div>

                {/* 4-Theme Visual Card Picker */}
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  {APP_THEMES.map((item) => {
                    const selected = theme === item.id;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => setTheme(item.id)}
                        aria-pressed={selected}
                        className={`text-start rounded-panel border p-3.5 transition-colors flex flex-col gap-3 ${
                          selected
                            ? 'border-accent-primary bg-accent-primary/15 ring-1 ring-accent-primary/30'
                            : 'border-studio-border bg-studio-canvas hover:border-studio-border-strong'
                        }`}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="font-bold text-xs text-studio-primary">
                            {isAr ? item.labelAr : item.labelEn}
                          </span>
                          {selected && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-badge bg-accent-primary text-accent-ink text-[10px] font-bold">
                              <Check className="w-3 h-3" />
                              {isAr ? 'نشط' : 'Active'}
                            </span>
                          )}
                        </div>
                        <div
                          className="h-10 rounded-control border border-studio-border/80 flex items-center justify-between px-2.5 gap-2"
                          style={{ backgroundColor: item.canvasSwatch }}
                        >
                          <div
                            className="h-5 flex-1 rounded-sm border border-white/10"
                            style={{ backgroundColor: item.surfaceSwatch }}
                          />
                          <div
                            className="h-5 w-10 rounded-sm"
                            style={{ backgroundColor: item.accentSwatch }}
                          />
                        </div>
                        <p className="text-[11px] text-studio-secondary">
                          {isAr ? item.descAr : item.descEn}
                        </p>
                      </button>
                    );
                  })}
                </div>

                {/* Language & Font */}
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                  <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-2.5">
                    <div className="flex items-center gap-1.5 font-semibold text-studio-primary">
                      <Languages className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                      <span>{isAr ? 'لغة الواجهة' : 'Interface Language'}</span>
                    </div>
                    <div className="grid grid-cols-2 gap-2">
                      <button
                        type="button"
                        onClick={() => setLocale('ar')}
                        className={`py-2 px-3 rounded-control border text-xs font-semibold transition-colors ${
                          locale === 'ar'
                            ? 'bg-accent-soft border-accent-primary text-accent-primary'
                            : 'bg-studio-elevated border-studio-border text-studio-secondary hover:text-studio-primary'
                        }`}
                      >
                        العربية (RTL)
                      </button>
                      <button
                        type="button"
                        onClick={() => setLocale('en')}
                        className={`py-2 px-3 rounded-control border text-xs font-semibold transition-colors ${
                          locale === 'en'
                            ? 'bg-accent-soft border-accent-primary text-accent-primary'
                            : 'bg-studio-elevated border-studio-border text-studio-secondary hover:text-studio-primary'
                        }`}
                      >
                        English (LTR)
                      </button>
                    </div>
                  </div>

                  <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-2.5">
                    <label
                      htmlFor="settings-arabic-font"
                      className="font-semibold text-studio-primary block"
                    >
                      {isAr ? 'خط الترجمة العربية الافتراضي' : 'Default Arabic Subtitle Font'}
                    </label>
                    <select
                      id="settings-arabic-font"
                      value={config.arabic_font_name || 'Cairo'}
                      onChange={(e) => setArabicFontName(e.target.value)}
                      className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-xs text-studio-primary outline-none focus:border-accent-primary"
                    >
                      {ARABIC_FONTS.map((f) => (
                        <option key={f.id} value={f.id}>
                          {isAr ? `${f.nameAr} (${f.id})` : f.id}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                {/* Reduced Visual Effects */}
                <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                  <div className="space-y-1">
                    <span className="block text-xs text-studio-primary font-semibold">
                      {t('provLowMotionTitle')}
                    </span>
                    <span className="block text-[11px] text-studio-secondary leading-relaxed">
                      {t('provLowMotionDesc')}
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    checked={localReducedFx}
                    onChange={(e) => setLocalReducedFx(e.target.checked)}
                    className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                  />
                </label>
              </div>
            )}

            {/* Category 2: AI Providers & API Keys */}
            {activeTab === 'providers' && (
              <div className="space-y-5">
                <div className="space-y-1">
                  <h3 className="text-sm font-bold text-studio-primary flex items-center gap-2">
                    <Server className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                    <span>{isAr ? 'مزوّدو الذكاء الاصطناعي ومفاتيح API' : 'AI Providers & API Keys'}</span>
                  </h3>
                  <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                    {isAr
                      ? 'اختر مزوّد الترجمة، واضبط عنوان الخادم أو مفتاح API، ثم اختبر الاتصال.'
                      : 'Select your translation provider, configure endpoint or API key, and test connectivity.'}
                  </p>
                </div>

                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-3">
                  <label
                    htmlFor="settings-provider-select"
                    className="text-xs font-semibold text-studio-primary block"
                  >
                    {isAr ? 'المزوّد النشط' : 'Active Provider'}
                  </label>
                  <select
                    id="settings-provider-select"
                    value={draftProvider}
                    onChange={(e) =>
                      setDraftProvider(e.target.value as TranslationConfig['provider'])
                    }
                    className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-xs text-studio-primary outline-none focus:border-accent-primary"
                  >
                    {PROVIDER_OPTIONS.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.label} {p.local ? (isAr ? '(محلي)' : '(Local)') : (isAr ? '(سحابي)' : '(Cloud)')}
                      </option>
                    ))}
                  </select>
                </div>

                {draftProvider === 'embedded' ? (
                  <div className="rounded-panel border border-accent-primary/35 bg-accent-soft p-4 flex flex-wrap items-center justify-between gap-3">
                    <div className="space-y-0.5">
                      <div className="font-bold text-studio-primary">
                        {isAr ? 'المزوّد المدمج مفعّل' : 'Embedded AI Engine Active'}
                      </div>
                      <p className="text-[11px] text-studio-secondary">
                        {isAr
                          ? 'انتقل إلى قسم المحرك المدمج والعتاد لإدارة بطاقة الرسوميات والنماذج.'
                          : 'Switch to Embedded AI & GPU to configure backend acceleration and models.'}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => setActiveTab('embedded_ai')}
                      className="px-3 py-1.5 rounded-control bg-accent-primary hover:bg-accent-hover text-accent-ink font-semibold text-xs transition-colors"
                    >
                      {isAr ? 'فتح إعدادات المحرك المدمج' : 'Open Embedded AI Settings'}
                    </button>
                  </div>
                ) : (
                  <>
                    <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                      <div className="space-y-1.5 rounded-panel border border-studio-border bg-studio-canvas p-4">
                        <label className="text-xs font-semibold text-studio-primary flex items-center gap-1.5">
                          <Server className="w-3.5 h-3.5 text-accent-primary" aria-hidden="true" />
                          <span>
                            {isAr ? 'رابط الخادم أو البروكسي' : 'Server or Proxy URL'}
                          </span>
                        </label>
                        <input
                          type="text"
                          dir="ltr"
                          value={localEndpoint}
                          onChange={(e) => setLocalEndpoint(e.target.value)}
                          placeholder={
                            DEFAULT_PROVIDER_ENDPOINTS[draftProvider] ||
                            'http://127.0.0.1:1234/v1'
                          }
                          className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-studio-primary font-mono text-xs outline-none focus:border-accent-primary"
                        />
                        <p className="text-[11px] text-studio-secondary">
                          {isAr
                            ? 'يُستخدم مع Ollama و LM Studio و llama.cpp و vLLM أو الروابط المخصصة.'
                            : 'Used for Ollama, LM Studio, llama.cpp, vLLM, or custom endpoints.'}
                        </p>
                      </div>

                      <div className="space-y-1.5 rounded-panel border border-studio-border bg-studio-canvas p-4">
                        <div className="flex items-center justify-between gap-2">
                          <label className="text-xs font-semibold text-studio-primary flex items-center gap-1.5">
                            <Key className="w-3.5 h-3.5 text-accent-primary" aria-hidden="true" />
                            <span>
                              {['ollama', 'lmstudio', 'llamacpp', 'vllm'].includes(draftProvider)
                                ? t('provLocalTokenLabel', {
                                    provider: draftProvider.toUpperCase(),
                                  })
                                : t('provCloudKeyLabel', {
                                    provider: draftProvider.toUpperCase(),
                                  })}
                            </span>
                          </label>
                          {vaultKeyInfo?.configured && (
                            <div className="flex items-center gap-1.5">
                              <span
                                dir="ltr"
                                className="px-1.5 py-0.5 rounded-badge bg-status-success/15 border border-status-success/35 text-status-success text-[11px] font-mono tabular-nums ltr-isolated"
                              >
                                {vaultKeyInfo.masked}
                              </span>
                              <button
                                type="button"
                                onClick={handleDeleteStoredKey}
                                title={t('provDeleteKeyTitle')}
                                className="p-1 rounded-control text-studio-secondary hover:text-status-danger transition-colors"
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          )}
                        </div>
                        <input
                          type="password"
                          dir="ltr"
                          value={localApiKey}
                          onChange={(e) => setLocalApiKey(e.target.value)}
                          placeholder={
                            vaultKeyInfo?.configured
                              ? t('provKeyKeepPlaceholder')
                              : t('provKeyEnterPlaceholder')
                          }
                          className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-studio-primary font-mono text-xs outline-none focus:border-accent-primary"
                        />
                        <p className="text-[11px] text-studio-secondary">
                          {isAr
                            ? 'يُحفظ المفتاح مشفراً داخل خزنة النظام الآمنة ولا يُخزّن كنص صريح.'
                            : 'Keys are stored encrypted in the OS credential vault, never in plain text.'}
                        </p>
                      </div>
                    </div>

                    <div className="space-y-2.5">
                      <button
                        type="button"
                        onClick={handleTest}
                        disabled={isTesting}
                        className="w-full sm:w-auto px-5 py-2.5 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-semibold flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
                      >
                        {isTesting ? <Loader2 className="w-4 h-4 animate-spin" /> : null}
                        <span>
                          {isAr ? 'اختبار الاتصال مع' : 'Test connection to'}{' '}
                          <span dir="ltr" className="ltr-isolated uppercase font-mono">
                            {draftProvider}
                          </span>
                        </span>
                      </button>

                      {testResult && (
                        <div
                          className={`p-3 rounded-control border flex items-center gap-2.5 text-xs ${
                            testResult.connected
                              ? 'bg-status-success/10 border-status-success/35 text-status-success'
                              : 'bg-status-danger/10 border-status-danger/35 text-status-danger'
                          }`}
                        >
                          {testResult.connected ? (
                            <>
                              <Check className="w-4 h-4 shrink-0" />
                              <span className="tabular-nums">
                                {testResult.error ||
                                  (isAr
                                    ? `تم الاتصال بنجاح واكتشاف ${testResult.count || 0} نماذج.`
                                    : `Connected successfully and detected ${testResult.count || 0} models.`)}
                                {typeof testResult.latencyMs === 'number'
                                  ? ` (${testResult.latencyMs} ms)`
                                  : ''}
                              </span>
                            </>
                          ) : (
                            <>
                              <XCircle className="w-4 h-4 shrink-0" />
                              <span className="break-words">
                                {testResult.error ||
                                  (isAr ? 'فشل الاتصال بالمزوّد' : 'Failed to connect to provider')}
                              </span>
                            </>
                          )}
                        </div>
                      )}
                    </div>
                  </>
                )}
              </div>
            )}

            {/* Category 3: Embedded AI & GPU */}
            {activeTab === 'embedded_ai' && (
              <div className="space-y-5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="space-y-1">
                    <h3 className="text-sm font-bold text-studio-primary flex items-center gap-2">
                      <Cpu className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                      <span>{isAr ? 'المحرك المدمج وتسريع العتاد' : 'Embedded AI & GPU Acceleration'}</span>
                    </h3>
                    <p className="text-xs text-studio-secondary">
                      {isAr
                        ? 'يتحرر المحرك تلقائياً بعد 10 دقائق من الخمول لتوفير ذاكرة كرت الشاشة.'
                        : 'The engine unloads automatically after 10 minutes idle to free GPU memory.'}
                    </p>
                  </div>
                  <div className="inline-flex items-center rounded-control border border-studio-border bg-studio-canvas p-0.5">
                    <button
                      type="button"
                      onClick={() => setEmbeddedSubView('setup')}
                      className={`px-3 py-1.5 rounded-control text-xs font-semibold transition-colors ${
                        embeddedSubView === 'setup'
                          ? 'bg-accent-soft text-accent-primary'
                          : 'text-studio-secondary hover:text-studio-primary'
                      }`}
                    >
                      {isAr ? 'الإعداد والعتاد' : 'Setup & GPU'}
                    </button>
                    <button
                      type="button"
                      onClick={() => setEmbeddedSubView('models')}
                      className={`px-3 py-1.5 rounded-control text-xs font-semibold transition-colors flex items-center gap-1.5 ${
                        embeddedSubView === 'models'
                          ? 'bg-accent-soft text-accent-primary'
                          : 'text-studio-secondary hover:text-studio-primary'
                      }`}
                    >
                      <HardDrive className="w-3.5 h-3.5" />
                      <span>{t('localAiTabModels')}</span>
                    </button>
                  </div>
                </div>

                {/* Hardware & GPU Backend Selector Card */}
                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="space-y-0.5">
                      <div className="text-xs font-bold text-studio-primary">
                        {isAr ? 'واجهة تشغيل المحرك المدمج (Backend)' : 'GPU Backend Preference'}
                      </div>
                      <div className="text-[11px] text-studio-secondary flex flex-wrap items-center gap-1.5">
                        <span>{isAr ? 'البطاقة المكتشفة:' : 'Detected GPU:'}</span>
                        <span dir="ltr" className="font-mono text-studio-primary ltr-isolated">
                          {detectedGpuName}
                        </span>
                      </div>
                    </div>

                    <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-badge border border-accent-primary/40 bg-accent-soft text-accent-primary text-[11px] font-semibold">
                      <span className="ltr-isolated">
                        {embeddedBackendPref === 'auto'
                          ? `Auto → ${resolvedBackendLabel}`
                          : resolvedBackendLabel}
                      </span>
                    </span>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
                    {backendOptions.map((opt) => {
                      const active = embeddedBackendPref === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => setEmbeddedBackendPref(opt.id)}
                          aria-pressed={active}
                          className={`text-start p-2.5 rounded-control border transition-colors ${
                            active
                              ? 'border-accent-primary bg-accent-soft text-accent-primary'
                              : 'border-studio-border bg-studio-elevated text-studio-primary hover:border-studio-border-strong'
                          }`}
                        >
                          <div className="font-bold text-xs">{opt.label}</div>
                          <div className="text-[10px] text-studio-secondary mt-0.5 leading-snug">
                            {opt.desc}
                          </div>
                        </button>
                      );
                    })}
                  </div>

                  {engineStatus?.state && (
                    <div className="text-[11px] text-studio-secondary flex items-center gap-2 pt-1 border-t border-studio-border-subtle">
                      <span>{isAr ? 'حالة المحرك:' : 'Engine status:'}</span>
                      <span dir="ltr" className="font-mono text-studio-primary ltr-isolated">
                        {engineStatus.state}
                        {engineStatus.backend ? ` (${engineStatus.backend})` : ''}
                      </span>
                    </div>
                  )}
                </div>

                {embeddedSubView === 'setup' ? (
                  <EmbeddedAiWizard
                    compact
                    onSwitchToCloud={() => {
                      setDraftProvider(config.provider !== 'embedded' ? config.provider : 'gemini');
                      setActiveTab('providers');
                    }}
                    onEngineReady={(id) => syncEmbeddedModelReady(id)}
                  />
                ) : (
                  <ModelManagerPanel
                    onModelActivated={(id) => {
                      syncEmbeddedModelReady(id);
                      setModel(id);
                    }}
                  />
                )}
              </div>
            )}

            {/* Category 4: Translation & Quality */}
            {activeTab === 'translation' && (
              <div className="space-y-5">
                <div className="space-y-1">
                  <h3 className="text-sm font-bold text-studio-primary flex items-center gap-2">
                    <Sparkles className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                    <span>{isAr ? 'الترجمة والجودة' : 'Translation & Quality'}</span>
                  </h3>
                  <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                    {isAr
                      ? 'اضبط النمط الافتراضي للترجمة، وقواعد تنسيق العربية، وتصفية الأغاني واللافتات.'
                      : 'Configure default translation presets, Arabic BiDi formatting, and filtering options.'}
                  </p>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                  <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-2">
                    <label
                      htmlFor="settings-default-preset"
                      className="text-xs font-semibold text-studio-primary block"
                    >
                      {isAr ? 'نمط الترجمة الافتراضي' : 'Default Translation Preset'}
                    </label>
                    <select
                      id="settings-default-preset"
                      value={config.translation_preset || 'balanced'}
                      onChange={(e) =>
                        setTranslationPreset(
                          e.target.value as TranslationPresetId
                        )
                      }
                      className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-xs text-studio-primary outline-none focus:border-accent-primary"
                    >
                      {presets.map((p) => (
                        <option key={p.id} value={p.id}>
                          {isAr ? p.label_ar : p.label_en}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-2">
                    <label
                      htmlFor="settings-style-preset"
                      className="text-xs font-semibold text-studio-primary block"
                    >
                      {isAr ? 'أسلوب الصياغة العربية' : 'Arabic Style Preset'}
                    </label>
                    <select
                      id="settings-style-preset"
                      value={sanitizeStylePreset(config.style_preset)}
                      onChange={(e) => setStylePreset(sanitizeStylePreset(e.target.value))}
                      className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-xs text-studio-primary outline-none focus:border-accent-primary"
                    >
                      {STYLE_PRESET_CHOICES.map((preset) => (
                        <option key={preset.value} value={preset.value}>
                          {isAr ? preset.labelAr : preset.labelEn}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                    <div className="space-y-1">
                      <span className="block text-xs font-semibold text-studio-primary">
                        {isAr ? 'علامة اتجاه عربية (RLM U+200F)' : 'Arabic BiDi RLM Anchor (U+200F)'}
                      </span>
                      <span className="block text-[11px] text-studio-secondary">
                        {isAr
                          ? 'تمنع انقلاب علامات الترقيم والأسماء الإنجليزية داخل الأسطر العربية.'
                          : 'Prevents punctuation and Latin terms from flipping inside Arabic cues.'}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={Boolean(config.bidi_rlm_anchor)}
                      onChange={(e) => setBidiRlmAnchor(e.target.checked)}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>

                  <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                    <div className="space-y-1">
                      <span className="block text-xs font-semibold text-studio-primary">
                        {isAr ? 'تخزين مؤقت للترجمات (Cache)' : 'Translation Cache'}
                      </span>
                      <span className="block text-[11px] text-studio-secondary">
                        {isAr
                          ? 'إعادة استخدام الأسطر المترجمة سابقاً لتسريع العمل وتقليل التكلفة.'
                          : 'Reuse identical translated lines to speed up jobs and save tokens.'}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={config.use_translation_cache !== false}
                      onChange={(e) => setUseTranslationCache(e.target.checked)}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>

                  <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                    <div className="space-y-1">
                      <span className="block text-xs font-semibold text-studio-primary">
                        {isAr ? 'تخطي الأغاني والشارات' : 'Skip Songs'}
                      </span>
                      <span className="block text-[11px] text-studio-secondary">
                        {isAr
                          ? 'ترك أسطر الأغاني بدون ترجمة آلية.'
                          : 'Skip automatic translation for song lyrics cues.'}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={Boolean(config.skip_songs)}
                      onChange={(e) => setSkipSongs(e.target.checked)}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>

                  <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                    <div className="space-y-1">
                      <span className="block text-xs font-semibold text-studio-primary">
                        {isAr ? 'تخطي اللافتات والنصوص على الشاشة' : 'Skip On-Screen Signs'}
                      </span>
                      <span className="block text-[11px] text-studio-secondary">
                        {isAr
                          ? 'تجاهل أسطر اللافتات أثناء الترجمة التلقائية للحوار.'
                          : 'Ignore sign/typesetting lines during automatic dialogue translation.'}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={Boolean(config.skip_signs)}
                      onChange={(e) => setSkipSigns(e.target.checked)}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>
                </div>

                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-2">
                  <label
                    htmlFor="settings-custom-instruction"
                    className="text-xs font-semibold text-studio-primary block"
                  >
                    {isAr ? 'تعليمات إضافية مخصصة للترجمة' : 'Custom Translation Instruction'}
                  </label>
                  <textarea
                    id="settings-custom-instruction"
                    rows={3}
                    value={config.custom_instruction || ''}
                    onChange={(e) => setCustomInstruction(e.target.value)}
                    placeholder={
                      isAr
                        ? 'مثال: استخدم ضمائر رسمية للرئيس وتجنب الكلمات العامية...'
                        : 'Example: Use formal pronouns for executives and avoid slang...'
                    }
                    className="w-full bg-studio-elevated border border-studio-border rounded-control px-3 py-2 text-xs text-studio-primary placeholder:text-studio-muted outline-none focus:border-accent-primary resize-y"
                  />
                </div>
              </div>
            )}

            {/* Category 5: Performance & Hardware */}
            {activeTab === 'performance' && (
              <div className="space-y-5">
                <div className="space-y-1">
                  <h3 className="text-sm font-bold text-studio-primary flex items-center gap-2">
                    <Gauge className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                    <span>{t('provDesktopGpuTitle')}</span>
                  </h3>
                  <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                    {isAr
                      ? 'تحكّم في سلاسة النظام واستراحة كرت الشاشة وأولوية المعالجة أثناء الترجمة المحلية.'
                      : 'Control system smoothness, GPU cooldown, and process priority during local translation.'}
                  </p>
                </div>

                {restartRequired && (
                  <div
                    className={`text-xs text-status-warning bg-status-warning/10 border border-status-warning/35 rounded-control px-3.5 py-2.5 ${arTextClass}`}
                  >
                    {t('provRestartNotice')}
                  </div>
                )}

                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-4">
                  <label className="flex items-start justify-between gap-3 cursor-pointer">
                    <div className="space-y-0.5">
                      <span className="block text-xs font-semibold text-studio-primary">
                        {t('aiGpuSmoothTitle')}
                      </span>
                      <span className="block text-[11px] text-studio-secondary leading-relaxed">
                        {localSmoothPcMode
                          ? t('aiGpuSmoothOn', { ms: localGpuYieldMs })
                          : t('aiGpuSmoothOff')}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={localSmoothPcMode}
                      onChange={(e) => {
                        const enabled = e.target.checked;
                        setLocalSmoothPcMode(enabled);
                        setLocalGpuYieldMs((prev) => (enabled ? (prev >= 60 ? prev : 150) : 0));
                      }}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>

                  <div className="pt-3 border-t border-studio-border-subtle space-y-1.5">
                    <div className="flex items-center justify-between text-[11px] text-studio-secondary">
                      <span>{t('aiGpuYieldLabel')}</span>
                      <span
                        dir="ltr"
                        className="font-mono tabular-nums text-accent-primary ltr-isolated"
                      >
                        {localGpuYieldMs} ms
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={500}
                      step={10}
                      value={Math.min(500, localGpuYieldMs)}
                      onChange={(e) => setLocalGpuYieldMs(parseInt(e.target.value, 10))}
                      className="w-full accent-accent-primary cursor-pointer"
                    />
                    <div className="flex items-center justify-between text-[11px] text-studio-secondary font-mono tabular-nums">
                      <span>{t('aiGpuYieldFast')}</span>
                      <span>{t('aiGpuYieldBalanced')}</span>
                      <span>{t('aiGpuYieldSmooth')}</span>
                    </div>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
                  <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                    <div className="space-y-1">
                      <span className="block text-xs text-studio-primary font-semibold">
                        {t('provDisableHwAccelTitle')}
                      </span>
                      <span className="block text-[11px] text-studio-secondary leading-relaxed">
                        {t('provDisableHwAccelDesc')}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={disableWebviewGpu}
                      onChange={(e) => setDisableWebviewGpu(e.target.checked)}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>

                  <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors">
                    <div className="space-y-1">
                      <span className="block text-xs text-studio-primary font-semibold">
                        {t('provLowPriorityTitle')}
                      </span>
                      <span className="block text-[11px] text-studio-secondary leading-relaxed">
                        {t('provLowPriorityDesc')}
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={lowerBackendPriority}
                      onChange={(e) => setLowerBackendPriority(e.target.checked)}
                      className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0"
                    />
                  </label>
                </div>

                {/* Concurrency & Local Memory Guards */}
                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 space-y-3">
                  <div className="flex items-center gap-2 text-xs font-bold text-studio-primary">
                    <SlidersHorizontal className="w-4 h-4 text-accent-indigo" aria-hidden="true" />
                    <span>{isAr ? 'حدود التوازي والذاكرة' : 'Concurrency & Memory Guards'}</span>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                    <div className="space-y-1">
                      <label className="text-[11px] text-studio-secondary block">
                        {isAr ? 'الطلبات المتزامنة' : 'Concurrency'}
                      </label>
                      <input
                        type="number"
                        min={1}
                        max={8}
                        value={config.concurrency ?? 1}
                        onChange={(e) => setConcurrency(Math.max(1, Math.min(8, Number(e.target.value) || 1)))}
                        className="w-full bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-xs font-mono text-studio-primary outline-none focus:border-accent-primary"
                      />
                    </div>
                    <div className="space-y-1">
                      <label className="text-[11px] text-studio-secondary block">
                        num_batch {isLocalProvider ? '' : (isAr ? '(محلي فقط)' : '(local only)')}
                      </label>
                      <input
                        type="number"
                        min={32}
                        max={2048}
                        step={32}
                        disabled={!isLocalProvider}
                        value={config.local_num_batch ?? 256}
                        onChange={(e) => setLocalNumBatch(Number(e.target.value) || 256)}
                        className="w-full bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-xs font-mono text-studio-primary outline-none focus:border-accent-primary disabled:opacity-50"
                      />
                    </div>
                    <div className="space-y-1">
                      <label className="text-[11px] text-studio-secondary block">
                        num_ctx {isLocalProvider ? (isAr ? '(فارغ = تلقائي)' : '(empty = auto)') : ''}
                      </label>
                      <input
                        type="number"
                        min={512}
                        max={16384}
                        step={512}
                        disabled={!isLocalProvider}
                        value={config.local_num_ctx ?? ''}
                        placeholder="Auto"
                        onChange={(e) => {
                          const raw = e.target.value.trim();
                          setLocalNumCtx(raw === '' ? null : Number(raw));
                        }}
                        className="w-full bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-xs font-mono text-studio-primary outline-none focus:border-accent-primary disabled:opacity-50"
                      />
                    </div>
                  </div>
                </div>
              </div>
            )}

            {/* Category 6: Export & Workspace */}
            {activeTab === 'export_workspace' && (
              <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                {/* App Updates */}
                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 flex flex-col justify-between gap-3">
                  <div className="space-y-2.5">
                    <div className="flex items-center justify-between gap-2 flex-wrap">
                      <div className="space-y-0.5">
                        <div className="flex items-center gap-1.5 text-xs font-bold text-studio-primary">
                          <RefreshCw className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                          <span>{t('updaterSectionTitle')}</span>
                        </div>
                        <div className="text-[11px] text-studio-secondary tabular-nums">
                          {t('updaterCurrentVersion', { version: appVersion })}
                        </div>
                      </div>

                      <button
                        type="button"
                        disabled={isCheckingUpdate}
                        onClick={async () => {
                          setIsCheckingUpdate(true);
                          setUpdateStatus(null);
                          setCopiedUpdateError(false);
                          try {
                            const result = await checkForAppUpdate(false);
                            if (result.status !== 'available' && result.message) {
                              setUpdateStatus({
                                status: result.status,
                                message: result.message,
                                technicalDetail: result.technicalDetail,
                              });
                            }
                          } finally {
                            setIsCheckingUpdate(false);
                          }
                        }}
                        className="py-1.5 px-3 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs disabled:opacity-50"
                      >
                        {isCheckingUpdate ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin text-accent-primary" />
                        ) : (
                          <RefreshCw className="w-3.5 h-3.5 text-accent-primary" />
                        )}
                        <span>{isCheckingUpdate ? t('updaterChecking') : t('updaterCheckBtn')}</span>
                      </button>
                    </div>

                    {updateStatus && (
                      <div
                        className={`p-2.5 rounded-control border text-[11px] space-y-1.5 ${
                          updateStatus.status === 'up_to_date'
                            ? 'bg-status-success/10 border-status-success/35 text-status-success'
                            : updateStatus.status === 'unsupported'
                              ? 'bg-status-warning/10 border-status-warning/35 text-status-warning'
                              : 'bg-status-danger/10 border-status-danger/35 text-status-danger'
                        }`}
                      >
                        <div className="flex items-center gap-1.5">
                          {updateStatus.status === 'up_to_date' ? (
                            <Check className="w-3.5 h-3.5 shrink-0" />
                          ) : updateStatus.status === 'unsupported' ? (
                            <Info className="w-3.5 h-3.5 shrink-0" />
                          ) : (
                            <XCircle className="w-3.5 h-3.5 shrink-0" />
                          )}
                          <span className="break-words">{updateStatus.message}</span>
                        </div>
                        {updateStatus.status === 'error' && updateStatus.technicalDetail && (
                          <details className="pt-1 border-t border-status-danger/30">
                            <summary className="cursor-pointer text-[11px] hover:opacity-80 select-none">
                              {t('updaterTechnicalDetailsToggle')}
                            </summary>
                            <div className="mt-1.5 space-y-1.5">
                              <pre
                                dir="ltr"
                                className="p-2 rounded-control bg-studio-surface border border-status-danger/30 font-mono text-[11px] text-studio-primary whitespace-pre-wrap break-all select-text"
                              >
                                {updateStatus.technicalDetail}
                              </pre>
                              <button
                                type="button"
                                onClick={() => {
                                  if (!updateStatus.technicalDetail) return;
                                  navigator.clipboard
                                    ?.writeText(updateStatus.technicalDetail)
                                    .then(() => {
                                      setCopiedUpdateError(true);
                                      window.setTimeout(() => setCopiedUpdateError(false), 2000);
                                    })
                                    .catch(() => {});
                                }}
                                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control bg-status-danger/15 hover:bg-status-danger/25 border border-status-danger/40 text-[11px] text-studio-primary transition-colors"
                              >
                                {copiedUpdateError ? (
                                  <Check className="w-3 h-3" />
                                ) : (
                                  <Copy className="w-3 h-3" />
                                )}
                                <span>
                                  {copiedUpdateError
                                    ? t('updaterErrorCopied')
                                    : t('updaterCopyErrorBtn')}
                                </span>
                              </button>
                            </div>
                          </details>
                        )}
                      </div>
                    )}
                  </div>
                </div>

                {/* Diagnostics & Support Bundle */}
                <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 flex flex-col justify-between gap-3">
                  <div className="space-y-2.5">
                    <div className="flex items-center gap-1.5 text-xs font-bold text-studio-primary">
                      <Archive className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                      <span>{t('supportBundleTitle')}</span>
                    </div>

                    <div className="text-[11px] text-studio-secondary flex items-center gap-1.5">
                      <span>{isAr ? 'ملف السجل:' : 'Log file:'}</span>
                      <code
                        dir="ltr"
                        className="px-1.5 py-0.5 rounded bg-studio-elevated border border-studio-border font-mono text-studio-primary ltr-isolated"
                      >
                        logs/subnova.log
                      </code>
                    </div>

                    {systemHealth &&
                      (!systemHealth.ffmpeg.available || !systemHealth.ffprobe.available) && (
                        <div className="p-2.5 rounded-control bg-status-warning/10 border border-status-warning/35 flex items-start gap-2 text-[11px] text-status-warning">
                          <Info className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                          <span className="break-words">
                            {locale === 'ar'
                              ? systemHealth.ffmpeg.action_hint_ar ||
                                systemHealth.ffprobe.action_hint_ar ||
                                t('onboardingFfmpegNoticeFallback')
                              : systemHealth.ffmpeg.action_hint_en ||
                                systemHealth.ffprobe.action_hint_en ||
                                t('onboardingFfmpegNoticeFallback')}
                          </span>
                        </div>
                      )}

                    <div className="flex items-center gap-2 flex-wrap">
                      <button
                        type="button"
                        disabled={isExportingBundle}
                        onClick={async () => {
                          setIsExportingBundle(true);
                          try {
                            const report = await api.exportSupportBundle();
                            setBundleReport(report);
                            useToastStore
                              .getState()
                              .addToast('success', `${t('supportBundleSaved')}: ${report.filename}`);
                          } catch (e: unknown) {
                            const msg =
                              e instanceof Error
                                ? e.message
                                : isAr
                                  ? 'تعذر تصدير حزمة الدعم'
                                  : 'Failed to export support bundle';
                            useToastStore.getState().addToast('error', msg);
                          } finally {
                            setIsExportingBundle(false);
                          }
                        }}
                        className="flex-1 min-w-[160px] py-2 px-3 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
                      >
                        {isExportingBundle ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        ) : (
                          <Archive className="w-3.5 h-3.5 text-accent-primary" />
                        )}
                        <span>
                          {isExportingBundle ? t('supportBundleExporting') : t('supportBundleBtn')}
                        </span>
                      </button>

                      {onOpenOnboarding && (
                        <button
                          type="button"
                          onClick={() => {
                            handleCancel();
                            onOpenOnboarding();
                          }}
                          className="py-2 px-3 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                        >
                          <Wand2 className="w-3.5 h-3.5 text-accent-primary" />
                          <span>{t('rerunOnboardingBtn')}</span>
                        </button>
                      )}
                    </div>

                    {bundleReport && (
                      <div className="p-2.5 rounded-control bg-status-success/10 border border-status-success/35 text-[11px] text-status-success space-y-1.5">
                        <div className="flex items-center justify-between gap-2 flex-wrap">
                          <span className="font-medium">{t('supportBundleSaved')}</span>
                          <button
                            type="button"
                            onClick={() =>
                              api.openInExplorer(bundleReport.bundle_path).catch(() => {})
                            }
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control bg-status-success/20 hover:bg-status-success/30 text-studio-primary transition-colors"
                          >
                            <FolderOpen className="w-3 h-3" />
                            <span>{t('supportBundleOpenFolder')}</span>
                          </button>
                        </div>
                        <div className="font-mono text-[11px] text-studio-primary break-all ltr-isolated" dir="ltr">
                          {bundleReport.bundle_path}
                        </div>
                      </div>
                    )}
                  </div>
                </div>

                {/* Open Source (GPLv3) & Support */}
                <div className="lg:col-span-2 rounded-panel border border-studio-border bg-studio-canvas p-4 flex flex-col gap-3">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5 text-xs font-bold text-studio-primary">
                      <Heart className="w-4 h-4 text-status-danger" aria-hidden="true" />
                      <span>{t('settingsOpenSourceTitle')}</span>
                    </div>
                    <span className="px-2.5 py-0.5 rounded-badge bg-studio-elevated border border-studio-border text-[11px] text-studio-secondary font-medium shrink-0">
                      {t('settingsLicenseBadge')}
                    </span>
                  </div>

                  <p className={`text-xs text-studio-secondary leading-relaxed ${arTextClass}`}>
                    {t('settingsOpenSourceDesc')}
                  </p>

                  <div className="flex items-center gap-2 flex-wrap">
                    {onOpenSupportModal && (
                      <button
                        type="button"
                        onClick={() => {
                          handleCancel();
                          onOpenSupportModal();
                        }}
                        className="py-1.5 px-3 rounded-control bg-status-danger/15 hover:bg-status-danger/25 border border-status-danger/35 text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                      >
                        <Heart className="w-3.5 h-3.5 text-status-danger" />
                        <span>{t('settingsSupportProjectBtn')}</span>
                      </button>
                    )}

                    <button
                      type="button"
                      onClick={async () => {
                        const ok = await openExternalLink(SUPPORT_LINKS.github);
                        if (!ok) {
                          useToastStore.getState().addToast('error', t('supportLinkOpenFailed'));
                        }
                      }}
                      className="py-1.5 px-3 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                    >
                      <GitBranch className="w-3.5 h-3.5 text-studio-secondary" />
                      <span>{t('settingsViewGithubBtn')}</span>
                      <ExternalLink className="w-3 h-3 text-studio-muted" />
                    </button>

                    <button
                      type="button"
                      onClick={async () => {
                        const ok = await openExternalLink(SUPPORT_LINKS.githubReleases);
                        if (!ok) {
                          useToastStore.getState().addToast('error', t('supportLinkOpenFailed'));
                        }
                      }}
                      className="py-1.5 px-3 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                    >
                      <Tag className="w-3.5 h-3.5 text-studio-secondary" />
                      <span>{t('settingsReleasesBtn')}</span>
                      <ExternalLink className="w-3 h-3 text-studio-muted" />
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Sticky Footer */}
        <div className="shrink-0 flex items-center justify-end gap-2 px-4 sm:px-5 py-3 border-t border-studio-border bg-studio-elevated">
          <button
            type="button"
            onClick={handleCancel}
            className="px-3.5 py-2 rounded-control hover:bg-studio-hover text-studio-secondary hover:text-studio-primary text-xs transition-colors"
          >
            {t('provCancelBtn')}
          </button>
          <button
            type="button"
            onClick={handleSave}
            disabled={isSaving}
            className="px-4 py-2 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-50 text-accent-ink font-bold text-xs transition-colors shadow-sm flex items-center gap-1.5"
          >
            <Save className="w-3.5 h-3.5" />
            <span>{t('provSaveBtn')}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
