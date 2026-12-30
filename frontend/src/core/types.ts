/**
 * Core Domain Models for SubNova Studio Frontend.
 */

export type StylePreset =
  | 'faithful_source'
  | 'modern_standard_arabic'
  | 'cinematic'
  | 'anime_casual'
  | 'documentary'
  | 'custom';

export type TranslationPresetId =
  | 'best_quality'
  | 'balanced'
  | 'best_performance'
  | 'anime_context'
  | 'custom';

export type QAMode = 'strict' | 'standard' | 'fast';

export interface TranslationPresetSpec {
  id: TranslationPresetId;
  label_en: string;
  label_ar: string;
  description_en: string;
  description_ar: string;
  batch_size: number | null;
  prev_ctx: number | null;
  next_ctx: number | null;
  temperature: number | null;
  repeat_penalty: number | null;
  qa_mode: QAMode;
  glossary_injection: boolean;
  rich_character_context?: boolean;
  auto_disable_prev_ctx_for_translategemma?: boolean;
  recommended_speaker_prepass?: boolean | null;
  recommended_second_pass_review?: boolean | null;
  recommended_review_flagged_only?: boolean | null;
}

export const STYLE_PRESET_OPTIONS: { id: StylePreset; label: string; description: string }[] = [
  { id: 'faithful_source', label: 'Faithful to Source', description: 'Strict source fidelity and literal accuracy' },
  { id: 'modern_standard_arabic', label: 'Modern Standard Arabic', description: 'Classic grammatical and formal Arabic' },
  { id: 'cinematic', label: 'Cinematic', description: 'Dramatic flair, natural cinematic flow' },
  { id: 'anime_casual', label: 'Anime & Casual', description: 'Expressive conversational phrasing for animation' },
  { id: 'documentary', label: 'Documentary', description: 'Informative, concise, and terminology-accurate' },
  { id: 'custom', label: 'Custom', description: 'Fully tailored system instruction' },
];

export type CueReviewStatus = 'draft' | 'reviewed' | 'flagged' | 'locked';

export interface WordTiming {
  word: string;
  start_ms: number;
  end_ms: number;
  probability?: number | null;
}

export type GenderLabel = 'male' | 'female' | 'plural' | 'unknown';

export type LabelSource = 'heuristic' | 'ass_name' | 'diarization' | 'ai_prepass' | 'manual';

export interface SubtitleCue {
  id: number;
  start_ms: number;
  end_ms: number;
  text: string;
  translated_text: string;
  speaker?: string | null;
  style?: string | null;
  layer?: number;
  margin_l?: number;
  margin_r?: number;
  margin_v?: number;
  effect?: string;
  raw_tags?: string;
  review_status?: CueReviewStatus;
  word_timings?: WordTiming[] | null;
  classified_speaker?: string | null;
  speaker_gender?: GenderLabel | null;
  addressee?: string | null;
  addressee_gender?: GenderLabel | null;
  label_confidence?: number | null;
  label_source?: LabelSource | null;
  manually_edited?: boolean;
}

export interface MediaTrack {
  index: number;
  track_type: 'subtitle' | 'audio' | 'video';
  codec_name: string;
  codec_long_name?: string;
  language?: string;
  title?: string;
  is_default: boolean;
  is_forced: boolean;
  channels?: number | null;
  sample_rate?: number | null;
  is_bitmap?: boolean;
}

export interface GlossaryEntry {
  term: string;
  target: string;
  notes?: string | null;
  gender?: string | null;
  category?: string | null;
  keep_original?: boolean;
}

export type QAWarningType =
  | 'overlap'
  | 'cps_too_high'
  | 'line_too_long'
  | 'empty_target'
  | 'broken_tag'
  | 'invalid_timing'
  | 'line_shift'
  | 'leaked_english'
  | 'context_bleed'
  | 'glossary_mismatch'
  | 'forbidden_term'
  | 'gender_mismatch';

export interface QAWarning {
  cue_id: number;
  type: QAWarningType;
  severity: 'error' | 'warning' | 'info';
  message: string;
  auto_fixable: boolean;
}

