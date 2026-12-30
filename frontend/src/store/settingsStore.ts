import { create } from 'zustand';
import { ProviderModelInfo, SecondPassReviewConfig, SpeakerPrepassConfig, StylePreset, TranslationConfig, TranslationPresetId, TranslationPresetSpec } from '../core/types';
import type { BackendKind, HardwareCapabilities } from '../core/localAiTypes';
import {
  isTauriRuntime,
  setEmbeddedBackendPref as syncEmbeddedBackendPrefToRuntime,
} from '../components/local-ai/localAiIpc';
import { DEFAULT_ARABIC_FONT, normalizeStoredArabicFont } from '../core/arabicFonts';
import { isAutoLanguage, resolveNonSelfTargetLang } from '../core/languages';
import { api } from '../services/api';

export interface ProjectLanguageBridge {
  getOpenProjectEffectiveSourceLang: () => string | null;
  syncOpenProjectLanguages: (sourceLang: string, targetLang: string) => void;
}

let projectLanguageBridge: ProjectLanguageBridge | null = null;

export function registerProjectLanguageBridge(bridge: ProjectLanguageBridge): void {
  projectLanguageBridge = bridge;
}

export const VALID_STYLE_PRESETS: ReadonlyArray<StylePreset> = [
  'faithful_source',
  'modern_standard_arabic',
  'cinematic',
  'anime_casual',
  'documentary',
  'custom',
];

export function sanitizeStylePreset(value: unknown): StylePreset {
  if (typeof value === 'string' && (VALID_STYLE_PRESETS as readonly string[]).includes(value)) {
    return value as StylePreset;
  }
  return 'modern_standard_arabic';
}

export const DEFAULT_TRANSLATION_PRESETS: TranslationPresetSpec[] = [
  {
    id: 'best_quality',
    label_en: 'Best Quality',
    label_ar: 'أفضل جودة',
    description_en: 'Maximum accuracy with isolated line-by-line translation and strict QA.',
    description_ar: 'أقصى دقة عبر الترجمة سطراً بسطر وفحص جودة صارم.',
    batch_size: 1,
    prev_ctx: 4,
    next_ctx: 2,
    temperature: 0.1,
    repeat_penalty: 1.06,
    qa_mode: 'strict',
    glossary_injection: true,
    rich_character_context: false,
    auto_disable_prev_ctx_for_translategemma: false,
    recommended_speaker_prepass: true,
    recommended_second_pass_review: true,
    recommended_review_flagged_only: false,
  },
  {
    id: 'balanced',
    label_en: 'Balanced',
    label_ar: 'متوازن',
    description_en: 'Balanced speed and quality with standard QA checks.',
    description_ar: 'توازن بين السرعة والجودة مع فحص جودة قياسي.',
    batch_size: 5,
    prev_ctx: 3,
    next_ctx: 1,
    temperature: 0.15,
    repeat_penalty: 1.05,
    qa_mode: 'standard',
    glossary_injection: true,
    rich_character_context: false,
    auto_disable_prev_ctx_for_translategemma: true,
    recommended_speaker_prepass: null,
    recommended_second_pass_review: null,
    recommended_review_flagged_only: null,
  },
  {
    id: 'best_performance',
    label_en: 'Best Performance',
    label_ar: 'أفضل أداء',
    description_en: 'High-throughput batching with fast critical QA only.',
    description_ar: 'أعلى سرعة مع دفعات كبيرة وفحص سريع للأخطاء الحرجة فقط.',
    batch_size: 15,
    prev_ctx: 0,
    next_ctx: 0,
    temperature: 0.15,
    repeat_penalty: 1.03,
    qa_mode: 'fast',
    glossary_injection: true,
    rich_character_context: false,
    auto_disable_prev_ctx_for_translategemma: false,
    recommended_speaker_prepass: false,
    recommended_second_pass_review: false,
    recommended_review_flagged_only: false,
  },
  {
    id: 'anime_context',
    label_en: 'Anime & Rich Context',
    label_ar: 'سياق أنمي غني',
    description_en: 'Full speaker, character, gender, and surrounding scene context.',
    description_ar: 'سياق كامل للمتحدثين والشخصيات والجنس مع الحوار المحيط.',
    batch_size: 8,
    prev_ctx: 4,
    next_ctx: 1,
    temperature: 0.2,
    repeat_penalty: 1.05,
    qa_mode: 'strict',
    glossary_injection: true,
    rich_character_context: true,
    auto_disable_prev_ctx_for_translategemma: false,
    recommended_speaker_prepass: true,
    recommended_second_pass_review: true,
    recommended_review_flagged_only: true,
  },
  {
    id: 'custom',
    label_en: 'Custom',
    label_ar: 'مخصص',
    description_en: 'Uses your manually configured batch size and advanced parameters.',
    description_ar: 'يستخدم حجم الدفعة والإعدادات المتقدمة المخصصة يدوياً.',
    batch_size: null,
    prev_ctx: null,
    next_ctx: null,
    temperature: null,
    repeat_penalty: null,
    qa_mode: 'standard',
    glossary_injection: true,
    rich_character_context: false,
    auto_disable_prev_ctx_for_translategemma: false,
    recommended_speaker_prepass: null,
    recommended_second_pass_review: null,
    recommended_review_flagged_only: null,
  },
];

export type AppTheme = 'default' | 'light' | 'dark' | 'oled';
export type EmbeddedBackendPref = 'auto' | 'cuda' | 'vulkan' | 'cpu';

