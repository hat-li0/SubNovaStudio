import { TranslationConfig } from './types';

export type BatchJobStatus =
  | 'idle'
  | 'running'
  | 'paused'
  | 'cancelling'
  | 'completed'
  | 'cancelled'
  | 'failed';

export type BatchEpisodeStatus =
  | 'pending'
  | 'extracting'
  | 'translating'
  | 'muxing'
  | 'completed'
  | 'failed'
  | 'skipped';

export interface ScannedTrackInfo {
  index: number;
  codec_name: string;
  language?: string;
  title?: string;
  is_default: boolean;
}

export interface ScannedFileItem {
  file_path: string;
  filename: string;
  file_type: 'video' | 'subtitle';
  size_bytes: number;
  duration_sec: number;
  matched_sub_path?: string | null;
  tracks: ScannedTrackInfo[];
  suggested_stream_index?: number | null;
}

export interface BatchScanResult {
  folder_path: string;
  folder_name: string;
  items: ScannedFileItem[];
  total_videos: number;
  total_subtitles: number;
}

export interface BatchEpisodeQaSummary {
  total_warnings: number;
  error_count: number;
  warning_count: number;
  info_count: number;
  auto_fix_applied?: boolean;
  auto_fixes_count?: number;
  top_issues?: Array<[string, number]>;
}

export interface BatchEpisode {
  id: string;
  batch_id: string;
  file_path: string;
  filename: string;
  file_type: 'video' | 'subtitle';
  order_index: number;
  selected: boolean;
  stream_index: number;
  codec_name: string;
  matched_sub_path?: string | null;
  status: BatchEpisodeStatus;
  project_id?: string | null;
  total_cues: number;
  completed_cues: number;
  failed_cues?: number;
  error_message?: string | null;
  output_path?: string | null;
  output_sub_path?: string | null;
  output_video_path?: string | null;
  custom_output_name?: string | null;
  qa_summary?: BatchEpisodeQaSummary | null;
}

export interface BatchJob {
  id: string;
  folder_path: string;
  name: string;
  status: BatchJobStatus;
  config: TranslationConfig;
  output_mode: 'subtitle_only' | 'soft_mux' | 'both';
  sub_format: 'ass' | 'srt';
  continue_on_error: boolean;
  output_dir?: string | null;
  output_suffix?: string;
  glossary_project_id?: string | null;
  work_id?: string | null;
  preserve_source_style?: boolean;
  bidi_rlm_anchor?: boolean;
  run_qa_gate?: boolean;
  auto_fix_before_export?: boolean;
  pause_export_on_errors?: boolean;
  created_at: number;
  updated_at: number;
  current_episode_index: number;
  total_episodes: number;
  completed_episodes: number;
  failed_episodes: number;
  episodes: BatchEpisode[];
}