export interface TranslationConfig {
  provider: 'ollama' | 'lmstudio' | 'llamacpp' | 'vllm' | 'embedded' | 'openai' | 'gemini' | 'claude' | 'deepseek' | 'groq' | 'openrouter';
  endpoint_url?: string;
  api_key?: string;
  model: string;
  source_lang: string;
  target_lang: string;
  style_preset: StylePreset;
  custom_system_prompt?: string;
  batch_size: number;
  concurrency: number;
  temperature: number;
  repeat_penalty?: number;
  top_p?: number;
  min_p?: number;
  context_prev_count: number;
  context_next_count: number;
  gpu_yield_ms?: number;
  smooth_pc_mode?: boolean;
  local_num_batch?: number;
  local_num_ctx?: number | null;
  selected_cue_ids?: number[];
  custom_instruction?: string;
  skip_signs?: boolean;
  skip_songs?: boolean;
  bidi_rlm_anchor?: boolean;
  use_translation_cache?: boolean;
  translation_preset?: TranslationPresetId | 'auto';
  qa_mode?: QAMode;
  glossary_injection?: boolean;
  force_prev_ctx?: boolean;
  batch_size_explicit?: boolean;
  translategemma_fast_profile?: 'auto' | 'enabled' | 'disabled';
  gemma4_fast_profile?: 'auto' | 'enabled' | 'disabled';
  arabic_font_name?: string;
  enable_vlm_context?: boolean;
  vlm_max_cue_chars?: number;
  second_pass_review?: SecondPassReviewConfig;
  speaker_prepass?: SpeakerPrepassConfig;
}

export interface SpeakerPrepassConfig {
  enabled: boolean;
  overwrite_existing?: boolean;
  confidence_threshold?: number;
  pause_on_low_confidence?: boolean;
  chunk_size?: number | null;
  model_override?: SpeakerClassifyModelOverride | null;
}

export interface SpeakerPrepassSummary {
  enabled: boolean;
  total_chunks: number;
  eligible_cues: number;
  classified_cues: number;
  low_confidence_cues: number;
  low_confidence_cue_ids: number[];
  skipped_manual_cues: number;
  skipped_protected_cues: number;
  confidence_threshold: number;
  paused_for_review: boolean;
}

export interface ReviewModelOverride {
  provider?: TranslationConfig['provider'];
  model?: string;
  endpoint_url?: string;
  api_key?: string;
  temperature?: number;
  local_num_ctx?: number;
  local_num_batch?: number;
  gpu_yield_ms?: number;
}

export interface SecondPassReviewConfig {
  enabled: boolean;
  chunk_size: number;
  flagged_only?: boolean;
  model_override?: ReviewModelOverride | null;
}

export interface ReviewPatchDiff {
  cue_id: number;
  source_text: string;
  before: string;
  after: string;
  reason: string;
  applied: boolean;
  rejected_reason?: string | null;
}

export interface SecondPassReviewSummary {
  enabled: boolean;
  chunks_total: number;
  chunks_completed: number;
  reviewed_cues: number;
  patched_cues: number;
  rejected_patches: number;
  skipped_protected_cues: number;
  snapshot_id?: string | null;
  diffs: ReviewPatchDiff[];
}

export interface ProviderModelInfo {
  id: string;
  state?: string;
  loaded?: boolean;
  type?: string;
  quantization?: string;
}

export interface DesktopPerformancePrefs {
  disable_webview_gpu: boolean;
  lower_backend_priority: boolean;
  active_webview_gpu_disabled?: boolean | null;
  restart_required?: boolean;
}

export interface TranslationJob {
  id: string;
  project_id: string;
  status: 'idle' | 'running' | 'paused' | 'completed' | 'cancelled' | 'failed';
  total_cues: number;
  completed_cues: number;
  failed_cues: number;
  translated_cues?: number;
  skipped_cues?: number;
  untranslated_cues?: number;
  untranslated_cue_ids?: number[];
  current_batch: number;
  total_batches: number;
  error_message?: string | null;
  review_summary?: SecondPassReviewSummary | null;
  prepass_summary?: SpeakerPrepassSummary | null;
}