export function resolveBackendParams(
  pref: EmbeddedBackendPref,
  hw?: HardwareCapabilities | null
): { backend?: BackendKind; preferCuda: boolean } {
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
  return { preferCuda: Boolean(hw?.cuda_available), backend: undefined };
}

const THEME_STORAGE_KEY = 'subnova_theme_v1';
const EMBEDDED_BACKEND_STORAGE_KEY = 'subnova_embedded_backend_v1';

export function isValidAppTheme(value: unknown): value is AppTheme {
  return value === 'default' || value === 'light' || value === 'dark' || value === 'oled';
}

export function applyThemeToDocument(theme: AppTheme) {
  if (typeof document === 'undefined') return;
  const el = document.documentElement;
  el.dataset.theme = theme;
  if (theme === 'light') {
    el.classList.remove('dark');
  } else {
    el.classList.add('dark');
  }
}

function getStoredTheme(): AppTheme {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      const raw = window.localStorage.getItem(THEME_STORAGE_KEY);
      if (isValidAppTheme(raw)) return raw;
    }
  } catch {}
  return 'default';
}

function saveThemeToStorage(theme: AppTheme) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(THEME_STORAGE_KEY, theme);
    }
  } catch {}
}

function getStoredEmbeddedBackendPref(): EmbeddedBackendPref {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      const raw = window.localStorage.getItem(EMBEDDED_BACKEND_STORAGE_KEY);
      if (raw === 'auto' || raw === 'cuda' || raw === 'vulkan' || raw === 'cpu') {
        return raw;
      }
    }
  } catch {}
  return 'auto';
}

function saveEmbeddedBackendPref(pref: EmbeddedBackendPref) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(EMBEDDED_BACKEND_STORAGE_KEY, pref);
    }
  } catch {}
}

interface SettingsState {
  config: TranslationConfig;
  presets: TranslationPresetSpec[];
  apiKeys: Record<string, string>;
  endpoints: Record<string, string>;
  availableModels: string[];
  availableModelDetails: ProviderModelInfo[];
  isLoadingModels: boolean;
  reducedVisualEffects: boolean;
  theme: AppTheme;
  embeddedBackendPref: EmbeddedBackendPref;
  setTheme: (theme: AppTheme) => void;
  setEmbeddedBackendPref: (pref: EmbeddedBackendPref) => void;
  setProvider: (provider: TranslationConfig['provider']) => void;
  setModel: (model: string) => void;
  setSourceLang: (source_lang: string) => void;
  setTargetLang: (target_lang: string) => void;
  swapLanguages: () => void;
  syncLanguagesFromProject: (source_lang: string, target_lang: string) => void;
  setEndpointUrl: (url: string) => void;
  setApiKey: (key: string) => void;
  setPresets: (presets: TranslationPresetSpec[]) => void;
  setTranslationPreset: (presetId: TranslationPresetId) => void;
  hydratePresetsAndSettings: () => Promise<void>;
  setBatchSize: (size: number) => void;
  setConcurrency: (concurrency: number) => void;
  setTemperature: (temp: number) => void;
  setRepeatPenalty: (penalty: number) => void;
  setTopP: (top_p: number) => void;
  setMinP: (min_p: number) => void;
  setSmoothPcMode: (enabled: boolean) => void;
  setGpuYieldMs: (ms: number) => void;
  setLocalNumBatch: (numBatch: number) => void;
  setLocalNumCtx: (numCtx: number | null) => void;
  setContextPrevCount: (count: number) => void;
  setContextNextCount: (count: number) => void;
  setTranslateGemmaFastProfile: (mode: 'auto' | 'enabled' | 'disabled') => void;
  setGemma4FastProfile: (mode: 'auto' | 'enabled' | 'disabled') => void;
  applyTranslateGemmaPreset: () => void;
  setReducedVisualEffects: (enabled: boolean) => void;
  setStylePreset: (preset: TranslationConfig['style_preset']) => void;
  setCustomSystemPrompt: (prompt: string) => void;
  setCustomInstruction: (instruction: string) => void;
  setSkipSongs: (skip: boolean) => void;
  setSkipSigns: (skip: boolean) => void;
  setBidiRlmAnchor: (enabled: boolean) => void;
  setUseTranslationCache: (enabled: boolean) => void;
  setEnableVlmContext: (enabled: boolean) => void;
  setVlmMaxCueChars: (maxChars: number) => void;
  setSecondPassReview: (patch: Partial<SecondPassReviewConfig>) => void;
  setSpeakerPrepass: (patch: Partial<SpeakerPrepassConfig>) => void;
  setArabicFontName: (font: string) => void;
  setAvailableModels: (models: string[]) => void;
  setAvailableModelDetails: (details: ProviderModelInfo[]) => void;
  setIsLoadingModels: (loading: boolean) => void;
}

const STORAGE_KEY = 'subnova_settings_v2';
const API_KEYS_STORAGE_KEY = 'subnova_provider_keys_v2';
const ENDPOINTS_STORAGE_KEY = 'subnova_provider_endpoints_v2';
const UI_PERF_STORAGE_KEY = 'subnova_ui_perf_v2';
const PROVIDER_PROFILES_STORAGE_KEY = 'subnova_provider_profiles_v1';

interface ProviderProfile {
  model: string;
  batch_size: number;
  concurrency: number;
  temperature: number;
  context_prev_count: number;
  context_next_count: number;
  smooth_pc_mode?: boolean;
  gpu_yield_ms?: number;
  local_num_batch?: number;
  local_num_ctx?: number | null;
}

