import { BatchScanResult, BatchJob } from '../core/batchTypes';
import { TranslationConfig } from '../core/types';
import { fetchJson } from './api';

export const batchApi = {
  scanBatchFolder: (folderPath: string, taskId?: string) =>
    fetchJson<BatchScanResult>('/api/batch/scan-folder', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ folder_path: folderPath, task_id: taskId }),
    }),

  createBatchJob: (payload: {
    folder_path: string;
    name?: string;
    config: TranslationConfig;
    output_mode: string;
    sub_format: string;
    continue_on_error: boolean;
    output_dir?: string;
    output_suffix?: string;
    glossary_project_id?: string | null;
    work_id?: string | null;
    series_bible_id?: string | null;
    preserve_source_style?: boolean;
    bidi_rlm_anchor?: boolean;
    run_qa_gate?: boolean;
    auto_fix_before_export?: boolean;
    pause_export_on_errors?: boolean;
    episodes: any[];
  }) =>
    fetchJson<BatchJob>('/api/batch/create-job', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  updateBatchConfig: (
    batchId: string,
    payload: {
      config?: TranslationConfig;
      output_mode?: string;
      sub_format?: string;
      continue_on_error?: boolean;
      output_dir?: string;
      output_suffix?: string;
      glossary_project_id?: string | null;
      work_id?: string | null;
      series_bible_id?: string | null;
      preserve_source_style?: boolean;
      bidi_rlm_anchor?: boolean;
      run_qa_gate?: boolean;
      auto_fix_before_export?: boolean;
      pause_export_on_errors?: boolean;
    }
  ) =>
    fetchJson<BatchJob>(`/api/batch/${encodeURIComponent(batchId)}/config`, {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  retryFailedBatch: (batchId: string, episodeId?: string) =>
    fetchJson<{ status: string; batch_id: string; retried_count: number }>(
      `/api/batch/${encodeURIComponent(batchId)}/retry-failed`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(episodeId ? { episode_id: episodeId } : {}),
      }
    ),

  startBatch: (batchId: string) =>
    fetchJson<{ status: string; batch_id: string }>(`/api/batch/${encodeURIComponent(batchId)}/start`, { method: 'POST' }),

  pauseBatch: (batchId: string) =>
    fetchJson<{ status: string; batch_id: string }>(`/api/batch/${encodeURIComponent(batchId)}/pause`, { method: 'POST' }),

  resumeBatch: (batchId: string) =>
    fetchJson<{ status: string; batch_id: string }>(`/api/batch/${encodeURIComponent(batchId)}/resume`, { method: 'POST' }),

  cancelBatch: (batchId: string) =>
    fetchJson<{ status: string; batch_id: string }>(`/api/batch/${encodeURIComponent(batchId)}/cancel`, { method: 'POST' }),

  getBatch: (batchId: string) =>
    fetchJson<BatchJob>(`/api/batch/${encodeURIComponent(batchId)}`),

  getBatches: () =>
    fetchJson<BatchJob[]>('/api/batch'),

  deleteBatch: (batchId: string) =>
    fetchJson<{ success: boolean; batch_id: string }>(`/api/batch/${encodeURIComponent(batchId)}`, { method: 'DELETE' }),
};
