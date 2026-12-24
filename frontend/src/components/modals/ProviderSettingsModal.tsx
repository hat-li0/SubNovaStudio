import React, { useState, useEffect } from 'react';
import { DEFAULT_PROVIDER_ENDPOINTS, useSettingsStore } from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { getCurrentAppVersion, checkForAppUpdate, UNKNOWN_APP_VERSION } from '../../services/updater';
import { SupportBundleReport, SystemHealth } from '../../core/types';
import { SUPPORT_LINKS, openExternalLink } from '../../core/links';
import { Settings, Check, XCircle, Loader2, X, Key, Server, Save, Cpu, Trash2, Archive, Wand2, FolderOpen, Info, Heart, ExternalLink, GitBranch, Tag, RefreshCw, Copy } from 'lucide-react';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onOpenOnboarding?: () => void;
  onOpenSupportModal?: () => void;
}

export const ProviderSettingsModal: React.FC<Props> = ({ isOpen, onClose, onOpenOnboarding, onOpenSupportModal }) => {
  const { locale, t } = useI18nStore();
  const {
    config,
    apiKeys,
    endpoints,
    reducedVisualEffects,
    setEndpointUrl,
    setApiKey,
    setAvailableModels,
    setAvailableModelDetails,
    setReducedVisualEffects,
  } = useSettingsStore();

  const currentProviderKey = apiKeys[config.provider] ?? config.api_key ?? '';
  const currentProviderEndpoint = endpoints[config.provider] ?? config.endpoint_url ?? '';

  const [localEndpoint, setLocalEndpoint] = useState(currentProviderEndpoint);
  const [localApiKey, setLocalApiKey] = useState(currentProviderKey);
  const [disableWebviewGpu, setDisableWebviewGpu] = useState(true);
  const [lowerBackendPriority, setLowerBackendPriority] = useState(true);
  const [localReducedFx, setLocalReducedFx] = useState(reducedVisualEffects);
  const [restartRequired, setRestartRequired] = useState(false);
  const [vaultKeyInfo, setVaultKeyInfo] = useState<{ configured: boolean; masked: string } | null>(null);
  const [testResult, setTestResult] = useState<{ connected: boolean; error?: string; count?: number; latencyMs?: number; diagnosticCode?: string } | null>(null);
  const [isTesting, setIsTesting] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isExportingBundle, setIsExportingBundle] = useState(false);
  const [bundleReport, setBundleReport] = useState<SupportBundleReport | null>(null);
  const [systemHealth, setSystemHealth] = useState<SystemHealth | null>(null);
  const [appVersion, setAppVersion] = useState<string>(UNKNOWN_APP_VERSION);
  const [isCheckingUpdate, setIsCheckingUpdate] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<{ status: 'up_to_date' | 'unsupported' | 'error'; message: string; technicalDetail?: string } | null>(null);
  const [copiedUpdateError, setCopiedUpdateError] = useState(false);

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
  }, [config.provider, config.endpoint_url, config.api_key, apiKeys, endpoints, isOpen]);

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
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e.message);
      setTestResult({ connected: false, error: e.message });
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
    } catch (e: any) {
      useToastStore.getState().addToast('error', e?.message || t('provKeyDeleteFailed'));
    }
  };

  const handleSave = async () => {
    setIsSaving(true);
    const trimmedEndpoint = localEndpoint.trim();
    const trimmedKey = localApiKey.trim();
    try {
      setEndpointUrl(trimmedEndpoint);
      setReducedVisualEffects(localReducedFx);

      if (trimmedKey) {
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
    } catch (e: any) {
      useToastStore.getState().addToast('error', t('provSettingsSavePartialFail', { error: e?.message || t('provConnectFailed') }));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={() => { if (!isSaving) onClose(); }}
    >
      <div
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-md max-h-[90vh] shadow-2xl overflow-hidden flex flex-col"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2 text-slate-100 font-semibold">
            <Settings className="w-5 h-5 text-indigo-400" />
            <span>{t('provModalTitle')}</span>
          </div>
          <button onClick={onClose} className="p-1 rounded-md text-slate-400 hover:text-white hover:bg-slate-800">
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Form Body */}
        <div className="p-5 flex flex-col gap-4 text-xs text-slate-300 overflow-y-auto">
          <div>
            <label className="text-[11px] text-slate-400 mb-1 flex items-center gap-1">
              <Server className="w-3.5 h-3.5 text-indigo-400" />
              <span>Local AI Server URL (Ollama / LM Studio / llama.cpp / vLLM)</span>
            </label>
            <input
              type="text"
              value={localEndpoint}
              onChange={(e) => setLocalEndpoint(e.target.value)}
              placeholder={DEFAULT_PROVIDER_ENDPOINTS[config.provider] || 'http://127.0.0.1:1234/v1'}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 font-mono text-xs outline-none"
            />
          </div>

          <div>
            <div className="flex items-center justify-between mb-1">
              <label className="text-[11px] text-slate-400 flex items-center gap-1">
                <Key className="w-3.5 h-3.5 text-indigo-400" />
                <span>
                  {['ollama', 'lmstudio', 'llamacpp', 'vllm'].includes(config.provider)
                    ? t('provLocalTokenLabel', { provider: config.provider.toUpperCase() })
                    : t('provCloudKeyLabel', { provider: config.provider.toUpperCase() })}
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
                    className="p-0.5 rounded text-slate-400 hover:text-rose-400"
                  >
                    <Trash2 className="w-3 h-3" />
                  </button>
                </div>
              )}
            </div>
            <input
              type="password"
              value={localApiKey}
              onChange={(e) => setLocalApiKey(e.target.value)}
              placeholder={vaultKeyInfo?.configured ? t('provKeyKeepPlaceholder') : t('provKeyEnterPlaceholder')}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 font-mono text-xs outline-none"
            />
          </div>

          {/* Desktop Performance & GPU Isolation Controls */}
          <div className="border-t border-obsidian-border pt-3 flex flex-col gap-2.5">
            <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-200">
              <Cpu className="w-3.5 h-3.5 text-indigo-400" />
              <span>{t('provDesktopGpuTitle')}</span>
            </div>

            <label className="flex items-center justify-between gap-2 bg-obsidian-canvas border border-obsidian-border rounded px-2.5 py-2 cursor-pointer">
              <div className="flex flex-col">
                <span className="text-[11px] text-slate-200 font-medium">
                  {t('provDisableHwAccelTitle')}
                </span>
                <span className="text-[10px] text-slate-400">
                  {t('provDisableHwAccelDesc')}
                </span>
              </div>
              <input
                type="checkbox"
                checked={disableWebviewGpu}
                onChange={(e) => setDisableWebviewGpu(e.target.checked)}
                className="rounded border-obsidian-border bg-obsidian-hover text-indigo-500 focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
              />
            </label>

            {restartRequired && (
              <div className="text-[10px] text-amber-300 bg-amber-950/40 border border-amber-500/35 rounded px-2.5 py-1.5">
                {t('provRestartNotice')}
              </div>
            )}

            <label className="flex items-center justify-between gap-2 bg-obsidian-canvas border border-obsidian-border rounded px-2.5 py-2 cursor-pointer">
              <div className="flex flex-col">
                <span className="text-[11px] text-slate-200 font-medium">
                  {t('provLowPriorityTitle')}
                </span>
                <span className="text-[10px] text-slate-400">
                  {t('provLowPriorityDesc')}
                </span>
              </div>
              <input
                type="checkbox"
                checked={lowerBackendPriority}
                onChange={(e) => setLowerBackendPriority(e.target.checked)}
                className="rounded border-obsidian-border bg-obsidian-hover text-indigo-500 focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
              />
            </label>

            <label className="flex items-center justify-between gap-2 bg-obsidian-canvas border border-obsidian-border rounded px-2.5 py-2 cursor-pointer">
              <div className="flex flex-col">
                <span className="text-[11px] text-slate-200 font-medium">
                  {t('provLowMotionTitle')}
                </span>
                <span className="text-[10px] text-slate-400">
                  {t('provLowMotionDesc')}
                </span>
              </div>
              <input
                type="checkbox"
                checked={localReducedFx}
                onChange={(e) => setLocalReducedFx(e.target.checked)}
                className="rounded border-obsidian-border bg-obsidian-hover text-indigo-500 focus:ring-0 cursor-pointer w-4 h-4 shrink-0"
              />
            </label>
          </div>

          {/* Test Connection Button & Result */}
          <div className="pt-2">
            <button
              onClick={handleTest}
              disabled={isTesting}
              className="w-full py-2 rounded bg-obsidian-hover hover:bg-slate-800 border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-2 transition-colors text-xs"
            >
              {isTesting ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : null}
              <span>Test Connection to {config.provider.toUpperCase()}</span>
            </button>

            {testResult && (
              <div
                className={`mt-2 p-2.5 rounded border flex items-center gap-2 text-xs ${
                  testResult.connected
                    ? 'bg-emerald-950/60 border-emerald-800/40 text-emerald-300'
                    : 'bg-rose-950/60 border-rose-800/40 text-rose-300'
                }`}
              >
                {testResult.connected ? (
                  <>
                    <Check className="w-4 h-4 text-emerald-400 shrink-0" />
                    <span className="tabular-nums">
                      {testResult.error || `Connection successful! Discovered ${testResult.count || 0} models.`}
                      {typeof testResult.latencyMs === 'number' ? ` (${testResult.latencyMs} ms)` : ''}
                    </span>
                  </>
                ) : (
                  <>
                    <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                    <span className="break-words">{testResult.error || 'Connection failed'}</span>
                  </>
                )}
              </div>
            )}
          </div>

          {/* Diagnostics, Support Bundle & Setup Wizard */}
          <div className="border-t border-obsidian-border pt-3 flex flex-col gap-2.5">
            <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-200">
              <Archive className="w-3.5 h-3.5 text-indigo-400" />
              <span>{t('supportBundleTitle')}</span>
            </div>

            {systemHealth && (!systemHealth.ffmpeg.available || !systemHealth.ffprobe.available) && (
              <div className="p-2.5 rounded bg-amber-950/35 border border-amber-500/35 flex items-start gap-2 text-[11px] text-amber-200">
                <Info className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
                <span className="break-words">
                  {locale === 'ar'
                    ? systemHealth.ffmpeg.action_hint_ar || systemHealth.ffprobe.action_hint_ar || t('onboardingFfmpegNoticeFallback')
                    : systemHealth.ffmpeg.action_hint_en || systemHealth.ffprobe.action_hint_en || t('onboardingFfmpegNoticeFallback')}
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
                    useToastStore.getState().addToast('success', `${t('supportBundleSaved')}: ${report.filename}`);
                  } catch (e: unknown) {
                    const msg = e instanceof Error ? e.message : 'Failed to export support bundle';
                    useToastStore.getState().addToast('error', msg);
                  } finally {
                    setIsExportingBundle(false);
                  }
                }}
                className="flex-1 min-w-[180px] py-2 px-3 rounded bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-2 transition-colors text-xs disabled:opacity-50"
              >
                {isExportingBundle ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Archive className="w-3.5 h-3.5 text-brand-primary" />}
                <span>{isExportingBundle ? t('supportBundleExporting') : t('supportBundleBtn')}</span>
              </button>

              {onOpenOnboarding && (
                <button
                  type="button"
                  onClick={() => {
                    onClose();
                    onOpenOnboarding();
                  }}
                  className="py-2 px-3 rounded bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-slate-300 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
                >
                  <Wand2 className="w-3.5 h-3.5 text-indigo-400" />
                  <span>{t('rerunOnboardingBtn')}</span>
                </button>
              )}
            </div>

            {bundleReport && (
              <div className="p-2.5 rounded bg-emerald-950/40 border border-emerald-800/40 text-[11px] text-emerald-200 space-y-1.5">
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <span className="font-medium">{t('supportBundleSaved')}</span>
                  <button
                    type="button"
                    onClick={() => api.openInExplorer(bundleReport.bundle_path).catch(() => {})}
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

          {/* App Updates */}
          <div className="border-t border-obsidian-border pt-3 flex flex-col gap-2.5">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <div className="space-y-0.5">
                <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-200">
                  <RefreshCw className="w-3.5 h-3.5 text-indigo-400" />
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
                className="py-1.5 px-3 rounded bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs disabled:opacity-50"
              >
                {isCheckingUpdate ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-indigo-400" />
                ) : (
                  <RefreshCw className="w-3.5 h-3.5 text-indigo-400" />
                )}
                <span>{isCheckingUpdate ? t('updaterChecking') : t('updaterCheckBtn')}</span>
              </button>
            </div>

            {updateStatus && (
              <div
                className={`p-2 rounded border text-[11px] space-y-1.5 ${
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
                          navigator.clipboard?.writeText(updateStatus.technicalDetail).then(() => {
                            setCopiedUpdateError(true);
                            window.setTimeout(() => setCopiedUpdateError(false), 2000);
                          }).catch(() => {});
                        }}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-rose-900/50 hover:bg-rose-800/60 border border-rose-700/40 text-[10px] text-rose-100 transition-colors"
                      >
                        {copiedUpdateError ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                        <span>{copiedUpdateError ? t('updaterErrorCopied') : t('updaterCopyErrorBtn')}</span>
                      </button>
                    </div>
                  </details>
                )}
              </div>
            )}
          </div>

          {/* Open Source (GPLv3) & Support */}
          <div className="border-t border-obsidian-border pt-3 flex flex-col gap-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-200">
                <Heart className="w-3.5 h-3.5 text-rose-400" />
                <span>{t('settingsOpenSourceTitle')}</span>
              </div>
              <span className="px-2 py-0.5 rounded-full bg-obsidian-canvas border border-obsidian-border text-[10px] text-slate-300 font-medium shrink-0">
                {t('settingsLicenseBadge')}
              </span>
            </div>

            <p className="text-[11px] text-slate-400 leading-relaxed">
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
                  className="py-1.5 px-3 rounded bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/35 text-rose-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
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
                className="py-1.5 px-3 rounded bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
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
                className="py-1.5 px-3 rounded bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-slate-200 font-medium flex items-center justify-center gap-1.5 transition-colors text-xs"
              >
                <Tag className="w-3.5 h-3.5 text-slate-400" />
                <span>{t('settingsReleasesBtn')}</span>
                <ExternalLink className="w-3 h-3 text-slate-500" />
              </button>
            </div>
          </div>
        </div>

        {/* Footer */}
        <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30">
          <button
            onClick={onClose}
            className="px-3 py-1.5 rounded-md hover:bg-slate-800 text-slate-400 hover:text-slate-200 text-xs transition-colors"
          >
            {t('provCancelBtn')}
          </button>
          <button
            onClick={handleSave}
            disabled={isSaving}
            className="px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white font-medium text-xs transition-colors shadow-sm flex items-center gap-1.5"
          >
            <Save className="w-3.5 h-3.5" />
            <span>{t('provSaveBtn')}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