function getStoredProviderProfiles(): Record<string, ProviderProfile> {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = localStorage.getItem(PROVIDER_PROFILES_STORAGE_KEY);
    if (!raw) return {};
    return JSON.parse(raw) || {};
  } catch {
    return {};
  }
}

function saveProviderProfiles(profiles: Record<string, ProviderProfile>) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      localStorage.setItem(PROVIDER_PROFILES_STORAGE_KEY, JSON.stringify(profiles));
    }
  } catch {}
}

async function migrateLegacyApiKeysToVault(keys: Record<string, string>) {
  const entries = Object.entries(keys).filter(([, v]) => typeof v === 'string' && v.trim().length > 0);
  if (entries.length === 0) {
    try {
      localStorage.removeItem(API_KEYS_STORAGE_KEY);
    } catch {}
    return;
  }
  try {
    await Promise.all(entries.map(([provider, key]) => api.saveProviderKey(provider, key.trim())));
    if (typeof window !== 'undefined' && window.localStorage) {
      localStorage.removeItem(API_KEYS_STORAGE_KEY);
    }
  } catch {
    // Keep legacy keys in localStorage until backend vault migration succeeds
  }
}

if (typeof window !== 'undefined' && window.localStorage) {
  const legacyKeys = getStoredApiKeys();
  if (Object.keys(legacyKeys).length > 0) {
    void migrateLegacyApiKeysToVault(legacyKeys);
  }
}

function getStoredReducedVisualEffects(): boolean {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return true;
    const raw = localStorage.getItem(UI_PERF_STORAGE_KEY);
    if (!raw) return true;
    const parsed = JSON.parse(raw);
    return parsed?.reducedVisualEffects !== undefined ? Boolean(parsed.reducedVisualEffects) : true;
  } catch {
    return true;
  }
}

function saveReducedVisualEffects(enabled: boolean) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      localStorage.setItem(UI_PERF_STORAGE_KEY, JSON.stringify({ reducedVisualEffects: enabled }));
    }
  } catch {}
}

function getStoredApiKeys(): Record<string, string> {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = localStorage.getItem(API_KEYS_STORAGE_KEY);
    if (!raw) return {};
    return JSON.parse(raw) || {};
  } catch {
    return {};
  }
}

function saveApiKeysToStorage(_apiKeys: Record<string, string>) {
  // Never persist plaintext API keys in localStorage
}

function getStoredEndpoints(): Record<string, string> {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = localStorage.getItem(ENDPOINTS_STORAGE_KEY);
    if (!raw) return {};
    return JSON.parse(raw) || {};
  } catch {
    return {};
  }
}

function saveEndpointsToStorage(endpoints: Record<string, string>) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      localStorage.setItem(ENDPOINTS_STORAGE_KEY, JSON.stringify(endpoints));
    }
  } catch {}
}

function getStoredConfig(): TranslationConfig | null {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return null;
    const savedRaw = localStorage.getItem(STORAGE_KEY);
    if (!savedRaw) return null;
    const parsed = JSON.parse(savedRaw);
    if (parsed && typeof parsed === 'object') {
      return parsed as TranslationConfig;
    }
    return null;
  } catch {
    return null;
  }
}

function saveConfigToStorage(config: TranslationConfig) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      // Sanitize api_key from main stored config to prevent plaintext leak
      const safeConfig = { ...config, api_key: '' };
      localStorage.setItem(STORAGE_KEY, JSON.stringify(safeConfig));
    }
  } catch {}
}

const LOCAL_PROVIDERS = ['ollama', 'lmstudio', 'llamacpp', 'vllm', 'embedded'];

export const DEFAULT_PROVIDER_ENDPOINTS: Record<string, string> = {
  ollama: 'http://127.0.0.1:11434',
  lmstudio: 'http://127.0.0.1:1234/v1',
  llamacpp: 'http://127.0.0.1:8080/v1',
  vllm: 'http://127.0.0.1:8000/v1',
  embedded: '',
  openai: 'https://api.openai.com/v1',
  deepseek: 'https://api.deepseek.com/v1',
  groq: 'https://api.groq.com/openai/v1',
  openrouter: 'https://openrouter.ai/api/v1',
  gemini: '',
  claude: '',
};

function resolveProviderEndpoint(
  provider: string,
  storedMap: Record<string, string>,
  fallbackUrl?: string
): string {
  const mapped = (storedMap[provider] || '').trim();
  const fallback = (fallbackUrl || '').trim();
  const defaultEp = DEFAULT_PROVIDER_ENDPOINTS[provider] ?? '';
  let resolved = mapped || fallback || defaultEp;
  // Prevent Ollama's 11434 default from leaking into LM Studio / llamacpp / vLLM configs
  if (provider === 'lmstudio' && /^https?:\/\/(localhost|127\.0\.0\.1):11434\/?$/i.test(resolved)) {
    resolved = DEFAULT_PROVIDER_ENDPOINTS.lmstudio;
  }
  return resolved;
}

