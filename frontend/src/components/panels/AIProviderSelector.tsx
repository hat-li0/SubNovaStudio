import React, { useCallback, useEffect, useState } from 'react';
import {
  DEFAULT_PROVIDER_ENDPOINTS,
  resolveBackendParams,
  useSettingsStore,
} from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import type {
  EngineStatusEvent,
  HardwareCapabilities,
  InstalledModelEntry,
} from '../../core/localAiTypes';
import {
  formatLocalAiError,
  getEngineStatus,
  isTauriRuntime,
  listInstalledModels,
  onEngineStatus,
  probeHardware,
  startEngine,
  stopEngine,
} from '../local-ai/localAiIpc';
import { EngineStatusBadge } from '../local-ai/EngineSetupProgress';
import { Cpu, Cloud, Loader2, Play, RefreshCw, Settings2, Square } from 'lucide-react';

interface Props {
  onRefreshModels: () => void;
}

export const AIProviderSelector: React.FC<Props> = ({ onRefreshModels }) => {
  const {
    config,
    embeddedBackendPref,
    setProvider,
    setModel,
    setEndpointUrl,
    setApiKey,
    setAvailableModels,
    availableModels,
    availableModelDetails,
    isLoadingModels,
  } = useSettingsStore();
  const t = useI18nStore((s) => s.t);

  const [engineStatus, setEngineStatus] = useState<EngineStatusEvent | null>(null);
  const [installedModels, setInstalledModels] = useState<InstalledModelEntry[]>([]);
  const [localHw, setLocalHw] = useState<HardwareCapabilities | null>(null);
  const [isTogglingEngine, setIsTogglingEngine] = useState(false);

  const detailById = React.useMemo(() => {
    const map = new Map<string, (typeof availableModelDetails)[number]>();
    for (const d of availableModelDetails) {
      if (d?.id) map.set(d.id, d);
    }
    return map;
  }, [availableModelDetails]);

  const hydrateEmbeddedState = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [status, models, hw] = await Promise.all([
        getEngineStatus().catch(() => null),
        listInstalledModels().catch(() => [] as InstalledModelEntry[]),
        probeHardware().catch(() => null),
      ]);
      if (status) {
        setEngineStatus(status);
      }
      if (hw) {
        setLocalHw(hw);
      }
      setInstalledModels(models);

      const installedIds = models.filter((m) => m.file_exists).map((m) => m.id);
      const activeEntry =
        models.find((m) => m.is_active) ??
        (status?.model_id ? models.find((m) => m.id === status.model_id) : undefined);
      const activeId = activeEntry?.id ?? status?.model_id ?? null;

      if (installedIds.length > 0) {
        const merged = Array.from(
          new Set([...installedIds, ...(activeId ? [activeId] : [])])
        );
        setAvailableModels(merged);
      }
      if (activeId && useSettingsStore.getState().config.provider === 'embedded') {
        if (useSettingsStore.getState().config.model !== activeId) {
          setModel(activeId);
        }
      }
    } catch {
      // Non-fatal hydration failure
    }
  }, [setAvailableModels, setModel]);

  useEffect(() => {
    if (config.provider !== 'embedded' || !isTauriRuntime()) return;
    void hydrateEmbeddedState();

    let disposed = false;
    let unlisten: (() => void) | null = null;
    onEngineStatus((payload) => {
      if (disposed) return;
      setEngineStatus(payload);
      if (payload.model_id && useSettingsStore.getState().config.provider === 'embedded') {
        const store = useSettingsStore.getState();
        if (store.config.model !== payload.model_id) {
          store.setModel(payload.model_id);
        }
        if (!store.availableModels.includes(payload.model_id)) {
          store.setAvailableModels([...store.availableModels, payload.model_id]);
        }
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [config.provider, hydrateEmbeddedState]);

  const isLocal = ['ollama', 'lmstudio', 'llamacpp', 'vllm', 'embedded'].includes(config.provider);

  const activeInstalledModel = React.useMemo(() => {
    if (installedModels.length === 0) return null;
    return (
      installedModels.find((m) => m.is_active) ??
      installedModels.find((m) => m.id === engineStatus?.model_id) ??
      installedModels.find((m) => m.id === config.model) ??
      null
    );
  }, [config.model, engineStatus?.model_id, installedModels]);

  const embeddedModelDisplayName =
    activeInstalledModel?.display_name ??
    engineStatus?.model_id ??
    (config.model && config.model !== 'llama3:latest' ? config.model : null);

  const isEngineRunning =
    engineStatus?.state === 'ready' || engineStatus?.state === 'auto_recovered';
  const isEngineLoading = engineStatus?.state === 'loading';

  const handleToggleEmbeddedEngine = async () => {
    if (isTogglingEngine || !isTauriRuntime()) return;
    setIsTogglingEngine(true);
    try {
      if (isEngineRunning) {
        const status = await stopEngine();
        setEngineStatus(status ?? { state: 'stopped' });
      } else {
        const targetId = activeInstalledModel?.id ?? engineStatus?.model_id ?? config.model;
        const { backend, preferCuda } = resolveBackendParams(embeddedBackendPref, localHw);
        const status = await startEngine({
          modelId: targetId || undefined,
          backend,
          preferCuda,
        });
        setEngineStatus(status);
        onRefreshModels();
      }
    } catch (err) {
      useToastStore.getState().addToast('error', formatLocalAiError(err));
    } finally {
      setIsTogglingEngine(false);
    }
  };

  const handleOpenEmbeddedManager = () => {
    window.dispatchEvent(
      new CustomEvent('subnova:open-provider-settings', { detail: { tab: 'models' } })
    );
    window.dispatchEvent(
      new CustomEvent('subnova:open-settings-tab', { detail: 'models' })
    );
  };

  return (
    <div className="flex flex-col gap-3">
      {/* Provider Category Toggle */}
      <div className="flex flex-col gap-1.5">
        <label className="font-semibold text-studio-primary flex items-center justify-between text-xs">
          <span>{t('selectorProviderHeader')}</span>
          <span
            className={`px-1.5 py-0.5 rounded-badge text-[10px] border ${
              isLocal
                ? 'bg-status-success/10 border-status-success/35 text-status-success'
                : 'bg-accent-indigo-soft border-accent-indigo/35 text-accent-indigo'
            }`}
          >
            {isLocal ? t('selectorBadgeLocalFree') : t('selectorBadgeCloudFast')}
          </span>
        </label>
        <div className="grid grid-cols-2 gap-1.5 p-1 bg-studio-canvas rounded-panel border border-studio-border">
          <button
            type="button"
            onClick={() => {
              if (!isLocal) setProvider('ollama');
            }}
            className={`flex items-center justify-center gap-1.5 py-1.5 rounded-control text-xs font-medium transition-colors ${
              isLocal
                ? 'bg-studio-elevated border border-accent-primary/40 text-studio-primary shadow-sm'
                : 'border border-transparent text-studio-secondary hover:text-studio-primary hover:bg-studio-hover/60'
            }`}
          >
            <Cpu className="w-3.5 h-3.5 text-accent-primary" />
            <span>{t('selectorModeLocalBtn')}</span>
          </button>
          <button
            type="button"
            onClick={() => {
              if (isLocal) setProvider('gemini');
            }}
            className={`flex items-center justify-center gap-1.5 py-1.5 rounded-control text-xs font-medium transition-colors ${
              !isLocal
                ? 'bg-studio-elevated border border-accent-indigo/45 text-studio-primary shadow-sm'
                : 'border border-transparent text-studio-secondary hover:text-studio-primary hover:bg-studio-hover/60'
            }`}
          >
            <Cloud className="w-3.5 h-3.5 text-accent-indigo" />
            <span>{t('selectorModeCloudBtn')}</span>
          </button>
        </div>
      </div>

      {/* Subtype and Model */}
      <div className="grid grid-cols-2 gap-2 text-xs">
        <div>
          <label className="text-[11px] text-studio-secondary mb-1 block">
            {t('selectorEngineTypeLabel')}
          </label>
          <select
            value={config.provider}
            onChange={(e) => setProvider(e.target.value as any)}
            className="w-full bg-studio-elevated border border-studio-border rounded-control px-2 py-1.5 text-studio-primary outline-none focus:border-accent-primary"
          >
            {isLocal ? (
              <>
                <option value="embedded">{t('selectorEmbeddedOption')}</option>
                <option value="ollama">{t('selectorOllamaOption')}</option>
                <option value="lmstudio">{t('selectorLmStudioOption')}</option>
                <option value="llamacpp">{t('selectorLlamacppOption')}</option>
                <option value="vllm">{t('selectorVllmOption')}</option>
              </>
            ) : (
              <>
                <option value="gemini">{t('providerGemini')}</option>
                <option value="openai">{t('providerOpenAi')}</option>
                <option value="claude">{t('providerClaude')}</option>
                <option value="deepseek">{t('providerDeepSeek')}</option>
                <option value="groq">{t('providerGroq')}</option>
                <option value="openrouter">{t('providerOpenRouter')}</option>
              </>
            )}
          </select>
        </div>

        <div>
          <label className="text-[11px] text-studio-secondary mb-1 flex items-center justify-between">
            <span>{t('selectorModelLabel')}</span>
            <button
              type="button"
              onClick={() => {
                if (config.provider === 'embedded') {
                  void hydrateEmbeddedState();
                }
                onRefreshModels();
              }}
              disabled={isLoadingModels}
              className="text-accent-primary hover:text-accent-hover flex items-center gap-0.5 transition-colors"
              title={t('selectorRefreshModelsTitle')}
            >
              <RefreshCw className={`w-2.5 h-2.5 ${isLoadingModels ? 'animate-spin' : ''}`} />
              <span>{t('selectorRefreshBtn')}</span>
            </button>
          </label>
          <select
            value={config.model}
            onChange={(e) => setModel(e.target.value)}
            className="w-full bg-studio-elevated border border-studio-border rounded-control px-2 py-1.5 text-studio-primary outline-none focus:border-accent-primary"
          >
            {availableModels.length > 0 ? (
              availableModels.map((m) => {
                const info = detailById.get(m);
                const installed = installedModels.find((item) => item.id === m);
                const label = installed
                  ? installed.display_name
                  : info?.loaded
                    ? t('selectorModelLoaded', { model: m })
                    : m;
                return (
                  <option key={m} value={m}>
                    {label}
                  </option>
                );
              })
            ) : (
              <option value={config.model}>
                {(config.provider === 'embedded' ? embeddedModelDisplayName : null) || config.model}
              </option>
            )}
          </select>
        </div>
      </div>

      {/* Compact Embedded AI Status Card OR Endpoint URL / API Key input */}
      {config.provider === 'embedded' ? (
        <div
          className="rounded-lg border border-obsidian-border bg-obsidian-canvas p-3 space-y-2.5 text-xs"
        >
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0 space-y-0.5">
              <div className="text-[11px] text-studio-secondary">
                {t('selectorActiveEmbeddedLabel')}
              </div>
              <div
                className="truncate font-bold text-studio-primary ltr-isolated"
                title={embeddedModelDisplayName ?? undefined}
              >
                {embeddedModelDisplayName || t('selectorNoModelSelected')}
              </div>
            </div>
            <EngineStatusBadge status={engineStatus} compact />
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={isTogglingEngine || isEngineLoading || !isTauriRuntime()}
              onClick={() => void handleToggleEmbeddedEngine()}
              className={`inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-md border px-2.5 text-xs font-semibold transition-colors disabled:opacity-50 ${
                isEngineRunning
                  ? 'border-signal-rose/40 bg-signal-rose/10 text-status-danger hover:bg-signal-rose/20'
                  : 'border-signal-emerald/40 bg-signal-emerald/15 text-status-success hover:bg-signal-emerald/25'
              }`}
            >
              {isTogglingEngine || isEngineLoading ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : isEngineRunning ? (
                <Square className="h-3 w-3" aria-hidden="true" />
              ) : (
                <Play className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              <span>
                {isEngineRunning ? t('selectorStopBtn') : t('selectorStartBtn')}
              </span>
            </button>

            <button
              type="button"
              onClick={handleOpenEmbeddedManager}
              className="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-md border border-obsidian-subtle bg-obsidian-card px-2.5 text-xs font-semibold text-studio-primary transition-colors hover:border-brand-primary/60 hover:bg-obsidian-hover"
            >
              <Settings2 className="h-3.5 w-3.5 text-brand-primary shrink-0" aria-hidden="true" />
              <span className="truncate">
                {t('selectorManageEngineBtn')}
              </span>
            </button>
          </div>
        </div>
      ) : isLocal ? (
        <div className="flex flex-col gap-2">
          <div>
            <label className="text-[11px] text-studio-secondary mb-1 block">
              {t('selectorLocalServerUrl')}
            </label>
            <input
              type="text"
              dir="ltr"
              value={config.endpoint_url || ''}
              onChange={(e) => setEndpointUrl(e.target.value)}
              placeholder={DEFAULT_PROVIDER_ENDPOINTS[config.provider] || 'http://127.0.0.1:1234/v1'}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary font-mono text-[11px] outline-none"
            />
          </div>
          <div>
            <label className="text-[11px] text-studio-secondary mb-1 block">
              {t('selectorLocalAuthTokenLabel')}
            </label>
            <div className="flex items-center gap-1.5">
              <input
                type="password"
                dir="ltr"
                value={config.api_key || ''}
                onChange={(e) => setApiKey(e.target.value)}
                onBlur={async () => {
                  const val = (config.api_key || '').trim();
                  try {
                    if (val) {
                      await api.saveProviderKey(config.provider, val);
                    } else {
                      await api.deleteProviderKey(config.provider);
                    }
                    window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
                  } catch {}
                }}
                placeholder={t('selectorLocalAuthTokenPlaceholder')}
                className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary font-mono text-[11px] outline-none"
              />
              <button
                type="button"
                onClick={async () => {
                  const val = (config.api_key || '').trim();
                  try {
                    if (val) {
                      await api.saveProviderKey(config.provider, val);
                      useToastStore.getState().addToast('success', t('selectorTokenSaved'));
                    } else {
                      await api.deleteProviderKey(config.provider);
                    }
                    window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
                    onRefreshModels();
                  } catch (e: unknown) {
                    const msg = e instanceof Error ? e.message : t('selectorTokenSaveFailed');
                    useToastStore.getState().addToast('error', msg);
                  }
                }}
                className="px-2.5 py-1.5 rounded bg-indigo-600 hover:bg-indigo-500 text-white text-[11px] font-medium shrink-0 transition-colors"
              >
                {t('selectorSaveBtn')}
              </button>
            </div>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-2">
          <div>
            <label className="text-[11px] text-studio-secondary mb-1 block">
              {t('selectorApiKeyLabel')}
            </label>
            <div className="flex items-center gap-1.5">
              <input
                type="password"
                dir="ltr"
                value={config.api_key || ''}
                onChange={(e) => setApiKey(e.target.value)}
                onBlur={async () => {
                  const val = (config.api_key || '').trim();
                  try {
                    if (val) {
                      await api.saveProviderKey(config.provider, val);
                    } else {
                      await api.deleteProviderKey(config.provider);
                    }
                    window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
                  } catch {}
                }}
                placeholder="sk-..."
                className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary font-mono text-[11px] outline-none"
              />
              <button
                type="button"
                onClick={async () => {
                  const val = (config.api_key || '').trim();
                  try {
                    if (val) {
                      await api.saveProviderKey(config.provider, val);
                      useToastStore.getState().addToast('success', t('selectorTokenSaved'));
                    } else {
                      await api.deleteProviderKey(config.provider);
                    }
                    window.dispatchEvent(new CustomEvent('subnova-health-refresh'));
                    onRefreshModels();
                  } catch (e: unknown) {
                    const msg = e instanceof Error ? e.message : t('selectorTokenSaveFailed');
                    useToastStore.getState().addToast('error', msg);
                  }
                }}
                className="px-2.5 py-1.5 rounded bg-indigo-600 hover:bg-indigo-500 text-white text-[11px] font-medium shrink-0 transition-colors"
              >
                {t('selectorSaveBtn')}
              </button>
            </div>
          </div>
          <div>
            <label className="text-[11px] text-studio-secondary mb-1 flex items-center justify-between">
              <span>{t('selectorCustomProxyUrlLabel')}</span>
              <span className="text-[10px] text-studio-muted">
                {t('selectorProxyBadge')}
              </span>
            </label>
            <input
              type="text"
              dir="ltr"
              value={config.endpoint_url || ''}
              onChange={(e) => setEndpointUrl(e.target.value)}
              placeholder="https://api.openai.com/v1"
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary font-mono text-[11px] outline-none"
            />
          </div>
        </div>
      )}
    </div>
  );
};