export interface Project {
  id: string;
  name: string;
  work_id?: string | null;
  series_bible_id?: string | null;
  media_path?: string | null;
  media_filename?: string | null;
  media_duration_sec?: number | null;
  source_dir?: string | null;
  original_filename?: string | null;
  raw_ass_header?: string | null;
  source_lang: string;
  target_lang: string;
  style_preset: StylePreset | string;
  created_at: number;
  updated_at: number;
  cues: SubtitleCue[];
  glossary: GlossaryEntry[];
  speaker_map?: Record<string, string>;
}

export type MediaWorkType = 'anime' | 'series' | 'movie' | 'game' | 'manga' | 'documentary' | 'other';
export type CharacterGender = 'male' | 'female' | 'neutral' | 'unknown';
export type CharacterRole = 'main' | 'supporting' | 'antagonist' | 'minor';
export type SpeechFormality =
  | 'formal'
  | 'royal'
  | 'casual'
  | 'slang'
  | 'archaic'
  | 'childlike'
  | 'military'
  | 'stoic'
  | 'polite';
export type EntryOrigin = 'internet' | 'manual' | 'hybrid';
export type TermCategory =
  | 'term'
  | 'location'
  | 'organization'
  | 'ability'
  | 'title'
  | 'honorific'
  | 'catchphrase'
  | 'forbidden';

export interface CharacterRelationship {
  target_name: string;
  relation: string;
  address_style: string;
}

export interface CharacterCatchphrase {
  source: string;
  target: string;
  notes?: string;
}

export interface WorkCharacter {
  id: string;
  work_id: string;
  source_name: string;
  arabic_name: string;
  aliases: string[];
  gender: CharacterGender;
  role: CharacterRole;
  is_pinned: boolean;
  personality: string;
  speech_style: string;
  formality: SpeechFormality;
  address_rules: string;
  relationships: CharacterRelationship[];
  catchphrases: CharacterCatchphrase[];
  notes: string;
  origin: EntryOrigin;
  is_locked: boolean;
  created_at?: number;
  updated_at?: number;
}

export interface WorkTerm {
  id: string;
  work_id: string;
  term: string;
  target: string;
  plural_term: string;
  plural_target: string;
  category: TermCategory;
  gender?: string | null;
  notes: string;
  forbidden_alternatives: string[];
  origin: EntryOrigin;
  is_locked: boolean;
  created_at?: number;
  updated_at?: number;
}

export interface WorkSourceRef {
  provider: string;
  title: string;
  url: string;
  fetched_at?: number;
}

export interface WorkArchiveItem {
  id: string;
  canonical_title: string;
  arabic_title: string;
  media_type: MediaWorkType;
  aliases: string[];
  synopsis: string;
  world_rules: string;
  default_style_preset?: string | null;
  cover_url: string;
  sources: WorkSourceRef[];
  origin: EntryOrigin;
  characters: WorkCharacter[];
  terms: WorkTerm[];
  created_at: number;
  updated_at: number;
  last_researched_at?: number | null;
}

export interface WorkSummary {
  id: string;
  canonical_title: string;
  arabic_title: string;
  media_type: MediaWorkType;
  aliases: string[];
  synopsis: string;
  world_rules: string;
  default_style_preset?: string | null;
  cover_url: string;
  sources: WorkSourceRef[];
  origin: EntryOrigin;
  character_count: number;
  unknown_gender_count: number;
  term_count: number;
  created_at: number;
  updated_at: number;
  last_researched_at?: number | null;
}