const defaultConfig: TranslationConfig = {
  provider: 'ollama',
  endpoint_url: 'http://127.0.0.1:11434',
  api_key: '',
  model: 'llama3:latest',
  source_lang: 'English',
  target_lang: 'Arabic',
  style_preset: 'faithful_source',
  custom_system_prompt: '',
  translation_preset: 'balanced',
  qa_mode: 'standard',
  glossary_injection: true,
  batch_size_explicit: true,
  batch_size: 5,
  concurrency: 1,
  temperature: 0.15,
  repeat_penalty: 1.05,
  top_p: 0.85,
  min_p: 0.05,
  context_prev_count: 3,
  context_next_count: 1,
  gpu_yield_ms: 0,
  smooth_pc_mode: false,
  local_num_batch: 256,
  local_num_ctx: null,
  translategemma_fast_profile: 'auto',
  gemma4_fast_profile: 'auto',
  skip_songs: true,
  skip_signs: false,
  bidi_rlm_anchor: true,
  use_translation_cache: true,
  enable_vlm_context: false,
  vlm_max_cue_chars: 32,
  second_pass_review: {
    enabled: false,
    chunk_size: 25,
    flagged_only: false,
    model_override: null,
  },
  speaker_prepass: {
    enabled: false,
    overwrite_existing: false,
    confidence_threshold: 0.65,
    pause_on_low_confidence: false,
    chunk_size: null,
    model_override: null,
  },
  arabic_font_name: DEFAULT_ARABIC_FONT,
};

const BIDI_RLM_MIGRATION_KEY = 'subnova_bidi_rlm_default_v2';

function readBidiRlmMigrationState(): string | null {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      return window.localStorage.getItem(BIDI_RLM_MIGRATION_KEY);
    }
  } catch {}
  return null;
}

function writeBidiRlmMigrationState(value: 'migrated' | 'explicit'): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(BIDI_RLM_MIGRATION_KEY, value);
    }
  } catch {}
}

const hadStoredConfig = getStoredConfig() !== null;
const storedConfig: Partial<TranslationConfig> = getStoredConfig() || {};
const storedApiKeys: Record<string, string> = getStoredApiKeys();
const storedEndpoints: Record<string, string> = getStoredEndpoints();

const initialProvider = storedConfig.provider || defaultConfig.provider;
const initialApiKey = storedApiKeys[initialProvider] || storedConfig.api_key || '';
const initialEndpoint = resolveProviderEndpoint(initialProvider, storedEndpoints, storedConfig.endpoint_url);
const initialIsLocal = LOCAL_PROVIDERS.includes(initialProvider);
const initialSmoothMode =
  storedConfig.smooth_pc_mode !== undefined ? storedConfig.smooth_pc_mode : initialIsLocal;
// Honor user's chosen batch_size freely (1..50) across local and cloud providers
const initialBatchSize = Math.max(
  1,
  Math.min(50, storedConfig.batch_size ?? defaultConfig.batch_size)
);
const initialConcurrency =
  initialIsLocal && initialSmoothMode
    ? 1
    : (storedConfig.concurrency ?? defaultConfig.concurrency);
const isLegacySmoothYield = storedConfig.local_num_batch === undefined && storedConfig.gpu_yield_ms === 60;
const initialGpuYieldMs = initialIsLocal
  ? (initialSmoothMode
      ? (isLegacySmoothYield ? 150 : Math.max(20, storedConfig.gpu_yield_ms ?? 150))
      : (storedConfig.gpu_yield_ms ?? 0))
  : 0;
const initialLocalNumBatch = initialIsLocal
  ? (storedConfig.local_num_batch ?? (initialSmoothMode ? 256 : 512))
  : undefined;
const initialLocalNumCtx = initialIsLocal ? (storedConfig.local_num_ctx ?? null) : null;

let initialBidiRlmAnchor: boolean;
let shouldPersistBidiMigration = false;
if (storedConfig.bidi_rlm_anchor === undefined || storedConfig.bidi_rlm_anchor === null) {
  initialBidiRlmAnchor = true;
} else if (storedConfig.bidi_rlm_anchor === false && readBidiRlmMigrationState() !== 'explicit') {
  initialBidiRlmAnchor = true;
  writeBidiRlmMigrationState('migrated');
  shouldPersistBidiMigration = true;
} else {
  initialBidiRlmAnchor = storedConfig.bidi_rlm_anchor;
}

const initialStylePreset =
  storedConfig.style_preset !== undefined
    ? sanitizeStylePreset(storedConfig.style_preset)
    : defaultConfig.style_preset;
const shouldPersistStylePresetSanitization =
  storedConfig.style_preset !== undefined && initialStylePreset !== storedConfig.style_preset;

const initialConfig: TranslationConfig = {
  ...defaultConfig,
  ...storedConfig,
  provider: initialProvider,
  api_key: initialApiKey,
  endpoint_url: initialEndpoint,
  style_preset: initialStylePreset,
  batch_size: initialBatchSize,
  concurrency: initialConcurrency,
  gpu_yield_ms: initialGpuYieldMs,
  smooth_pc_mode: initialSmoothMode,
  local_num_batch: initialLocalNumBatch,
  local_num_ctx: initialLocalNumCtx,
  bidi_rlm_anchor: initialBidiRlmAnchor,
  second_pass_review: {
    ...defaultConfig.second_pass_review!,
    ...(storedConfig.second_pass_review ?? {}),
  },
  speaker_prepass: {
    ...defaultConfig.speaker_prepass!,
    ...(storedConfig.speaker_prepass ?? {}),
  },
  arabic_font_name: normalizeStoredArabicFont(storedConfig.arabic_font_name),
};

if (shouldPersistBidiMigration || shouldPersistStylePresetSanitization) {
  saveConfigToStorage(initialConfig);
}

const initialTheme = getStoredTheme();
applyThemeToDocument(initialTheme);

const initialEmbeddedBackendPref = getStoredEmbeddedBackendPref();
if (isTauriRuntime()) {
  void syncEmbeddedBackendPrefToRuntime(initialEmbeddedBackendPref).catch(() => {});
}

