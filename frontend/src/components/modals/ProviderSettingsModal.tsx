import React, { useState, useEffect, useCallback } from 'react';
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
  } = useSettingsStore();

  const currentProviderKey = apiKeys[config.provider] ?? config.api_key ?? '';
  const currentProviderEndpoint = endpoints[config.provider] ?? config.endpoint_url ?? '';

  const [activeTab, setActiveTab] = useState<ProviderSettingsTab>('provider');
  const [localEndpoint, setLocalEndpoint] = useState(currentProviderEndpoint);
  const [localApiKey, setLocalApiKey] = useState(currentProviderKey);
  const [disableWebviewGpu, setDisableWebviewGpu] = useState(true);
  const [lowerBackendPriority, setLowerBackendPriority] = useState(true);
  const [localReducedFx, setLocalReducedFx] = useState(reducedVisualEffects);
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
      store.setProvider('embedded');
      store.setModel(modelId);
      if (!store.availableModels.includes(modelId)) {
        store.setAvailableModels([...store.availableModels, modelId]);
      }
    },
    []
  );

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
    if (isOpen) {
      const activeKey = apiKeys[config.provider] ?? config.api_key ?? '';
      const activeEndpoint = endpoints[config.provider] ?? config.endpoint_url ?? '';
      setLocalEndpoint(activeEndpoint);
      setLocalApiKey(activeKey);
      setLocalReducedFx(reducedVisualEffects);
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
      api
        .getProviderKeys()
        .then((res) => {
          const info = res.keys?.[config.provider.toLowerCase()] || null;
          setVaultKeyInfo(info?.configured ? info : null);
        })
        .catch(() => setVaultKeyInfo(null));
    }
  }, [config.provider, config.endpoint_url, config.api_key, apiKeys, endpoints, reducedVisualEffects, isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isSaving) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, isSaving, onClose]);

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
      stage: t('provTestingStage', { provider: config.provider.toUpperCase() }),
      percent: null,
      mode: 'background',
      cancellable: false,
    });
    try {
      const res = await api.testConnection(config.provider, trimmedEndpoint, trimmedKey);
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
      await api.deleteProviderKey(config.provider);
      setApiKey('');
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
      if (config.provider !== 'embedded') {
        setEndpointUrl(trimmedEndpoint);
      }
      setReducedVisualEffects(localReducedFx);

      if (trimmedKey && config.provider !== 'embedded') {
        setApiKey(trimmedKey);
        await api.saveProviderKey(config.provider, trimmedKey);
      }
      // Never delete a saved DPAPI vault key just because the password input was left blank!

      const saved = await api.updateDesktopPrefs({
        disable_webview_gpu: disableWebviewGpu,
        lower_backend_priority: lowerBackendPriority,
      });
      setRestartRequired(Boolean(saved.restart_required));
      window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
      useToastStore.getState().addToast('success', t('provSettingsSaved'));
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
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-3 sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="provider-settings-modal-title"
      onClick={() => {
        if (!isSaving) onClose();
      }}
    >
      <div
        className="w-[95vw] max-w-4xl max-h-[90vh] flex flex-col bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl overflow-hidden text-slate-100"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Sticky Header */}
        <div className="shrink-0 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center justify-between px-5 py-3.5">
            <div className="flex items-center gap-2.5">
              <Settings className="w-5 h-5 text-brand-primary shrink-0" aria-hidden="true" />
              <div>
                <h2
                  id="provider-settings-modal-title"
                  className="text-base font-bold text-slate-100"
                >
                  {t('provModalTitle')}
                </h2>
              </div>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label={isAr ? 'إغلاق الإعدادات' : 'Close settings'}
              className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-obsidian-hover transition-colors"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          {/* 4 Navigation Tabs */}
          <div
            role="tablist"
            aria-label={isAr ? 'أقسام الإعدادات' : 'Settings sections'}
            className="grid grid-cols-2 sm:grid-cols-4 gap-1 px-5 pb-3"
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
                  className={`flex items-center justify-center gap-2 rounded-lg px-3 py-2 text-xs font-semibold transition-colors ${
                    selected
                      ? 'bg-obsidian-canvas text-brand-primary border border-brand-primary/40 shadow-sm'
                      : 'text-slate-400 border border-transparent hover:bg-obsidian-canvas/50 hover:text-slate-200'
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
        <div className="flex-1 min-h-0 overflow-y-auto p-5 text-xs text-slate-300">
          {/* Tab 1: المزوّد والمحرك */}
          {activeTab === 'provider' && (
            <div className="space-y-5">
              {config.provider === 'embedded' ? (
                <EmbeddedAiWizard
                  onSwitchToCloud={() => setProvider('gemini')}
                  onEngineReady={(id) => syncEmbeddedModelReady(id)}
                />
              ) : (
                <div className="space-y-5">
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-obsidian-border bg-obsidian-canvas p-4">
                    <div className="space-y-0.5">
                      <h3 className="text-sm font-bold text-slate-100">
                        {isAr ? 'المزوّد النشط حالياً:' : 'Active provider:'}{' '}
                        <span className="ltr-isolated text-brand-primary uppercase">
                          {config.provider}
                        </span>
                      </h3>
                      <p className={`text-xs text-slate-400 ${arTextClass}`}>
                        {isAr
                          ? 'اضبط عنوان الخادم أو مفتاح API واختبر الاتصال قبل البدء بالترجمة.'
                          : 'Configure the server URL or API key and test the connection before translating.'}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => setProvider('embedded')}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-brand-primary/40 bg-brand-primary/15 px-3 py-1.5 text-xs font-semibold text-brand-primary hover:bg-brand-primary/25 transition-colors"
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
                    <div className="space-y-1.5 rounded-xl border border-obsidian-border bg-obsidian-canvas/70 p-4">
                      <label className="text-xs font-semibold text-slate-200 flex items-center gap-1.5">
                        <Server className="w-3.5 h-3.5 text-brand-primary" aria-hidden="true" />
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
                          DEFAULT_PROVIDER_ENDPOINTS[config.provider] ||
                          'http://127.0.0.1:1234/v1'
                        }
                        className="w-full bg-obsidian-card border border-obsidian-border rounded-lg px-3 py-2 text-slate-100 font-mono text-xs outline-none focus:border-brand-primary"
                      />
                      <p className="text-[11px] text-slate-400">
                        {isAr
                          ? 'يُستخدم مع Ollama و LM Studio و llama.cpp و vLLM أو روابط البروكسي المخصصة.'
                          : 'Used for Ollama, LM Studio, llama.cpp, vLLM, or custom proxy endpoints.'}
                      </p>
                    </div>

                    <div className="space-y-1.5 rounded-xl border border-obsidian-border bg-obsidian-canvas/70 p-4">
                      <div className="flex items-center justify-between gap-2">
                        <label className="text-xs font-semibold text-slate-200 flex items-center gap-1.5">
                          <Key className="w-3.5 h-3.5 text-brand-primary" aria-hidden="true" />
                          <span>
                            {['ollama', 'lmstudio', 'llamacpp', 'vllm'].includes(config.provider)
                              ? t('provLocalTokenLabel', {
                                  provider: config.provider.toUpperCase(),
                                })
                              : t('provCloudKeyLabel', {
                                  provider: config.provider.toUpperCase(),
                                })}
                          </span>
                        </label>
                        {vaultKeyInfo?.configured && (
                          <div className="flex items-center gap-1.5">
                            <span className="px-1.5 py-0.5 rounded bg-emerald-950/60 border border-emerald-700/40 text-emerald-300 text-[10px] font-mono ltr-isolated">
                              {vaultKeyInfo.masked}
                            </span>
                            <button
                              type="button"
                              onClick={handleDeleteStoredKey}
                              title={t('provDeleteKeyTitle')}
                              className="p-0.5 rounded text-slate-400 hover:text-rose-400 transition-colors"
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
                        className="w-full bg-obsidian-card border border-obsidian-border rounded-lg px-3 py-2 text-slate-100 font-mono text-xs outline-none focus:border-brand-primary"
                      />
                      <p className="text-[11px] text-slate-400">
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
                      className="w-full sm:w-auto px-5 py-2.5 rounded-lg bg-obsidian-hover hover:bg-slate-800 border border-obsidian-border text-slate-100 font-semibold flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
                    >
                      {isTesting ? <Loader2 className="w-4 h-4 animate-spin" /> : null}
                      <span>
                        {isAr ? 'اختبار الاتصال مع' : 'Test connection to'}{' '}
                        <span className="ltr-isolated uppercase">{config.provider}</span>
                      </span>
                    </button>

                    {testResult && (
                      <div
                        className={`p-3 rounded-lg border flex items-center gap-2.5 text-xs ${
                          testResult.connected
                            ? 'bg-emerald-950/60 border-emerald-800/40 text-emerald-200'
                            : 'bg-rose-950/60 border-rose-800/40 text-rose-200'
                        }`}
                      >
                        {testResult.connected ? (
                          <>
                            <Check className="w-4 h-4 text-emerald-400 shrink-0" />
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
                            <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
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
                <h3 className="text-sm font-bold text-slate-100 flex items-center gap-2">
                  <Cpu className="w-4 h-4 text-brand-primary" aria-hidden="true" />
                  <span>{t('provDesktopGpuTitle')}</span>
                </h3>
                <p className={`text-xs text-slate-400 ${arTextClass}`}>
                  {isAr
                    ? 'تحكّم في استهلاك بطاقة الرسوميات وأولوية المعالجة والمؤثرات البصرية للحفاظ على سلاسة النظام أثناء الترجمة المحلية.'
                    : 'Control GPU usage, process priority, and visual effects to keep your system responsive during local translation.'}
                </p>
              </div>

              {restartRequired && (
                <div className={`text-xs text-amber-200 bg-amber-950/40 border border-amber-500/35 rounded-lg px-3.5 py-2.5 ${arTextClass}`}>
                  {t('provRestartNotice')}
                </div>
              )}

              <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5">
                <label className="flex items-start justify-between gap-3 bg-obsidian-canvas border border-obsidian-border rounded-xl p-4 cursor-pointer hover:border-obsidian-subtle transition-colors">
                  <div className="space-y-1">
                    <span className="block text-xs text-slate-100 font-semibold">
                      {t('provDisableHwAccelTitle')}
                    </span>
                    <span className="block text-[11px] text-slate-400 leading-relaxed">
                      {t('provDisableHwAccelDesc')}
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    checked={disableWebviewGpu}
                    onChange={(e) => setDisableWebviewGpu(e.target.checked)}
                    className="mt-0.5 rounded border-obsidian-border bg-obsidian-hover text-brand-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
                  />
                </label>

                <label className="flex items-start justify-between gap-3 bg-obsidian-canvas border border-obsidian-border rounded-xl p-4 cursor-pointer hover:border-obsidian-subtle transition-colors">
                  <div className="space-y-1">
                    <span className="block text-xs text-slate-100 font-semibold">
                      {t('provLowPriorityTitle')}
                    </span>
                    <span className="block text-[11px] text-slate-400 leading-relaxed">
                      {t('provLowPriorityDesc')}
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    checked={lowerBackendPriority}
                    onChange={(e) => setLowerBackendPriority(e.target.checked)}
                    className="mt-0.5 rounded border-obsidian-border bg-obsidian-hover text-brand-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
                  />
                </label>

                <label className="flex items-start justify-between gap-3 bg-obsidian-canvas border border-obsidian-border rounded-xl p-4 cursor-pointer hover:border-obsidian-subtle transition-colors lg:col-span-2">
                  <div className="space-y-1">
                    <span className="block text-xs text-slate-100 font-semibold">
                      {t('provLowMotionTitle')}
                    </span>
                    <span className="block text-[11px] text-slate-400 leading-relaxed">
                      {t('provLowMotionDesc')}
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    checked={localReducedFx}
                    onChange={(e) => setLocalReducedFx(e.target.checked)}
                    className="mt-0.5 rounded border-obsidian-border bg-obsidian-hover text-brand-primary focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
                  />
                </label>
              </div>
            </div>
          )}

          {/* Tab 4: إعدادات متقدمة */}
          {activeTab === 'advanced' && (
            <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
              {/* App Updates */}
              <div className="rounded-xl border border-obsidian-border bg-obsidian-canvas p-4 flex flex-col justify-between gap-3">
                <div className="space-y-2.5">
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <div className="space-y-0.5">
                      <div className="flex items-center gap-1.5 text-xs font-bold text-slate-100">
                        <RefreshCw className="w-4 h-4 text-brand-primary" aria-hidden="true" />
                        <span>{t('updaterSectionTitle')}</span>
                      </div>
                      <div className="text-[11px] text-slate-400 tabular-nums">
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
                      className="py-1.5 px-3 rounded-lg bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs disabled:opacity-50"
                    >
                      {isCheckingUpdate ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin text-brand-primary" />
                      ) : (
                        <RefreshCw className="w-3.5 h-3.5 text-brand-primary" />
                      )}
                      <span>{isCheckingUpdate ? t('updaterChecking') : t('updaterCheckBtn')}</span>
                    </button>
                  </div>

                  {updateStatus && (
                    <div
                      className={`p-2.5 rounded-lg border text-[11px] space-y-1.5 ${
                        updateStatus.status === 'up_to_date'
                          ? 'bg-emerald-950/40 border-emerald-800/40 text-emerald-200'
                          : updateStatus.status === 'unsupported'
                            ? 'bg-amber-950/35 border-amber-800/40 text-amber-200'
                            : 'bg-rose-950/35 border-rose-800/40 text-rose-200'
                      }`}
                    >
                      <div className="flex items-center gap-1.5">
                        {updateStatus.status === 'up_to_date' ? (
                          <Check className="w-3.5 h-3.5 shrink-0 text-emerald-400" />
                        ) : updateStatus.status === 'unsupported' ? (
                          <Info className="w-3.5 h-3.5 shrink-0 text-amber-400" />
                        ) : (
                          <XCircle className="w-3.5 h-3.5 shrink-0 text-rose-400" />
                        )}
                        <span className="break-words">{updateStatus.message}</span>
                      </div>
                      {updateStatus.status === 'error' && updateStatus.technicalDetail && (
                        <details className="pt-1 border-t border-rose-800/30">
                          <summary className="cursor-pointer text-[10px] text-rose-300/90 hover:text-rose-200 select-none">
                            {t('updaterTechnicalDetailsToggle')}
                          </summary>
                          <div className="mt-1.5 space-y-1.5">
                            <pre
                              dir="ltr"
                              className="p-2 rounded bg-black/30 border border-rose-800/30 font-mono text-[10px] text-rose-100/90 whitespace-pre-wrap break-all select-text"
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
                              className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-rose-900/50 hover:bg-rose-800/60 border border-rose-700/40 text-[10px] text-rose-100 transition-colors"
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
              <div className="rounded-xl border border-obsidian-border bg-obsidian-canvas p-4 flex flex-col justify-between gap-3">
                <div className="space-y-2.5">
                  <div className="flex items-center gap-1.5 text-xs font-bold text-slate-100">
                    <Archive className="w-4 h-4 text-brand-primary" aria-hidden="true" />
                    <span>{t('supportBundleTitle')}</span>
                  </div>

                  {systemHealth &&
                    (!systemHealth.ffmpeg.available || !systemHealth.ffprobe.available) && (
                      <div className="p-2.5 rounded-lg bg-amber-950/35 border border-amber-500/35 flex items-start gap-2 text-[11px] text-amber-200">
                        <Info className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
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
                      className="flex-1 min-w-[160px] py-2 px-3 rounded-lg bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
                    >
                      {isExportingBundle ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Archive className="w-3.5 h-3.5 text-brand-primary" />
                      )}
                      <span>
                        {isExportingBundle ? t('supportBundleExporting') : t('supportBundleBtn')}
                      </span>
                    </button>

                    {onOpenOnboarding && (
                      <button
                        type="button"
                        onClick={() => {
                          onClose();
                          onOpenOnboarding();
                        }}
                        className="py-2 px-3 rounded-lg bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                      >
                        <Wand2 className="w-3.5 h-3.5 text-signal-cyan" />
                        <span>{t('rerunOnboardingBtn')}</span>
                      </button>
                    )}
                  </div>

                  {bundleReport && (
                    <div className="p-2.5 rounded-lg bg-emerald-950/40 border border-emerald-800/40 text-[11px] text-emerald-200 space-y-1.5">
                      <div className="flex items-center justify-between gap-2 flex-wrap">
                        <span className="font-medium">{t('supportBundleSaved')}</span>
                        <button
                          type="button"
                          onClick={() =>
                            api.openInExplorer(bundleReport.bundle_path).catch(() => {})
                          }
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-emerald-900/60 hover:bg-emerald-800/70 text-emerald-100 transition-colors"
                        >
                          <FolderOpen className="w-3 h-3" />
                          <span>{t('supportBundleOpenFolder')}</span>
                        </button>
                      </div>
                      <div className="font-mono text-[10px] text-emerald-300/90 break-all" dir="ltr">
                        {bundleReport.bundle_path}
                      </div>
                    </div>
                  )}
                </div>
              </div>

              {/* Open Source (GPLv3) & Support */}
              <div className="lg:col-span-2 rounded-xl border border-obsidian-border bg-obsidian-canvas p-4 flex flex-col gap-3">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 text-xs font-bold text-slate-100">
                    <Heart className="w-4 h-4 text-rose-400" aria-hidden="true" />
                    <span>{t('settingsOpenSourceTitle')}</span>
                  </div>
                  <span className="px-2.5 py-0.5 rounded-full bg-obsidian-card border border-obsidian-border text-[10px] text-slate-300 font-medium shrink-0">
                    {t('settingsLicenseBadge')}
                  </span>
                </div>

                <p className={`text-xs text-slate-400 leading-relaxed ${arTextClass}`}>
                  {t('settingsOpenSourceDesc')}
                </p>

                <div className="flex items-center gap-2 flex-wrap">
                  {onOpenSupportModal && (
                    <button
                      type="button"
                      onClick={() => {
                        onClose();
                        onOpenSupportModal();
                      }}
                      className="py-1.5 px-3 rounded-lg bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/35 text-rose-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                    >
                      <Heart className="w-3.5 h-3.5 text-rose-400" />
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
                    className="py-1.5 px-3 rounded-lg bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                  >
                    <GitBranch className="w-3.5 h-3.5 text-slate-400" />
                    <span>{t('settingsViewGithubBtn')}</span>
                    <ExternalLink className="w-3 h-3 text-slate-500" />
                  </button>

                  <button
                    type="button"
                    onClick={async () => {
                      const ok = await openExternalLink(SUPPORT_LINKS.githubReleases);
                      if (!ok) {
                        useToastStore.getState().addToast('error', t('supportLinkOpenFailed'));
                      }
                    }}
                    className="py-1.5 px-3 rounded-lg bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                  >
                    <Tag className="w-3.5 h-3.5 text-slate-400" />
                    <span>{t('settingsReleasesBtn')}</span>
                    <ExternalLink className="w-3 h-3 text-slate-500" />
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Sticky Footer */}
        <div className="shrink-0 flex items-center justify-end gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30">
          <button
            type="button"
            onClick={onClose}
            className="px-3.5 py-1.5 rounded-lg hover:bg-obsidian-hover text-slate-300 hover:text-white text-xs transition-colors"
          >
            {t('provCancelBtn')}
          </button>
          <button
            type="button"
            onClick={handleSave}
            disabled={isSaving}
            className="px-4 py-1.5 rounded-lg bg-brand-primary hover:bg-brand-hover disabled:opacity-50 text-obsidian-canvas font-bold text-xs transition-colors shadow-sm flex items-center gap-1.5"
          >
            <Save className="w-3.5 h-3.5" />
            <span>{t('provSaveBtn')}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