export interface SystemHealth {
  status: string;
  ffmpeg: {
    available: boolean;
    version: string;
    source?: BinarySource;
    resolved_path?: string | null;
    diagnostic_code?: string | null;
    action_hint_en?: string | null;
    action_hint_ar?: string | null;
  };
  ffprobe: {
    available: boolean;
    version: string;
    source?: BinarySource;
    resolved_path?: string | null;
    diagnostic_code?: string | null;
    action_hint_en?: string | null;
    action_hint_ar?: string | null;
  };
  local_ai: {
    ollama_running: boolean;
    lmstudio_running: boolean;
    lmstudio_auth_required?: boolean;
    active_endpoint?: string | null;
    embedded_running?: boolean;
    embedded_state?: string;
  };
}

export interface CueDeltaPatch {
  cue_id: number;
  start_ms?: number;
  end_ms?: number;
  text?: string;
  translated_text?: string;
  speaker?: string;
  review_status?: CueReviewStatus;
  clear_classification?: boolean;
  classified_speaker?: string | null;
  speaker_gender?: GenderLabel | null;
  addressee?: string | null;
  addressee_gender?: GenderLabel | null;
  label_confidence?: number | null;
  label_source?: LabelSource | null;
}

export interface CueDeltaEvent {
  project_id: string;
  seq: number;
  source: string;
  patches: CueDeltaPatch[];
}

export type BinarySource = 'sidecar' | 'managed_app_data' | 'system_path' | 'missing';

export interface BinaryResolutionInfo {
  name: string;
  available: boolean;
  source: BinarySource;
  resolved_path?: string | null;
  version: string;
  sha256_verified?: boolean | null;
  diagnostic_code?: string | null;
  action_hint_en?: string | null;
  action_hint_ar?: string | null;
}

export interface GpuInfo {
  name: string;
  vram_mb?: number | null;
}

export type RecommendedSetupMode = 'local_gpu' | 'cloud_byok';

export interface HardwareProfile {
  total_ram_mb: number;
  available_ram_mb: number;
  gpus: GpuInfo[];
  ollama_reachable: boolean;
  lmstudio_reachable: boolean;
  lmstudio_auth_required: boolean;
  recommended_mode: RecommendedSetupMode;
  recommendation_reason_en: string;
  recommendation_reason_ar: string;
}

export type ConnectionDiagnosticCode =
  | 'ok'
  | 'invalid_api_key'
  | 'rate_limited_or_quota'
  | 'network_timeout'
  | 'local_server_offline'
  | 'unknown_error';

export interface ConnectionTestResult {
  connected: boolean;
  diagnostic_code: ConnectionDiagnosticCode;
  message_en: string;
  message_ar: string;
  latency_ms: number;
  error?: string | null;
  auth_required: boolean;
  available_models: string[];
  model_details: ProviderModelInfo[];
  models_count: number;
}

export interface SupportBundleReport {
  bundle_path: string;
  filename: string;
  size_bytes: number;
  log_entries_included: number;
  redactions_applied: number;
  created_at_unix: number;
}

export interface TagGuardianReport {
  original_tag_count: number;
  restored_tag_count: number;
  repaired_tag_count: number;
  missing_tags_repaired: number;
  unclosed_braces_repaired: number;
  is_lossless: boolean;
  is_vector_drawing?: boolean;
}

export interface CharacterCard {
  id: string;
  bible_id: string;
  name: string;
  arabic_name: string;
  aliases: string[];
  gender: string;
  pronoun_lock: string;
  speech_register: string;
  addressing_notes: string;
  relationship_notes: string;
  is_locked: boolean;
  created_at: number;
  updated_at: number;
}

export interface SeriesBible {
  id: string;
  title: string;
  arabic_title: string;
  description: string;
  world_notes: string;
  default_formality: string;
  characters: CharacterCard[];
  created_at: number;
  updated_at: number;
}

export interface SeriesTmEntry {
  bible_id: string;
  source_hash: string;
  source_text: string;
  translated_text: string;
  episode_id: string;
  updated_at: number;
}

export type QcIssueCategory =
  | 'cps'
  | 'cpl'
  | 'timing_overlap'
  | 'negative_duration'
  | 'ass_tag'
  | 'arabic_rtl_bidi'
  | 'arabic_diacritics'
  | 'line_balance'
  | 'glossary'
  | 'gender_mismatch'
  | 'other';

