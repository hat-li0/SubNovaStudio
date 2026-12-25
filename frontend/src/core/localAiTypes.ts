/**
 * Shared TypeScript contracts and IPC constants for the Embedded Local AI Engine.
 * Frozen during Phase 2 prep so frontend UI and Rust Tauri commands stay in lockstep.
 */

export type GpuVendor = 'nvidia' | 'amd' | 'intel' | 'unknown';

export interface GpuAdapterInfo {
  name: string;
  vendor: GpuVendor;
  vendor_id: number;
  device_id: number;
  dedicated_vram_mb: number;
  shared_system_mb: number;
  is_discrete: boolean;
  is_software: boolean;
}

export type BackendKind = 'vulkan' | 'cuda' | 'cpu_avx2' | 'cpu_no_avx';

export interface HardwareCapabilities {
  gpus: GpuAdapterInfo[];
  primary_gpu?: GpuAdapterInfo | null;
  total_ram_mb: number;
  available_ram_mb: number;
  free_disk_mb: number;
  cpu_cores: number;
  has_avx2: boolean;
  usable_memory_mb: number;
  recommended_backend: BackendKind;
  cuda_available: boolean;
  is_hybrid_laptop: boolean;
  is_cpu_only: boolean;
}

export type ModelTier =
  | 'tier0_cloud_recommended'
  | 'tier1_compact'
  | 'tier2_balanced'
  | 'tier3_pro';

export type QualityBadge = 'weak' | 'medium' | 'balanced_pro' | 'top_local';

export interface CatalogModel {
  id: string;
  display_name: string;
  repo_id: string;
  filename: string;
  url: string;
  size_bytes: number;
  sha256: string;
  tier: ModelTier;
  is_primary_for_tier: boolean;
  min_usable_mb: number;
  total_layers: number;
  active_weight_gb?: number;
  estimated_tok_s_hint: string;
  speed_tier_ar?: string;
  speed_tier_en?: string;
  estimated_tok_s_min?: number;
  estimated_tok_s_max?: number;
  measured_tok_s?: number | null;
  is_speed_measured?: boolean;
  quality_badge: QualityBadge;
  quality_label_ar: string;
  quality_label_en?: string;
  verdict_ar: string;
  verdict_en?: string;
  upgrade_hint_ar: string;
  upgrade_hint_en?: string;
  extra_args: string[];
}

export interface ModelRecommendation {
  tier: ModelTier;
  recommended_model?: CatalogModel | null;
  all_models: CatalogModel[];
  quality_badge: QualityBadge;
  quality_label_ar: string;
  quality_label_en?: string;
  verdict_ar: string;
  verdict_en?: string;
  upgrade_hint_ar: string;
  upgrade_hint_en?: string;
  recommend_cloud_fallback: boolean;
  suggested_ngl: number;
  is_hybrid_override: boolean;
  hybrid_warning_ar?: string | null;
  hybrid_warning_en?: string | null;
}

export type DownloadPhase =
  | 'pending'
  | 'downloading'
  | 'verifying'
  | 'extracting'
  | 'self_testing'
  | 'completed'
  | 'paused'
  | 'cancelled'
  | 'failed';

export interface DownloadProgressEvent {
  task_id: string;
  item_id: string;
  item_label_ar: string;
  phase: DownloadPhase;
  downloaded_bytes: number;
  total_bytes: number;
  percent: number;
  speed_mb_s: number;
  eta_secs?: number | null;
  error?: string | null;
}

export type EngineLifecycleState =
  | 'idle'
  | 'loading'
  | 'ready'
  | 'auto_recovered'
  | 'stopped'
  | 'error';

export interface EngineStatusEvent {
  state: EngineLifecycleState;
  backend?: BackendKind | null;
  model_id?: string | null;
  port?: number | null;
  ctx_size?: number | null;
  ngl?: number | null;
  notice_ar?: string | null;
  notice_en?: string | null;
}

export type ModelSource = 'catalog' | 'imported';

export interface InstalledModelEntry {
  id: string;
  display_name: string;
  path: string;
  size_bytes: number;
  source: ModelSource;
  is_active: boolean;
  file_exists: boolean;
  compatibility_hint_ar: string;
  compatibility_hint_en?: string;
  estimated_hybrid_ngl: number;
  extra_args: string[];
}

export interface TokenTelemetrySnapshot {
  last_completion_tokens: number;
  last_prompt_tokens: number;
  session_completion_tokens: number;
  session_prompt_tokens: number;
  tokens_per_second: number;
  active_model?: string | null;
  is_generating: boolean;
  is_actual_usage: boolean;
}

export const LOCAL_AI_EVENTS = {
  downloadProgress: 'local_ai:download_progress',
  engineStatus: 'local_ai:engine_status',
  engineNotice: 'local_ai:engine_notice',
  tokenTelemetry: 'local-ai:token-telemetry',
} as const;

export const LOCAL_AI_COMMANDS = {
  probeHardware: 'local_ai_probe_hardware',
  getRecommendation: 'local_ai_get_recommendation',
  setupEngineAndModel: 'local_ai_setup_engine_and_model',
  pauseDownload: 'local_ai_pause_download',
  resumeDownload: 'local_ai_resume_download',
  cancelDownload: 'local_ai_cancel_download',
  getEngineStatus: 'local_ai_get_engine_status',
  startEngine: 'local_ai_start_engine',
  stopEngine: 'local_ai_stop_engine',
  listInstalledModels: 'local_ai_list_installed_models',
  importModel: 'local_ai_import_model',
  deleteModel: 'local_ai_delete_model',
  selectModel: 'local_ai_select_model',
  getTokenTelemetry: 'local_ai_get_token_telemetry',
  resetTokenTelemetry: 'local_ai_reset_token_telemetry',
} as const;
