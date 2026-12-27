import React, { useState, useEffect, useCallback, useRef } from 'react';
import { DEFAULT_PROVIDER_ENDPOINTS, useSettingsStore } from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { getCurrentAppVersion, checkForAppUpdate, UNKNOWN_APP_VERSION } from '../../services/updater';
import { SupportBundleReport, SystemHealth } from '../../core/types';
import { SUPPORT_LINKS, openExternalLink } from '../../core/links';
import { EmbeddedAiWizard } from '../local-ai/EmbeddedAiWizard';
import { ModelManagerPanel } from '../local-ai/ModelManagerPanel';
import {
  Archive,
  Check,
  ChevronDown,
  Copy,
  Cpu,
  ExternalLink,
  FolderOpen,
  GitBranch,
  HardDrive,
  Heart,
  Info,
  Key,
  Loader2,
  RefreshCw,
  Save,
  Server,
  Settings,
  SlidersHorizontal,
  Tag,
  Trash2,
  Wand2,
  Wrench,
  X,
  XCircle,
} from 'lucide-react';

export type ProviderSettingsTab = 'provider' | 'models' | 'performance' | 'advanced';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onOpenOnboarding?: () => void;
  onOpenSupportModal?: () => void;
}

const VALID_TABS: ProviderSettingsTab[] = ['provider', 'models', 'performance', 'advanced'];

function parseSettingsTab(value: unknown): ProviderSettingsTab | null {
  if (typeof value === 'string' && (VALID_TABS as string[]).includes(value)) {
    return value as ProviderSettingsTab;
  }
  if (value && typeof value === 'object' && 'tab' in value) {
    const tab = (value as { tab?: unknown }).tab;
    if (typeof tab === 'string' && (VALID_TABS as string[]).includes(tab)) {
      return tab as ProviderSettingsTab;
    }
  }
  return null;
}