export interface QcIssue {
  cue_id: number;
  category: QcIssueCategory;
  severity: 'error' | 'warning' | 'info';
  code: string;
  message: string;
  auto_fixable: boolean;
  suggested_fix?: string | null;
}

export interface QcAutoFixSummary {
  project_id: string;
  scanned_cues: number;
  fixed_cues: number;
  total_fixes: number;
  bidi_fixes: number;
  punctuation_fixes: number;
  line_wrap_fixes: number;
  timing_fixes: number;
  tag_repairs: number;
  skipped_locked_cues: number;
  remaining_issues: number;
}

export interface SeasonQueueStatus {
  job: Record<string, any>;
  series_bible_id?: string | null;
  tm_entries_propagated: number;
  active_episode_id?: string | null;
  progress_percent: number;
}

export interface ImportFromWorkRequest {
  work_id: string;
  target_bible_id?: string | null;
  bind_project_id?: string | null;
}

export interface ImportFromWorkSummary {
  bible: SeriesBible;
  created_bible: boolean;
  characters_imported: number;
  characters_updated: number;
  characters_preserved: number;
  bound_project_id?: string | null;
}

export interface WaveformPeaksRequest {
  media_path: string;
  peaks_per_second?: number;
  task_id?: string;
}

export interface WaveformPeaksResponse {
  media_path: string;
  duration_ms: number;
  sample_rate_hz: number;
  peaks_per_second: number;
  peaks: number[];
  cached: boolean;
}

export interface LiveAssPreviewResponse {
  project_id: string;
  format: string;
  ass_content: string;
  cue_count: number;
}

export interface CueTimingPatchRequest {
  start_ms: number;
  end_ms: number;
  prevent_overlap?: boolean;
}

export interface WhisperModelInfo {
  id: string;
  display_name: string;
  filename: string;
  size_mb: number;
  min_vram_gb: number;
  sha256: string;
  download_url: string;
  installed: boolean;
  local_path?: string | null;
}

export interface WhisperStatusResponse {
  binary_installed: boolean;
  binary_path?: string | null;
  binary_source?: string | null;
  binary_sha256_verified?: boolean | null;
  gpu_supported: boolean;
  gpu_name?: string | null;
  gpu_vram_gb?: number | null;
  models: WhisperModelInfo[];
  whisper_dir: string;
}

export interface WhisperDownloadRequest {
  target: 'binary' | 'model';
  model_id?: string;
  task_id?: string;
}

export interface WhisperDownloadResponse {
  target: string;
  model_id?: string | null;
  installed_path: string;
  sha256: string;
  bytes_downloaded: number;
}

export interface WhisperTranscribeRequest {
  project_id: string;
  media_path: string;
  model_id: string;
  language?: string;
  use_gpu?: boolean;
  replace_existing?: boolean;
  task_id?: string;
  word_timestamps?: boolean;
  vocal_isolation?: boolean;
}

export interface WhisperTranscribeResponse {
  project_id: string;
  cue_count: number;
  used_gpu: boolean;
  gpu_fallback_to_cpu: boolean;
  fallback_reason?: string | null;
  duration_ms: number;
  detected_source_lang?: string | null;
  auto_adjusted_target_lang?: string | null;
}

export interface SceneDetectRequest {
  media_path: string;
  threshold?: number;
  task_id?: string;
}

export interface SceneDetectResponse {
  media_path: string;
  threshold: number;
  cuts_ms: number[];
  cached: boolean;
}

export interface SnapToScenesRequest {
  project_id: string;
  cuts_ms: number[];
  max_snap_ms?: number;
  lead_in_ms?: number;
  lead_out_ms?: number;
  respect_locked?: boolean;
}

export interface SnapToScenesResponse {
  status: string;
  snapped_cues: number;
  cues: SubtitleCue[];
}

export interface SubnovaPackImportSummary {
  bible_id?: string | null;
  bible_title?: string | null;
  characters_imported: number;
  glossary_imported: number;
  series_tm_imported: number;
  work_imported: boolean;
  bound_project_id?: string | null;
}