export const useSettingsStore = create<SettingsState>((set, get) => ({
  config: initialConfig,
  presets: DEFAULT_TRANSLATION_PRESETS,
  apiKeys: {
    ...storedApiKeys,
    [initialConfig.provider]: initialConfig.api_key || '',
  },
  endpoints: {
    ...storedEndpoints,
    [initialConfig.provider]: initialConfig.endpoint_url || '',
  },
  availableModels: [],
  availableModelDetails: [],
  isLoadingModels: false,
  reducedVisualEffects: getStoredReducedVisualEffects(),
  theme: initialTheme,
  embeddedBackendPref: initialEmbeddedBackendPref,

  setTheme: (theme) => {
    const safeTheme: AppTheme = isValidAppTheme(theme) ? theme : 'default';
    applyThemeToDocument(safeTheme);
    saveThemeToStorage(safeTheme);
    set({ theme: safeTheme });
  },

  setEmbeddedBackendPref: (embeddedBackendPref) => {
    saveEmbeddedBackendPref(embeddedBackendPref);
    set({ embeddedBackendPref });
    if (isTauriRuntime()) {
      void syncEmbeddedBackendPrefToRuntime(embeddedBackendPref).catch(() => {});
    }
  },

  setProvider: (provider) => {
    const { config: cur, apiKeys, endpoints } = get();
    const profiles = getStoredProviderProfiles();
    const isCurLocal = LOCAL_PROVIDERS.includes(cur.provider);
    profiles[cur.provider] = {
      model: cur.model,
      batch_size: cur.batch_size,
      concurrency: cur.concurrency,
      temperature: cur.temperature,
      context_prev_count: cur.context_prev_count,
      context_next_count: cur.context_next_count,
      ...(isCurLocal
        ? {
            smooth_pc_mode: cur.smooth_pc_mode,
            gpu_yield_ms: cur.gpu_yield_ms,
            local_num_batch: cur.local_num_batch,
            local_num_ctx: cur.local_num_ctx,
          }
        : {}),
    };
    saveProviderProfiles(profiles);
    const savedProfile = profiles[provider];
    let defaultEndpoint = cur.endpoint_url;
    let model = cur.model;
    let batchSize = cur.batch_size;
    let concurrency = cur.concurrency;

    if (provider === 'ollama') {
      defaultEndpoint = 'http://127.0.0.1:11434';
      model = 'llama3:latest';
      batchSize = 6;
      concurrency = 1;
    } else if (provider === 'lmstudio') {
      defaultEndpoint = 'http://127.0.0.1:1234/v1';
      model = 'local-model';
      batchSize = 6;
      concurrency = 1;
    } else if (provider === 'gemini') {
      defaultEndpoint = '';
      model = 'gemini-2.0-flash';
      batchSize = 25;
      concurrency = 3;
    } else if (provider === 'openai') {
      defaultEndpoint = 'https://api.openai.com/v1';
      model = 'gpt-4o-mini';
      batchSize = 25;
      concurrency = 3;
    } else if (provider === 'claude') {
      defaultEndpoint = '';
      model = 'claude-3-5-haiku-20241022';
      batchSize = 20;
      concurrency = 2;
    } else if (provider === 'deepseek') {
      defaultEndpoint = 'https://api.deepseek.com/v1';
      model = 'deepseek-chat';
      batchSize = 20;
      concurrency = 2;
    } else if (provider === 'groq') {
      defaultEndpoint = 'https://api.groq.com/openai/v1';
      model = 'llama-3.3-70b-versatile';
      batchSize = 25;
      concurrency = 3;
    } else if (provider === 'openrouter') {
      defaultEndpoint = 'https://openrouter.ai/api/v1';
      model = 'google/gemini-2.0-flash-001';
      batchSize = 20;
      concurrency = 2;
    } else if (provider === 'llamacpp') {
      defaultEndpoint = 'http://127.0.0.1:8080/v1';
      model = 'default';
      batchSize = 6;
      concurrency = 1;
    } else if (provider === 'vllm') {
      defaultEndpoint = 'http://127.0.0.1:8000/v1';
      model = 'default';
      batchSize = 6;
      concurrency = 1;
    } else if (provider === 'embedded') {
      defaultEndpoint = '';
      model = cur.provider === 'embedded' ? cur.model : '';
      batchSize = 6;
      concurrency = 1;
    }

    const isLocal = LOCAL_PROVIDERS.includes(provider);
    const temperature = isLocal ? 0.15 : 0.3;
    const repeat_penalty = isLocal ? 1.18 : 1.0;
    const top_p = isLocal ? 0.85 : 1.0;
    const min_p = isLocal ? 0.05 : 0.0;
    const context_prev_count = 3;
    const context_next_count = 1;
    const smooth_pc_mode = isLocal ? (savedProfile?.smooth_pc_mode ?? true) : false;
    const gpu_yield_ms = isLocal ? (savedProfile?.gpu_yield_ms ?? (smooth_pc_mode ? 150 : 0)) : 0;
    const local_num_batch = isLocal ? (savedProfile?.local_num_batch ?? (smooth_pc_mode ? 256 : 512)) : undefined;
    const local_num_ctx = isLocal ? (savedProfile?.local_num_ctx ?? null) : null;

    const endpoint = resolveProviderEndpoint(provider, endpoints, defaultEndpoint);
    const activeKey = apiKeys[provider] || '';

    const nextBatchSize = savedProfile?.batch_size ?? batchSize;
    const nextConcurrency = savedProfile?.concurrency ?? (isLocal && smooth_pc_mode ? 1 : concurrency);
    const nextTemperature = savedProfile?.temperature ?? temperature;
    const nextContextPrev = savedProfile?.context_prev_count ?? context_prev_count;
    const nextContextNext = savedProfile?.context_next_count ?? context_next_count;

    let nextPreset = cur.translation_preset;
    let nextBatchSizeExplicit = cur.batch_size_explicit;
    if (nextPreset && nextPreset !== 'custom') {
      const activeSpec = get().presets.find((p) => p.id === nextPreset);
      if (
        activeSpec &&
        ((activeSpec.batch_size !== null && activeSpec.batch_size !== nextBatchSize) ||
          (activeSpec.temperature !== null && activeSpec.temperature !== nextTemperature) ||
          (activeSpec.prev_ctx !== null && activeSpec.prev_ctx !== nextContextPrev) ||
          (activeSpec.next_ctx !== null && activeSpec.next_ctx !== nextContextNext))
      ) {
        nextPreset = 'custom';
        nextBatchSizeExplicit = true;
      }
    }

    const updated: TranslationConfig = {
      ...cur,
      provider,
      endpoint_url: endpoint,
      api_key: activeKey,
      model: savedProfile?.model ?? model,
      batch_size: nextBatchSize,
      concurrency: nextConcurrency,
      temperature: nextTemperature,
      context_prev_count: nextContextPrev,
      context_next_count: nextContextNext,
      translation_preset: nextPreset,
      batch_size_explicit: nextBatchSizeExplicit,
      repeat_penalty,
      top_p,
      min_p,
      gpu_yield_ms,
      smooth_pc_mode,
      local_num_batch,
      local_num_ctx,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setModel: (model) => {
    const cur = get().config;
    const isTG = /translategemma|translate-gemma/i.test(model || '');
    const hasExplicitPreset = Boolean(cur.translation_preset && cur.translation_preset !== 'auto');
    const updated: TranslationConfig = {
      ...cur,
      model,
      ...(!hasExplicitPreset && isTG
        ? {
            temperature: 0.15,
            repeat_penalty: 1.06,
            top_p: 0.9,
            min_p: 0.05,
            context_prev_count: 0,
            context_next_count: 0,
          }
        : {}),
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setSourceLang: (source_lang) => {
    const cur = get().config;
    const nextSource = (source_lang || '').trim() || 'auto';
    const adjustedTarget = resolveNonSelfTargetLang(nextSource, cur.target_lang);
    const nextTarget = adjustedTarget ?? (cur.target_lang || 'Arabic');
    const updated: TranslationConfig = {
      ...cur,
      source_lang: nextSource,
      target_lang: nextTarget,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
    projectLanguageBridge?.syncOpenProjectLanguages(nextSource, nextTarget);
  },

  setTargetLang: (target_lang) => {
    const cur = get().config;
    const trimmed = (target_lang || '').trim();
    const nextTarget = !trimmed || isAutoLanguage(trimmed) ? 'Arabic' : trimmed;
    const adjustedSource = resolveNonSelfTargetLang(nextTarget, cur.source_lang);
    const nextSource = adjustedSource ?? (cur.source_lang || 'English');
    const updated: TranslationConfig = {
      ...cur,
      source_lang: nextSource,
      target_lang: nextTarget,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
    projectLanguageBridge?.syncOpenProjectLanguages(nextSource, nextTarget);
  },

  swapLanguages: () => {
    const cur = get().config;
    let resolvedSource = cur.source_lang;
    if (isAutoLanguage(resolvedSource)) {
      const projLang = projectLanguageBridge?.getOpenProjectEffectiveSourceLang();
      resolvedSource = projLang && !isAutoLanguage(projLang) ? projLang : 'English';
    }
    const nextSource = (cur.target_lang || '').trim() || 'Arabic';
    let nextTarget = resolvedSource;
    const adjustedTarget = resolveNonSelfTargetLang(nextSource, nextTarget);
    if (adjustedTarget) {
      nextTarget = adjustedTarget;
    }
    const updated: TranslationConfig = {
      ...cur,
      source_lang: nextSource,
      target_lang: nextTarget,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
    projectLanguageBridge?.syncOpenProjectLanguages(nextSource, nextTarget);
  },

  syncLanguagesFromProject: (source_lang, target_lang) => {
    const cur = get().config;
    const nextSource = (source_lang || '').trim() || cur.source_lang || 'English';
    const rawTarget = (target_lang || '').trim() || cur.target_lang || 'Arabic';
    const safeTarget = isAutoLanguage(rawTarget) ? 'Arabic' : rawTarget;
    const nextTarget = resolveNonSelfTargetLang(nextSource, safeTarget) ?? safeTarget;
    if (cur.source_lang === nextSource && cur.target_lang === nextTarget) return;
    const updated: TranslationConfig = {
      ...cur,
      source_lang: nextSource,
      target_lang: nextTarget,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setPresets: (presets) => set({ presets }),

  setTranslationPreset: (presetId) => {
    const cur = get().config;
    const spec = get().presets.find((p) => p.id === presetId);
    const curPrepass = cur.speaker_prepass ?? defaultConfig.speaker_prepass!;
    const curReview = cur.second_pass_review ?? defaultConfig.second_pass_review!;

    const nextPrepass =
      typeof spec?.recommended_speaker_prepass === 'boolean'
        ? { ...curPrepass, enabled: spec.recommended_speaker_prepass }
        : curPrepass;
    let nextReview = curReview;
    if (typeof spec?.recommended_second_pass_review === 'boolean') {
      nextReview = { ...nextReview, enabled: spec.recommended_second_pass_review };
    }
    if (typeof spec?.recommended_review_flagged_only === 'boolean') {
      nextReview = { ...nextReview, flagged_only: spec.recommended_review_flagged_only };
    }

    const updated: TranslationConfig =
      presetId !== 'custom' && spec
        ? {
            ...cur,
            translation_preset: presetId,
            batch_size: spec.batch_size ?? cur.batch_size,
            context_prev_count: spec.prev_ctx ?? cur.context_prev_count,
            context_next_count: spec.next_ctx ?? cur.context_next_count,
            temperature: spec.temperature ?? cur.temperature,
            repeat_penalty: spec.repeat_penalty ?? cur.repeat_penalty,
            qa_mode: spec.qa_mode,
            glossary_injection: spec.glossary_injection,
            batch_size_explicit: true,
            speaker_prepass: nextPrepass,
            second_pass_review: nextReview,
          }
        : {
            ...cur,
            translation_preset: 'custom',
            batch_size_explicit: true,
          };
    saveConfigToStorage(updated);
    set({ config: updated });
    api
      .saveTranslationSettings({
        translation_preset: updated.translation_preset,
        batch_size: updated.batch_size,
      })
      .catch(() => {});
  },

  hydratePresetsAndSettings: async () => {
    if (isTauriRuntime()) {
      void syncEmbeddedBackendPrefToRuntime(get().embeddedBackendPref).catch(() => {});
    }
    try {
      const [presetRes, settingsRes] = await Promise.all([
        api.getTranslationPresets().catch(() => null),
        api.getTranslationSettings().catch(() => null),
      ]);
      if (presetRes?.presets && presetRes.presets.length > 0) {
        set({ presets: presetRes.presets });
      }
      if (!hadStoredConfig && settingsRes) {
        const savedPreset = settingsRes.translation_preset;
        if (savedPreset && savedPreset !== 'auto' && savedPreset !== 'custom') {
          const spec = (presetRes?.presets || get().presets).find((p) => p.id === savedPreset);
          if (spec) {
            const cur = get().config;
            const updated: TranslationConfig = {
              ...cur,
              translation_preset: savedPreset,
              batch_size: Math.max(1, Math.min(50, settingsRes.batch_size || spec.batch_size || cur.batch_size)),
              context_prev_count: spec.prev_ctx ?? cur.context_prev_count,
              context_next_count: spec.next_ctx ?? cur.context_next_count,
              temperature: spec.temperature ?? cur.temperature,
              repeat_penalty: spec.repeat_penalty ?? cur.repeat_penalty,
              qa_mode: spec.qa_mode,
              glossary_injection: spec.glossary_injection,
              batch_size_explicit: true,
            };
            saveConfigToStorage(updated);
            set({ config: updated });
          }
        } else if (savedPreset === 'custom' && settingsRes.batch_size) {
          const cur = get().config;
          const updated: TranslationConfig = {
            ...cur,
            translation_preset: 'custom',
            batch_size: Math.max(1, Math.min(50, settingsRes.batch_size)),
            batch_size_explicit: true,
          };
          saveConfigToStorage(updated);
          set({ config: updated });
        }
      }
    } catch {}
  },

  setContextPrevCount: (count) => {
    const clamped = Math.max(0, Math.min(10, Math.round(count)));
    const updated: TranslationConfig = {
      ...get().config,
      context_prev_count: clamped,
      translation_preset: 'custom',
      batch_size_explicit: true,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setContextNextCount: (count) => {
    const clamped = Math.max(0, Math.min(10, Math.round(count)));
    const updated: TranslationConfig = {
      ...get().config,
      context_next_count: clamped,
      translation_preset: 'custom',
      batch_size_explicit: true,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  applyTranslateGemmaPreset: () => {
    get().setTranslationPreset('best_quality');
  },

  setEndpointUrl: (endpoint_url) => {
    const { config, endpoints } = get();
    const updatedEndpoints = { ...endpoints, [config.provider]: endpoint_url };
    saveEndpointsToStorage(updatedEndpoints);
    const updated = { ...config, endpoint_url };
    saveConfigToStorage(updated);
    set({ config: updated, endpoints: updatedEndpoints });
  },

  setApiKey: (api_key) => {
    const { config, apiKeys } = get();
    const updatedKeys = { ...apiKeys, [config.provider]: api_key };
    saveApiKeysToStorage(updatedKeys);
    const updated = { ...config, api_key };
    saveConfigToStorage(updated);
    set({ config: updated, apiKeys: updatedKeys });
  },

  setBatchSize: (batch_size) => {
    const cur = get().config;
    const safeBatch = Math.max(1, Math.min(50, Math.round(batch_size) || 1));
    const updated: TranslationConfig = {
      ...cur,
      batch_size: safeBatch,
      translation_preset: 'custom',
      batch_size_explicit: true,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
    api
      .saveTranslationSettings({ translation_preset: 'custom', batch_size: safeBatch })
      .catch(() => {});
  },

  setConcurrency: (concurrency) => {
    const cur = get().config;
    const isLocal = LOCAL_PROVIDERS.includes(cur.provider);
    // If user explicitly increases local concurrency > 1, turn off Smooth PC Mode so reload preserves their choice
    const updated: TranslationConfig = {
      ...cur,
      concurrency,
      ...(isLocal && concurrency > 1 ? { smooth_pc_mode: false, gpu_yield_ms: 0 } : {}),
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setSmoothPcMode: (enabled) => {
    const cur = get().config;
    const isLocal = LOCAL_PROVIDERS.includes(cur.provider);
    const updated: TranslationConfig = {
      ...cur,
      smooth_pc_mode: enabled,
      concurrency: enabled ? 1 : cur.concurrency,
      batch_size: cur.batch_size,
      gpu_yield_ms: enabled ? (cur.gpu_yield_ms && cur.gpu_yield_ms >= 60 ? cur.gpu_yield_ms : 150) : 0,
      local_num_batch: isLocal ? (enabled ? 256 : 512) : cur.local_num_batch,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setGpuYieldMs: (gpu_yield_ms) => {
    const clamped = Math.max(0, Math.min(2000, Math.round(gpu_yield_ms)));
    const updated = { ...get().config, gpu_yield_ms: clamped };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setLocalNumBatch: (local_num_batch) => {
    const clamped = Math.max(32, Math.min(2048, Math.round(local_num_batch)));
    const updated = { ...get().config, local_num_batch: clamped };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setLocalNumCtx: (local_num_ctx) => {
    const safeCtx = local_num_ctx === null ? null : Math.max(512, Math.min(16384, Math.round(local_num_ctx)));
    const updated = { ...get().config, local_num_ctx: safeCtx };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setReducedVisualEffects: (reducedVisualEffects) => {
    saveReducedVisualEffects(reducedVisualEffects);
    set({ reducedVisualEffects });
  },

  setTemperature: (temperature) => {
    const updated: TranslationConfig = {
      ...get().config,
      temperature,
      translation_preset: 'custom',
      batch_size_explicit: true,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setRepeatPenalty: (repeat_penalty) => {
    const updated: TranslationConfig = {
      ...get().config,
      repeat_penalty,
      translation_preset: 'custom',
      batch_size_explicit: true,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setTopP: (top_p) => {
    const updated = { ...get().config, top_p };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setMinP: (min_p) => {
    const updated = { ...get().config, min_p };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setStylePreset: (style_preset) => {
    const safeStylePreset = sanitizeStylePreset(style_preset);
    const updated = { ...get().config, style_preset: safeStylePreset };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setCustomSystemPrompt: (custom_system_prompt) => {
    const updated = { ...get().config, custom_system_prompt };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setCustomInstruction: (custom_instruction) => {
    const updated = { ...get().config, custom_instruction };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setSkipSongs: (skip_songs) => {
    const updated = { ...get().config, skip_songs };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setSkipSigns: (skip_signs) => {
    const updated = { ...get().config, skip_signs };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setBidiRlmAnchor: (bidi_rlm_anchor) => {
    writeBidiRlmMigrationState('explicit');
    const updated = { ...get().config, bidi_rlm_anchor };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setUseTranslationCache: (use_translation_cache) => {
    const updated = { ...get().config, use_translation_cache };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setEnableVlmContext: (enable_vlm_context) => {
    const cur = get().config;
    const updated = {
      ...cur,
      enable_vlm_context,
      vlm_max_cue_chars: cur.vlm_max_cue_chars ?? 32,
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setVlmMaxCueChars: (maxChars) => {
    const clamped = Number.isFinite(maxChars) ? Math.max(4, Math.min(120, Math.round(maxChars))) : 32;
    const updated = { ...get().config, vlm_max_cue_chars: clamped };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setSecondPassReview: (patch) => {
    const cur = get().config.second_pass_review ?? {
      enabled: false,
      chunk_size: 25,
      flagged_only: false,
      model_override: null,
    };
    const nextChunk =
      patch.chunk_size !== undefined && Number.isFinite(patch.chunk_size)
        ? Math.max(20, Math.min(30, Math.round(patch.chunk_size)))
        : cur.chunk_size;
    const updated: TranslationConfig = {
      ...get().config,
      second_pass_review: {
        ...cur,
        ...patch,
        chunk_size: nextChunk,
      },
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setSpeakerPrepass: (patch) => {
    const cur = get().config.speaker_prepass ?? {
      enabled: false,
      overwrite_existing: false,
      confidence_threshold: 0.65,
      pause_on_low_confidence: false,
      chunk_size: null,
      model_override: null,
    };
    const nextThreshold =
      patch.confidence_threshold !== undefined && Number.isFinite(patch.confidence_threshold)
        ? Math.max(0.1, Math.min(0.95, patch.confidence_threshold))
        : cur.confidence_threshold;
    const nextChunk =
      patch.chunk_size !== undefined && patch.chunk_size !== null && Number.isFinite(patch.chunk_size)
        ? Math.max(15, Math.min(40, Math.round(patch.chunk_size)))
        : patch.chunk_size === null
          ? null
          : cur.chunk_size;
    const updated: TranslationConfig = {
      ...get().config,
      speaker_prepass: {
        ...cur,
        ...patch,
        confidence_threshold: nextThreshold,
        chunk_size: nextChunk,
      },
    };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setArabicFontName: (arabic_font_name) => {
    const updated = { ...get().config, arabic_font_name };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setTranslateGemmaFastProfile: (translategemma_fast_profile) => {
    const updated = { ...get().config, translategemma_fast_profile };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setGemma4FastProfile: (gemma4_fast_profile) => {
    const updated = { ...get().config, gemma4_fast_profile };
    saveConfigToStorage(updated);
    set({ config: updated });
  },

  setAvailableModels: (availableModels) => set({ availableModels }),
  setAvailableModelDetails: (availableModelDetails) => set({ availableModelDetails }),
  setIsLoadingModels: (isLoadingModels) => set({ isLoadingModels }),
}));