export const ProviderSettingsModal: React.FC<Props> = ({
  isOpen,
  onClose,
  onOpenOnboarding,
  onOpenSupportModal,
}) => {
  const { locale, t } = useI18nStore();
  const isAr = locale === 'ar';
  const arTextClass = isAr ? 'arabic-text' : '';
  const {
    config,
    apiKeys,
    endpoints,
    reducedVisualEffects,
    setProvider,
    setModel,
    setEndpointUrl,
    setApiKey,
    setAvailableModels,
    setAvailableModelDetails,
    setReducedVisualEffects,
    setSmoothPcMode,
    setGpuYieldMs,
  } = useSettingsStore();

  const currentProviderKey = apiKeys[config.provider] ?? config.api_key ?? '';
  const currentProviderEndpoint = endpoints[config.provider] ?? config.endpoint_url ?? '';

  const [activeTab, setActiveTab] = useState<ProviderSettingsTab>('provider');
  const [draftProvider, setDraftProvider] = useState(config.provider);
  const wasOpenRef = useRef(false);
  const draftEmbeddedModelRef = useRef<string | null>(null);
  const initialSnapshotRef = useRef<{
    provider: typeof config.provider;
    model: string;
    endpoint_url: string;
  } | null>(null);
  const [localEndpoint, setLocalEndpoint] = useState(currentProviderEndpoint);
  const [localApiKey, setLocalApiKey] = useState(currentProviderKey);
  const [disableWebviewGpu, setDisableWebviewGpu] = useState(true);
  const [lowerBackendPriority, setLowerBackendPriority] = useState(true);
  const [localReducedFx, setLocalReducedFx] = useState(reducedVisualEffects);
  const [localSmoothPcMode, setLocalSmoothPcMode] = useState(config.smooth_pc_mode !== false);
  const [localGpuYieldMs, setLocalGpuYieldMs] = useState(config.gpu_yield_ms ?? 150);
  const [showAdvancedHardware, setShowAdvancedHardware] = useState(false);
  const [restartRequired, setRestartRequired] = useState(false);
  const [vaultKeyInfo, setVaultKeyInfo] = useState<{ configured: boolean; masked: string } | null>(null);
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

  const syncEmbeddedModelReady = useCallback(
    (modelId: string) => {
      const store = useSettingsStore.getState();
      setDraftProvider('embedded');
      draftEmbeddedModelRef.current = modelId;
      if (store.config.provider === 'embedded') {
        store.setModel(modelId);
      }
      if (!store.availableModels.includes(modelId)) {
        store.setAvailableModels([...store.availableModels, modelId]);
      }
    },
    []
  );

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

  // Listen for custom events to jump straight to a specific tab
  useEffect(() => {
    const onTabEvent = (e: Event) => {
      const detail = (e as CustomEvent).detail;
      const nextTab = parseSettingsTab(detail);
      if (nextTab) {
        setActiveTab(nextTab);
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
      setShowAdvancedHardware(false);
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
      // Never delete a saved DPAPI vault key just because the password input was left blank!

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

  const tabs: Array<{ id: ProviderSettingsTab; label: string; icon: React.ReactNode }> = [
    {
      id: 'provider',
      label: isAr ? 'المزوّد والمحرك' : 'Provider & Engine',
      icon: <Server className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    {
      id: 'models',
      label: t('localAiTabModels'),
      icon: <HardDrive className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    {
      id: 'performance',
      label: isAr ? 'الترجمة والدفعات' : 'Performance & GPU',
      icon: <SlidersHorizontal className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
    {
      id: 'advanced',
      label: isAr ? 'إعدادات متقدمة' : 'Advanced',
      icon: <Wrench className="w-4 h-4 shrink-0" aria-hidden="true" />,
    },
  ];

  return (
    <div
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-2 sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="provider-settings-modal-title"
      onClick={() => {
        if (!isSaving) handleCancel();
      }}
    >
      <div
        className="w-full max-w-full sm:max-w-4xl max-h-[92dvh] flex flex-col bg-studio-elevated border border-studio-border rounded-panel shadow-2xl overflow-hidden text-studio-primary"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Sticky Header */}
        <div className="shrink-0 border-b border-studio-border bg-studio-surface">
          <div className="flex items-center justify-between px-4 sm:px-5 py-3">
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
            <button
              type="button"
              onClick={handleCancel}
              aria-label={isAr ? 'إغلاق الإعدادات' : 'Close settings'}
              className="p-2 min-h-[44px] min-w-[44px] sm:min-h-0 sm:min-w-0 flex items-center justify-center rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          {/* 4 Navigation Tabs */}
          <div
            role="tablist"
            aria-label={isAr ? 'أقسام الإعدادات' : 'Settings sections'}
            className="grid grid-cols-2 sm:grid-cols-4 gap-1.5 px-4 sm:px-5 pb-3"
          >
            {tabs.map((tab) => {
              const selected = activeTab === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  role="tab"
                  aria-selected={selected}
                  onClick={() => setActiveTab(tab.id)}
                  className={`flex items-center justify-center gap-2 rounded-control px-3 py-2 min-h-[44px] sm:min-h-0 text-xs font-semibold transition-colors ${
                    selected
                      ? 'bg-accent-soft text-accent-primary border border-accent-primary/40 shadow-sm'
                      : 'text-studio-secondary border border-transparent hover:bg-studio-hover hover:text-studio-primary'
                  }`}
                >
                  {tab.icon}
                  <span className="truncate">{tab.label}</span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Single Clean Scroll Body */}
        <div className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden p-4 sm:p-5 text-xs text-studio-primary bg-studio-surface">
          {/* Tab 1: المزوّد والمحرك */}
          {activeTab === 'provider' && (
            <div className="space-y-5">
              {draftProvider === 'embedded' ? (
                <EmbeddedAiWizard
                  onSwitchToCloud={() =>
                    setDraftProvider(config.provider !== 'embedded' ? config.provider : 'gemini')
                  }
                  onEngineReady={(id) => syncEmbeddedModelReady(id)}
                />
              ) : (
                <div className="space-y-5">
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-panel border border-studio-border bg-studio-canvas p-4">
                    <div className="space-y-0.5">
                      <h3 className="text-sm font-bold text-studio-primary">
                        {isAr ? 'المزوّد النشط حالياً:' : 'Active provider:'}{' '}
                        <span dir="ltr" className="ltr-isolated font-mono text-accent-primary uppercase">
                          {draftProvider}
                        </span>
                      </h3>
                      <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                        {isAr
                          ? 'اضبط عنوان الخادم أو مفتاح API واختبر الاتصال قبل البدء بالترجمة.'
                          : 'Configure the server URL or API key and test the connection before translating.'}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => setDraftProvider('embedded')}
                      className="inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-0 rounded-control border border-accent-primary/40 bg-accent-soft px-3 py-1.5 text-xs font-semibold text-accent-primary hover:bg-accent-primary/25 transition-colors"
                    >
                      <Cpu className="w-3.5 h-3.5" aria-hidden="true" />
                      <span>
                        {isAr
                          ? 'التبديل إلى المحرك المدمج'
                          : 'Switch to Embedded Engine'}
                      </span>
                    </button>
                  </div>

                  <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                    <div className="space-y-1.5 rounded-panel border border-studio-border bg-studio-canvas p-4">
                      <label className="text-xs font-semibold text-studio-primary flex items-center gap-1.5">
                        <Server className="w-3.5 h-3.5 text-accent-primary" aria-hidden="true" />
                        <span>
                          {isAr
                            ? 'رابط الخادم المحلي أو البروكسي'
                            : 'Local Server or Proxy URL'}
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
                          ? 'يُستخدم مع Ollama و LM Studio و llama.cpp و vLLM أو روابط البروكسي المخصصة.'
                          : 'Used for Ollama, LM Studio, llama.cpp, vLLM, or custom proxy endpoints.'}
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
                            <span dir="ltr" className="px-1.5 py-0.5 rounded-badge bg-status-success/15 border border-status-success/35 text-status-success text-[11px] font-mono tabular-nums ltr-isolated">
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

                  {/* Test Connection Button & Result */}
                  <div className="space-y-2.5">
                    <button
                      type="button"
                      onClick={handleTest}
                      disabled={isTesting}
                      className="w-full sm:w-auto px-5 py-2.5 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-semibold flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
                    >
                      {isTesting ? <Loader2 className="w-4 h-4 animate-spin" /> : null}
                      <span>
                        {isAr ? 'اختبار الاتصال مع' : 'Test connection to'}{' '}
                        <span dir="ltr" className="ltr-isolated uppercase font-mono">{draftProvider}</span>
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
                            <Check className="w-4 h-4 text-status-success shrink-0" />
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
                            <XCircle className="w-4 h-4 text-status-danger shrink-0" />
                            <span className="break-words">
                              {testResult.error ||
                                (isAr
                                  ? 'فشل الاتصال بالمزوّد'
                                  : 'Failed to connect to provider')}
                            </span>
                          </>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}

          {/* Tab 2: إدارة النماذج */}
          {activeTab === 'models' && (
            <ModelManagerPanel
              onModelActivated={(id) => {
                syncEmbeddedModelReady(id);
                setModel(id);
              }}
            />
          )}

          {/* Tab 3: الترجمة والدفعات */}
          {activeTab === 'performance' && (
            <div className="space-y-4">
              <div className="space-y-1">
                <h3 className="text-sm font-bold text-studio-primary flex items-center gap-2">
                  <Cpu className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                  <span>{t('provDesktopGpuTitle')}</span>
                </h3>
                <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                  {isAr
                    ? 'تحكّم في استهلاك بطاقة الرسوميات وأولوية المعالجة والمؤثرات البصرية للحفاظ على سلاسة النظام أثناء الترجمة المحلية.'
                    : 'Control GPU usage, process priority, and visual effects to keep your system responsive during local translation.'}
                </p>
              </div>

              {restartRequired && (
                <div className={`text-xs text-status-warning bg-status-warning/10 border border-status-warning/35 rounded-control px-3.5 py-2.5 ${arTextClass}`}>
                  {t('provRestartNotice')}
                </div>
              )}

              <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5">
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
                    className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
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
                    className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
                  />
                </label>

                <label className="flex items-start justify-between gap-3 bg-studio-canvas border border-studio-border rounded-panel p-4 cursor-pointer hover:border-studio-border-strong transition-colors lg:col-span-2">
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
                    className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
                  />
                </label>
              </div>

              {/* Collapsible Performance & Hardware (Advanced) — Collapsed by default */}
              <div className="rounded-panel border border-studio-border bg-studio-canvas overflow-hidden">
                <button
                  type="button"
                  onClick={() => setShowAdvancedHardware((prev) => !prev)}
                  aria-expanded={showAdvancedHardware}
                  className="w-full flex items-center justify-between gap-3 px-4 py-3 min-h-[44px] sm:min-h-0 text-start hover:bg-studio-hover/60 transition-colors"
                >
                  <div className="flex items-center gap-2 text-xs font-bold text-studio-primary">
                    <SlidersHorizontal className="w-4 h-4 text-accent-indigo shrink-0" aria-hidden="true" />
                    <span>
                      {isAr ? 'الأداء والعتاد (متقدم)' : 'Performance & Hardware (Advanced)'}
                    </span>
                  </div>
                  <ChevronDown
                    className={`w-4 h-4 text-studio-secondary shrink-0 transition-transform duration-150 ${
                      showAdvancedHardware ? '' : '-rotate-90 rtl:rotate-90'
                    }`}
                    aria-hidden="true"
                  />
                </button>

                {showAdvancedHardware && (
                  <div className="p-4 pt-3 border-t border-studio-border-subtle space-y-4">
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
                          setLocalGpuYieldMs((prev) =>
                            enabled ? (prev >= 60 ? prev : 150) : 0
                          );
                        }}
                        className="mt-0.5 rounded border-studio-border bg-studio-elevated accent-accent-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
                      />
                    </label>

                    <div className="pt-3 border-t border-studio-border-subtle space-y-1.5">
                      <div className="flex items-center justify-between text-[11px] text-studio-secondary">
                        <span>{t('aiGpuYieldLabel')}</span>
                        <span dir="ltr" className="font-mono tabular-nums text-accent-primary ltr-isolated">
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
                )}
              </div>
            </div>
          )}

          {/* Tab 4: إعدادات متقدمة */}
          {activeTab === 'advanced' && (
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
                      className="py-1.5 px-3 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs disabled:opacity-50"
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
                          <Check className="w-3.5 h-3.5 shrink-0 text-status-success" />
                        ) : updateStatus.status === 'unsupported' ? (
                          <Info className="w-3.5 h-3.5 shrink-0 text-status-warning" />
                        ) : (
                          <XCircle className="w-3.5 h-3.5 shrink-0 text-status-danger" />
                        )}
                        <span className="break-words">{updateStatus.message}</span>
                      </div>
                      {updateStatus.status === 'error' && updateStatus.technicalDetail && (
                        <details className="pt-1 border-t border-status-danger/30">
                          <summary className="cursor-pointer text-[11px] text-status-danger hover:opacity-80 select-none">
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
                              className="inline-flex items-center gap-1 px-2.5 py-1 min-h-[36px] sm:min-h-0 rounded-control bg-status-danger/15 hover:bg-status-danger/25 border border-status-danger/40 text-[11px] text-studio-primary transition-colors"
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

              {/* Diagnostics, Support Bundle & Setup Wizard */}
              <div className="rounded-panel border border-studio-border bg-studio-canvas p-4 flex flex-col justify-between gap-3">
                <div className="space-y-2.5">
                  <div className="flex items-center gap-1.5 text-xs font-bold text-studio-primary">
                    <Archive className="w-4 h-4 text-accent-primary" aria-hidden="true" />
                    <span>{t('supportBundleTitle')}</span>
                  </div>

                  {systemHealth &&
                    (!systemHealth.ffmpeg.available || !systemHealth.ffprobe.available) && (
                      <div className="p-2.5 rounded-control bg-status-warning/10 border border-status-warning/35 flex items-start gap-2 text-[11px] text-status-warning">
                        <Info className="w-3.5 h-3.5 text-status-warning shrink-0 mt-0.5" />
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
                      className="flex-1 min-w-[160px] py-2 px-3 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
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
                        className="py-2 px-3 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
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
                          className="inline-flex items-center gap-1 px-2.5 py-1 min-h-[36px] sm:min-h-0 rounded-control bg-status-success/20 hover:bg-status-success/30 text-studio-primary transition-colors"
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
                      className="py-1.5 px-3 min-h-[44px] sm:min-h-0 rounded-control bg-status-danger/15 hover:bg-status-danger/25 border border-status-danger/35 text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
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
                    className="py-1.5 px-3 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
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
                    className="py-1.5 px-3 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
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

        {/* Sticky Footer */}
        <div className="shrink-0 flex items-center justify-end gap-2 px-4 sm:px-5 py-3 border-t border-studio-border bg-studio-elevated">
          <button
            type="button"
            onClick={handleCancel}
            className="px-3.5 py-2 min-h-[44px] sm:min-h-0 rounded-control hover:bg-studio-hover text-studio-secondary hover:text-studio-primary text-xs transition-colors"
          >
            {t('provCancelBtn')}
          </button>
          <button
            type="button"
            onClick={handleSave}
            disabled={isSaving}
            className="px-4 py-2 min-h-[44px] sm:min-h-0 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-50 text-accent-ink font-bold text-xs transition-colors shadow-sm flex items-center gap-1.5"
          >
            <Save className="w-3.5 h-3.5" />
            <span>{t('provSaveBtn')}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