export interface AudioAutoSyncRequest {
  project_id: string;
  media_path?: string | null;
  max_offset_ms?: number;
  allow_drift?: boolean;
  dry_run?: boolean;
  task_id?: string;
}

export interface AudioAutoSyncResponse {
  offset_ms: number;
  drift_scale: number;
  confidence: number;
  applied: boolean;
  updated_cues: number;
  cues: SubtitleCue[];
}

export interface GpuEncoderCapabilities {
  available: string[];
  recommended: string;
}

export interface SubtitleFetchSearchRequest {
  media_path?: string | null;
  query?: string | null;
  language?: string | null;
  api_key?: string | null;
}

export interface SubtitleFetchCandidate {
  file_id: string;
  title: string;
  language: string;
  format: string;
  matched_by_hash: boolean;
  download_count: number;
  fps?: number | null;
}

export interface SubtitleFetchSearchResponse {
  movie_hash?: string | null;
  file_size?: number | null;
  candidates: SubtitleFetchCandidate[];
  api_key_configured: boolean;
  offline_fallback: boolean;
  message?: string | null;
}

export interface SubtitleFetchDownloadRequest {
  project_id?: string | null;
  file_id: string;
  save_dir?: string | null;
  filename?: string | null;
  api_key?: string | null;
}

export interface SubtitleFetchDownloadResponse {
  saved_path?: string | null;
  imported_cues: number;
  format: string;
}

export interface VisualFrameAttachment {
  cue_id: number;
  timestamp_ms: number;
  mime_type: string;
  base64_jpeg: string;
}

export interface DiarizationRequest {
  media_path?: string | null;
  max_speakers?: number;
  task_id?: string;
}

export interface DiarizationClusterSummary {
  speaker_tag: string;
  cue_count: number;
  total_duration_ms: number;
  sample_cue_ids: number[];
}

export interface DiarizationResponse {
  project_id: string;
  backend: string;
  clusters: DiarizationClusterSummary[];
  assigned_cues: number;
  cues: SubtitleCue[];
}

export interface SpeakerClassifyModelOverride {
  provider?: string;
  model?: string;
  endpoint_url?: string;
  api_key?: string;
  temperature?: number;
  local_num_ctx?: number;
  local_num_batch?: number;
  gpu_yield_ms?: number;
}

export interface SpeakerClassifyStartRequest {
  task_id?: string;
  chunk_size?: number;
  confidence_threshold?: number;
  overwrite_existing?: boolean;
  overwrite_manual?: boolean;
  skip_songs?: boolean;
  skip_signs?: boolean;
  cue_ids?: number[];
  model_override?: SpeakerClassifyModelOverride;
}

export interface SpeakerClassifyStartResponse {
  project_id: string;
  task_id: string;
  status: string;
  total_cues: number;
  eligible_cues: number;
  total_chunks: number;
  snapshot_id?: string | null;
}

export interface SpeakerClassifyCancelRequest {
  task_id?: string;
}

export interface SpeakerClassifyProgressEvent {
  project_id: string;
  task_id: string;
  status: string;
  completed_chunks: number;
  total_chunks: number;
  classified_cues: number;
  eligible_cues: number;
  skipped_locked: number;
  progress: number;
  error?: string;
}

export interface CueLabelPatchItem {
  cue_id: number;
  classified_speaker?: string | null;
  speaker_gender?: GenderLabel | null;
  addressee?: string | null;
  addressee_gender?: GenderLabel | null;
  label_confidence?: number | null;
  label_source?: LabelSource | null;
}

export interface BulkCueLabelsPatchRequest {
  patches: CueLabelPatchItem[];
  mark_manual?: boolean;
}

export interface ClearCueLabelsRequest {
  ai_only?: boolean;
  cue_ids?: number[];
}

export interface CueLabelUpdateResult {
  project_id: string;
  updated_count: number;
  skipped_locked_ids: number[];
}
