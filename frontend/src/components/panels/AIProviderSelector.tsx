import React from 'react';
import { DEFAULT_PROVIDER_ENDPOINTS, useSettingsStore } from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { Cpu, Cloud, RefreshCw } from 'lucide-react';

interface Props {
  onRefreshModels: () => void;
}

export const AIProviderSelector: React.FC<Props> = ({ onRefreshModels }) => {
  const {
    config,
    setProvider,
    setModel,
    setEndpointUrl,
    setApiKey,
    availableModels,
    availableModelDetails,
    isLoadingModels,
  } = useSettingsStore();
  const t = useI18nStore((s) => s.t);

  const detailById = React.useMemo(() => {
    const map = new Map<string, (typeof availableModelDetails)[number]>();
    for (const d of availableModelDetails) {
      if (d?.id) map.set(d.id, d);
    }
    return map;
  }, [availableModelDetails]);

  const isLocal = ['ollama', 'lmstudio', 'llamacpp', 'vllm'].includes(config.provider);

  return (
    <div className="flex flex-col gap-3">
      {/* Provider Category Toggle */}
      <div className="flex flex-col gap-1.5">
        <label className="font-semibold text-slate-200 flex items-center justify-between text-xs">
          <span>AI Engine Provider</span>
          <span
            className={`px-1.5 py-0.5 rounded text-[10px] ${
              isLocal ? 'bg-emerald-950 text-emerald-400' : 'bg-indigo-950 text-indigo-400'
            }`}
          >
            {isLocal ? 'Offline Zero-Cost' : 'High-Speed Cloud'}
          </span>
        </label>
        <div className="grid grid-cols-2 gap-1.5 p-1 bg-obsidian-canvas rounded-md border border-obsidian-border">
          <button
            onClick={() => { if (!isLocal) setProvider('ollama'); }}
            className={`flex items-center justify-center gap-1.5 py-1.5 rounded text-xs font-medium transition-colors ${
              isLocal ? 'bg-obsidian-hover text-white shadow-sm' : 'text-slate-400 hover:text-slate-200'
            }`}
          >
            <Cpu className="w-3.5 h-3.5 text-emerald-400" />
            <span>Local AI</span>
          </button>
          <button
            onClick={() => setProvider('gemini')}
            className={`flex items-center justify-center gap-1.5 py-1.5 rounded text-xs font-medium transition-colors ${
              !isLocal ? 'bg-obsidian-hover text-white shadow-sm' : 'text-slate-400 hover:text-slate-200'
            }`}
          >
            <Cloud className="w-3.5 h-3.5 text-indigo-400" />
            <span>Cloud AI</span>
          </button>
        </div>
      </div>

      {/* Subtype and Model */}
      <div className="grid grid-cols-2 gap-2 text-xs">
        <div>
          <label className="text-[11px] text-slate-400 mb-1 block">Engine Subtype</label>
          <select
            value={config.provider}
            onChange={(e) => setProvider(e.target.value as any)}
            className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1.5 text-slate-200 outline-none"
          >
            {isLocal ? (
              <>
                <option value="ollama">Ollama (11434)</option>
                <option value="lmstudio">LM Studio (1234)</option>
                <option value="llamacpp">llama.cpp server</option>
                <option value="vllm">vLLM Server</option>
              </>
            ) : (
              <>
                <option value="gemini">Google Gemini</option>
                <option value="openai">OpenAI (Official)</option>
                <option value="claude">Anthropic Claude</option>
                <option value="deepseek">DeepSeek API</option>
                <option value="groq">Groq Cloud</option>
                <option value="openrouter">OpenRouter</option>
              </>
            )}
          </select>
        </div>

        <div>
          <label className="text-[11px] text-slate-400 mb-1 flex items-center justify-between">
            <span>Model</span>
            <button
              onClick={onRefreshModels}
              disabled={isLoadingModels}
              className="text-indigo-400 hover:text-indigo-300 flex items-center gap-0.5"
              title="Refresh Models from server"
            >
              <RefreshCw className={`w-2.5 h-2.5 ${isLoadingModels ? 'animate-spin' : ''}`} />
              <span>Refresh</span>
            </button>
          </label>
          <select
            value={config.model}
            onChange={(e) => setModel(e.target.value)}
            className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1.5 text-slate-200 outline-none"
          >
            {availableModels.length > 0 ? (
              availableModels.map((m) => {
                const info = detailById.get(m);
                const label = info?.loaded ? t('selectorModelLoaded', { model: m }) : m;
                return (
                  <option key={m} value={m}>
                    {label}
                  </option>
                );
              })
            ) : (
              <option value={config.model}>{config.model}</option>
            )}
          </select>
        </div>
      </div>

      {/* Endpoint URL or API Key input */}
      {isLocal ? (
        <div className="flex flex-col gap-2">
          <div>
            <label className="text-[11px] text-slate-400 mb-1 block">Local Server URL</label>
            <input
              type="text"
              value={config.endpoint_url || ''}
              onChange={(e) => setEndpointUrl(e.target.value)}
              placeholder={DEFAULT_PROVIDER_ENDPOINTS[config.provider] || 'http://127.0.0.1:1234/v1'}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 font-mono text-[11px] outline-none"
            />
          </div>
          <div>
            <label className="text-[11px] text-slate-400 mb-1 block">Local API Token (Optional — LM Studio Auth)</label>
            <div className="flex items-center gap-1.5">
              <input
                type="password"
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
                placeholder="Optional token if auth is enabled..."
                className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 font-mono text-[11px] outline-none"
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
                  } catch (e: any) {
                    useToastStore.getState().addToast('error', e?.message || t('selectorTokenSaveFailed'));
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
            <label className="text-[11px] text-slate-400 mb-1 block">API Key</label>
            <input
              type="password"
              value={config.api_key || ''}
              onChange={(e) => setApiKey(e.target.value)}
              placeholder="sk-..."
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 font-mono text-[11px] outline-none"
            />
          </div>
          <div>
            <label className="text-[11px] text-slate-400 mb-1 flex items-center justify-between">
              <span>Custom Endpoint / Proxy URL (Optional)</span>
              <span className="text-[10px] text-slate-500">Reverse Proxy</span>
            </label>
            <input
              type="text"
              value={config.endpoint_url || ''}
              onChange={(e) => setEndpointUrl(e.target.value)}
              placeholder="https://api.openai.com/v1"
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 font-mono text-[11px] outline-none"
            />
          </div>
        </div>
      )}
    </div>
  );
};
