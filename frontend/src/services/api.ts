/**
 * Typed API and WebSocket client for SubNova Studio.
 */

import { Project, SubtitleCue, MediaTrack, TranslationConfig, TranslationJob, QAWarning, SystemHealth, DesktopPerformancePrefs, TranslationPresetId, TranslationPresetSpec, WorkArchiveItem, WorkSummary, WorkCharacter, WorkTerm, MediaWorkType, ProviderModelInfo, HardwareProfile, ConnectionTestResult, SupportBundleReport, SeriesBible, CharacterCard, QcIssue, QcAutoFixSummary, SeasonQueueStatus, ImportFromWorkRequest, ImportFromWorkSummary, WaveformPeaksResponse, LiveAssPreviewResponse, CueTimingPatchRequest, WhisperStatusResponse, WhisperDownloadRequest, WhisperDownloadResponse, WhisperTranscribeRequest, WhisperTranscribeResponse, SceneDetectRequest, SceneDetectResponse, SnapToScenesRequest, SnapToScenesResponse, SubnovaPackImportSummary, AudioAutoSyncRequest, AudioAutoSyncResponse, GpuEncoderCapabilities, SubtitleFetchSearchRequest, SubtitleFetchSearchResponse, SubtitleFetchDownloadRequest, SubtitleFetchDownloadResponse, VisualFrameAttachment, DiarizationRequest, DiarizationResponse, SpeakerClassifyStartRequest, SpeakerClassifyStartResponse, SpeakerClassifyCancelRequest, BulkCueLabelsPatchRequest, ClearCueLabelsRequest, CueLabelUpdateResult } from '../core/types';

import { formatUserError } from '../core/errorFormatter';
import { translate } from '../store/i18nStore';

export interface CueAlternative {
  style: string;
  translation: string;
}

export interface SnapshotCueEntry {
  cue_id: number;
  translated_text: string;
  review_status?: string;
}

export interface ProjectSnapshotSummary {
  id: string;
  project_id: string;
  label: string;
  trigger_type: string;
  model_info: string;
  cue_count: number;
  created_at: number;
}

export interface ProjectSnapshot extends ProjectSnapshotSummary {
  cues: SnapshotCueEntry[];
}

export interface WorkTmHit {
  project_id: string;
  project_name: string;
  cue_id: number;
  source_text: string;
  translated_text: string;
  speaker?: string | null;
  review_status: 'draft' | 'reviewed' | 'flagged' | 'locked';
}

export interface HarvestedTermCandidate {
  term: string;
  target: string;
  occurrences: number;
  gender?: string | null;
  category: string;
}

let BASE_URL = '';
let WS_BASE_URL = '';
let tauriBootstrapPromise: Promise<void> | null = null;

interface TauriInternals {
  invoke: <T = any>(cmd: string, args?: Record<string, any>) => Promise<T>;
}

function getTauriInternals(): TauriInternals | null {
  if (typeof window === 'undefined') return null;
  const internals = (window as any).__TAURI_INTERNALS__;
  return internals && typeof internals.invoke === 'function' ? internals : null;
}

export async function bootstrapTauriSession(): Promise<void> {
  const tauri = getTauriInternals();
  if (!tauri) return;
  if (!tauriBootstrapPromise) {
    tauriBootstrapPromise = tauri
      .invoke<{ port: number; token: string; base_url: string; ws_url: string; is_desktop: boolean }>(
        'get_session_bootstrap'
      )
      .then((info) => {
        if (info?.base_url) {
          BASE_URL = info.base_url.replace(/\/$/, '');
        }
        if (info?.ws_url) {
          WS_BASE_URL = info.ws_url;
        }
        if (info?.token) {
          try {
            sessionStorage.setItem('subnova_token', info.token);
          } catch {}
        }
        if (info?.is_desktop) {
          (window as any).__SUBNOVA_DESKTOP__ = true;
        }
        if (!info?.base_url && !info?.ws_url) {
          tauriBootstrapPromise = null;
        }
      })
      .catch(() => {
        tauriBootstrapPromise = null;
      });
  }
  return tauriBootstrapPromise;
}

export function getApiBaseUrl(): string {
  return BASE_URL;
}

export function getWebSocketUrl(): string {
  if (WS_BASE_URL) return WS_BASE_URL;
  const token = getLocalSessionToken() || '';
  const tokenQuery = token ? `?token=${encodeURIComponent(token)}` : '';
  if (BASE_URL) {
    try {
      const parsed = new URL(BASE_URL);
      const wsProtocol = parsed.protocol === 'https:' ? 'wss:' : 'ws:';
      return `${wsProtocol}//${parsed.host}/ws${tokenQuery}`;
    } catch {
      const wsProtocol = BASE_URL.startsWith('https://') ? 'wss:' : 'ws:';
      const host = BASE_URL.replace(/^https?:\/\//, '').replace(/\/.*$/, '');
      if (host) return `${wsProtocol}//${host}/ws${tokenQuery}`;
    }
  }
  const wsProtocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${wsProtocol}//${window.location.host}/ws${tokenQuery}`;
}

export function resolveMediaStreamUrl(rawUrl: string | null): string | null {
  if (!rawUrl) return null;
  if (rawUrl.startsWith('blob:') || rawUrl.startsWith('data:') || rawUrl.startsWith('http://') || rawUrl.startsWith('https://')) {
    return rawUrl;
  }
  const token = getLocalSessionToken();
  const sep = rawUrl.includes('?') ? '&' : '?';
  const withToken = token && !rawUrl.includes('token=') ? `${rawUrl}${sep}token=${encodeURIComponent(token)}` : rawUrl;
  return `${BASE_URL}${withToken}`;
}

export class ApiError extends Error {
  status?: number;
  code?: string;
  directory?: string;
  suggested_filename?: string;

  constructor(
    message: string,
    meta?: { status?: number; code?: string; directory?: string; suggested_filename?: string }
  ) {
    super(message);
    this.name = 'ApiError';
    this.status = meta?.status;
    this.code = meta?.code;
    this.directory = meta?.directory;
    this.suggested_filename = meta?.suggested_filename;
  }
}

function getLocalSessionToken(): string | null {
  if (typeof window === 'undefined') return null;
  try {
    const fromQuery = new URLSearchParams(window.location.search).get('token');
    if (fromQuery) {
      sessionStorage.setItem('subnova_token', fromQuery);
      return fromQuery;
    }
    return sessionStorage.getItem('subnova_token');
  } catch {
    return null;
  }
}

export function getAuthHeaders(): Record<string, string> {
  const token = getLocalSessionToken();
  return token ? { 'X-SubNova-Token': token } : {};
}

export async function fetchJson<T>(url: string, options?: RequestInit & { timeoutMs?: number | null }): Promise<T> {
  await bootstrapTauriSession();
  const isLongRunning =
    url.includes('/translate/') ||
    url.includes('/batch/') ||
    url.includes('/mux') ||
    url.includes('/upload') ||
    url.includes('/extract-track') ||
    url.includes('/extract-waveform') ||
    url.includes('/media/waveform') ||
    url.includes('/whisper/') ||
    url.includes('/scan-folder') ||
    url.includes('/recognize') ||
    url.includes('/inspect') ||
    url.includes('/works/research') ||
    url.includes('/browse-') ||
    url.includes('/merge');
  const defaultTimeout = isLongRunning ? 600000 : 25000;
  const timeoutMs = options?.timeoutMs === undefined ? defaultTimeout : options.timeoutMs;

  const controller = new AbortController();
  const externalSignal = options?.signal;
  const onExternalAbort = () => controller.abort(externalSignal?.reason);
  if (externalSignal) {
    if (externalSignal.aborted) {
      controller.abort(externalSignal.reason);
    } else {
      externalSignal.addEventListener('abort', onExternalAbort, { once: true });
    }
  }
  let timedOut = false;
  let timeoutId: ReturnType<typeof setTimeout> | null = null;
  if (timeoutMs !== null && timeoutMs > 0) {
    timeoutId = setTimeout(() => {
      timedOut = true;
      controller.abort(new Error(`Request timed out after ${timeoutMs}ms`));
    }, timeoutMs);
  }

  const token = getLocalSessionToken();
  const mergedHeaders = new Headers(options?.headers || {});
  if (token) {
    mergedHeaders.set('X-SubNova-Token', token);
  }

  try {
    const res = await fetch(`${BASE_URL}${url}`, {
      ...options,
      headers: mergedHeaders,
      signal: controller.signal,
    });
    if (!res.ok) {
      let errMessage = `HTTP error ${res.status}`;
      let errCode: string | undefined;
      let errDir: string | undefined;
      let errSuggested: string | undefined;
      try {
        const err = await res.json();
        if (err?.detail && typeof err.detail === 'object') {
          errMessage = err.detail.message || errMessage;
          errCode = err.detail.code;
          errDir = err.detail.directory;
          errSuggested = err.detail.suggested_filename;
        } else if (typeof err?.detail === 'string') {
          errMessage = err.detail;
        }
      } catch {}
      throw new ApiError(
        formatUserError({ message: errMessage, code: errCode, status: res.status }),
        {
          status: res.status,
          code: errCode,
          directory: errDir,
          suggested_filename: errSuggested,
        }
      );
    }
    return res.json();
  } catch (err: any) {
    if (err instanceof ApiError) {
      throw err;
    }
    if (timedOut) {
      throw new Error(formatUserError(`Request timed out (${Math.round((timeoutMs || 0) / 1000)}s)`));
    }
    if (externalSignal?.aborted || err?.name === 'AbortError') {
      throw new Error(formatUserError({ message: 'Request cancelled', code: 'request_cancelled' }));
    }
    throw new Error(formatUserError(err));
  } finally {
    if (timeoutId !== null) {
      clearTimeout(timeoutId);
    }
    if (externalSignal) {
      externalSignal.removeEventListener('abort', onExternalAbort);
    }
  }
}

export const api = {
  // Health & Desktop Runtime Preferences
  getHealth: () => fetchJson<SystemHealth>('/api/health'),
  getHardwareProfile: () => fetchJson<HardwareProfile>('/api/health/hardware'),
  exportSupportBundle: () =>
    fetchJson<SupportBundleReport>('/api/health/support-bundle', { method: 'POST' }),
  getProviderKeys: () =>
    fetchJson<{ keys: Record<string, { configured: boolean; masked: string }> }>('/api/translate/keys'),
  saveProviderKey: (provider: string, api_key: string) =>
    fetchJson<{ success: boolean; keys: Record<string, { configured: boolean; masked: string }> }>('/api/translate/keys', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ provider, api_key }),
    }),
  deleteProviderKey: (provider: string) =>
    fetchJson<{ success: boolean; keys: Record<string, { configured: boolean; masked: string }> }>(
      `/api/translate/keys/${encodeURIComponent(provider)}`,
      { method: 'DELETE' }
    ),
  getDesktopPrefs: () => fetchJson<DesktopPerformancePrefs>('/api/health/desktop-prefs'),
  updateDesktopPrefs: (prefs: Partial<Pick<DesktopPerformancePrefs, 'disable_webview_gpu' | 'lower_backend_priority'>>) =>
    fetchJson<DesktopPerformancePrefs>('/api/health/desktop-prefs', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(prefs),
    }),

  // Projects
  getProjects: () => fetchJson<Project[]>('/api/projects'),
  createProject: (
    name: string,
    sourceLang = 'English',
    targetLang = 'Arabic',
    style = 'modern_standard_arabic',
    meta?: { media_path?: string; original_filename?: string; source_dir?: string; ingest_mode?: string }
  ) =>
    fetchJson<Project>('/api/projects', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        name,
        source_lang: sourceLang,
        target_lang: targetLang,
        style_preset: style,
        ...(meta || {}),
      }),
    }),
  getProject: (id: string) => fetchJson<Project>(`/api/projects/${encodeURIComponent(id)}`),
  updateProject: (project: Project) =>
    fetchJson<{ status: string }>(`/api/projects/${encodeURIComponent(project.id)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(project),
    }),
  deleteProject: (id: string) =>
    fetchJson<{ success: boolean }>(`/api/projects/${encodeURIComponent(id)}`, { method: 'DELETE' }),

  updateCue: (projectId: string, cueId: number, data: Partial<SubtitleCue>) =>
    fetchJson<SubtitleCue>(`/api/projects/${encodeURIComponent(projectId)}/cues/${encodeURIComponent(cueId)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(data),
    }),

  importSubtitles: async (projectId: string, file: File, taskId?: string) => {
    const formData = new FormData();
    formData.append('file', file);
    if (taskId) formData.append('task_id', taskId);
    return fetchJson<{
      status: string;
      cues_imported: number;
      project?: Project;
      detected_source_lang?: string | null;
      auto_adjusted_target_lang?: string | null;
    }>(`/api/projects/${encodeURIComponent(projectId)}/import`, {
      method: 'POST',
      body: formData,
    });
  },

  importLocalSubtitleFile: (projectId: string, filePath: string, taskId?: string) =>
    fetchJson<{
      status: string;
      cues_imported: number;
      filename: string;
      source_dir: string;
      project?: Project;
      detected_source_lang?: string | null;
      auto_adjusted_target_lang?: string | null;
    }>(
      `/api/projects/${encodeURIComponent(projectId)}/import-local`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ file_path: filePath, task_id: taskId }),
      }
    ),

  saveSubtitleToDisk: async (
    projectId: string,
    params: {
      format: string;
      mode: string;
      destination_dir?: string;
      custom_filename?: string;
      exact_output_path?: string;
      font_name?: string;
      font_size?: number;
      preserve_source_style?: boolean;
      bidi_rlm_anchor?: boolean;
    }
  ) => {
    const result = await fetchJson<{
      status: string;
      saved_path: string;
      filename: string;
      directory: string;
      source_dir?: string | null;
      cues_count: number;
    }>(`/api/projects/${encodeURIComponent(projectId)}/save-to-disk`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(params),
    });
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('subnova:subtitle-exported'));
    }
    return result;
  },

  getSaveDestination: (projectId: string) =>
    fetchJson<{
      project_id: string;
      resolved_dir: string;
      source_dir?: string | null;
      is_source_dir?: boolean;
      is_fallback?: boolean;
      writable?: boolean;
      needs_folder_selection?: boolean;
    }>(`/api/projects/${encodeURIComponent(projectId)}/save-destination`),

  // Project Snapshots & Diff
  listSnapshots: (projectId: string) =>
    fetchJson<{ snapshots: ProjectSnapshotSummary[] }>(
      `/api/projects/${encodeURIComponent(projectId)}/snapshots`
    ),

  createSnapshot: (
    projectId: string,
    data: { label?: string; trigger_type?: string; model_info?: string }
  ) =>
    fetchJson<{ snapshot: ProjectSnapshotSummary }>(
      `/api/projects/${encodeURIComponent(projectId)}/snapshots`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(data),
      }
    ),

  getSnapshot: (projectId: string, snapshotId: string) =>
    fetchJson<ProjectSnapshot>(
      `/api/projects/${encodeURIComponent(projectId)}/snapshots/${encodeURIComponent(snapshotId)}`
    ),

  deleteSnapshot: (projectId: string, snapshotId: string) =>
    fetchJson<{ success: boolean }>(
      `/api/projects/${encodeURIComponent(projectId)}/snapshots/${encodeURIComponent(snapshotId)}`,
      { method: 'DELETE' }
    ),

  restoreSnapshot: (projectId: string, snapshotId: string, cueIds?: number[]) =>
    fetchJson<{
      status: string;
      restored_count: number;
      skipped_locked_ids: number[];
      cues: SubtitleCue[];
    }>(
      `/api/projects/${encodeURIComponent(projectId)}/snapshots/${encodeURIComponent(snapshotId)}/restore`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ cue_ids: cueIds }),
      }
    ),

  // Media
  cancelTask: (taskId: string) =>
    fetchJson<{ status: string; task_id: string }>('/api/media/tasks/cancel', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ task_id: taskId }),
    }),

  recognizeMedia: (data: {
    filename: string;
    project_id?: string;
    dialogue_lines?: string[];
    config?: TranslationConfig;
    task_id?: string;
  }) =>
    fetchJson<{
      status: string;
      work_title: string;
      cleaned_filename_title: string;
      characters: Array<{
        source_name: string;
        arabic_name: string;
        gender: string;
        role_note?: string;
      }>;
      glossary_terms: Array<{
        source_term: string;
        target_term: string;
        gender?: string;
      }>;
      saved_count: number;
      source: string;
    }>('/api/media/recognize', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(data),
    }),

  uploadVideo: (
    file: File,
    options?: {
      timeoutMs?: number | null;
      onProgress?: (percent: number, loaded: number, total: number) => void;
      signal?: AbortSignal;
    }
  ): Promise<{ media_path: string; filename: string; size_bytes: number }> => {
    if (
      typeof window !== 'undefined' &&
      Boolean((window as any).pywebview || (window as any).__SUBNOVA_DESKTOP__)
    ) {
      return Promise.reject(
        new ApiError(translate('apiHttpUploadDisabled'), {
          status: 400,
          code: 'desktop_upload_blocked',
        })
      );
    }
    return new Promise((resolve, reject) => {
      const formData = new FormData();
      formData.append('file', file);
      const xhr = new XMLHttpRequest();
      const timeoutMs = options?.timeoutMs === undefined ? 600000 : options.timeoutMs;
      xhr.open('POST', `${BASE_URL}/api/media/upload`);
      xhr.timeout = timeoutMs !== null && timeoutMs > 0 ? timeoutMs : 0;

      const token = getLocalSessionToken();
      if (token) {
        xhr.setRequestHeader('X-SubNova-Token', token);
      }

      const onAbort = () => xhr.abort();
      if (options?.signal) {
        if (options.signal.aborted) {
          reject(new ApiError(translate('apiUploadCancelled'), { status: 499, code: 'task_cancelled' }));
          return;
        }
        options.signal.addEventListener('abort', onAbort, { once: true });
      }

      xhr.upload.onprogress = (ev) => {
        if (ev.lengthComputable && options?.onProgress) {
          const pct = Math.min(99, Math.round((ev.loaded / ev.total) * 100));
          options.onProgress(pct, ev.loaded, ev.total);
        }
      };

      xhr.onload = () => {
        options?.signal?.removeEventListener('abort', onAbort);
        try {
          const parsed = JSON.parse(xhr.responseText || '{}');
          if (xhr.status >= 200 && xhr.status < 300) {
            options?.onProgress?.(100, file.size, file.size);
            resolve(parsed);
          } else {
            const detail = parsed?.detail;
            const msg = typeof detail === 'object' ? detail?.message : detail;
            reject(
              new ApiError(
                formatUserError({ message: msg || `HTTP error ${xhr.status}`, status: xhr.status }),
                { status: xhr.status, code: typeof detail === 'object' ? detail?.code : undefined }
              )
            );
          }
        } catch {
          reject(new Error(formatUserError(`HTTP error ${xhr.status}`)));
        }
      };

      xhr.onerror = () => {
        options?.signal?.removeEventListener('abort', onAbort);
        reject(new Error(formatUserError(translate('apiUploadConnFailed'))));
      };

      xhr.ontimeout = () => {
        options?.signal?.removeEventListener('abort', onAbort);
        reject(new Error(formatUserError(`Request timed out (${Math.round((timeoutMs || 0) / 1000)}s)`)));
      };

      xhr.onabort = () => {
        options?.signal?.removeEventListener('abort', onAbort);
        reject(new ApiError(translate('apiUploadCancelled'), { status: 499, code: 'task_cancelled' }));
      };

      xhr.send(formData);
    });
  },

  inspectMedia: (mediaPath: string, taskId?: string) =>
    fetchJson<{ media_path: string; duration: number; format_name: string; tracks: MediaTrack[] }>('/api/media/inspect', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ media_path: mediaPath, task_id: taskId }),
    }),

  extractTrack: (projectId: string, mediaPath: string, streamIndex: number, codecName = 'subrip', taskId?: string) =>
    fetchJson<{
      status: string;
      cues_count: number;
      project?: Project;
      detected_source_lang?: string | null;
      auto_adjusted_target_lang?: string | null;
    }>('/api/media/extract-track', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId, media_path: mediaPath, stream_index: streamIndex, codec_name: codecName, task_id: taskId }),
    }),

  extractWaveform: (mediaPath: string, taskId?: string) =>
    fetchJson<{ audio_path: string; filename: string; cached?: boolean }>('/api/media/extract-waveform', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ media_path: mediaPath, task_id: taskId }),
    }),

  cancelMux: (projectId: string) =>
    fetchJson<{ status: string; project_id: string }>('/api/media/mux/cancel', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId }),
    }),

  muxVideo: (
    projectId: string,
    videoPath: string,
    muxType = 'soft',
    targetFormat = 'mkv',
    destinationDir?: string,
    customFilename?: string,
    exactOutputPath?: string,
    taskId?: string,
    fontName?: string,
    fontSize?: number,
    preserveSourceStyle?: boolean,
    gpuEncoder?: string,
    embedSubsetFonts?: boolean,
    bidiRlmAnchor?: boolean
  ) =>
    fetchJson<{
      status: string;
      output_path: string;
      filename: string;
      directory: string;
      source_dir?: string | null;
      encoder_used?: string;
      embedded_fonts?: number;
    }>('/api/media/mux', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        project_id: projectId,
        video_path: videoPath,
        mux_type: muxType,
        target_format: targetFormat,
        destination_dir: destinationDir,
        custom_filename: customFilename,
        exact_output_path: exactOutputPath,
        task_id: taskId,
        ...(fontName !== undefined ? { font_name: fontName } : {}),
        ...(fontSize !== undefined ? { font_size: fontSize } : {}),
        ...(preserveSourceStyle !== undefined ? { preserve_source_style: preserveSourceStyle } : {}),
        ...(gpuEncoder !== undefined ? { gpu_encoder: gpuEncoder } : {}),
        ...(embedSubsetFonts !== undefined ? { embed_subset_fonts: embedSubsetFonts } : {}),
        ...(bidiRlmAnchor !== undefined ? { bidi_rlm_anchor: bidiRlmAnchor } : {}),
      }),
    }),

  browseFolder: async (initialDir?: string) => {
    const tauri = getTauriInternals();
    if (tauri) {
      await bootstrapTauriSession();
      return tauri.invoke<{ folder_path: string | null }>('pick_folder', { initialDir });
    }
    return fetchJson<{ folder_path: string | null }>('/api/media/browse-folder', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ initial_dir: initialDir }),
    });
  },

  browseFile: async () => {
    const tauri = getTauriInternals();
    if (tauri) {
      await bootstrapTauriSession();
      return tauri.invoke<{ file_path: string | null; filename: string | null; parent_dir: string | null }>('pick_file');
    }
    return fetchJson<{ file_path: string | null; filename: string | null; parent_dir: string | null }>(
      '/api/media/browse-file',
      { method: 'POST' }
    );
  },

  pickSaveFile: async (initialDir?: string, defaultFilename?: string, defaultExt?: string) => {
    const tauri = getTauriInternals();
    if (tauri) {
      await bootstrapTauriSession();
      return tauri.invoke<{ file_path: string | null; filename: string | null; parent_dir: string | null }>(
        'pick_save_file',
        { initialDir, defaultFilename: defaultFilename || 'subtitles.ara.ass' }
      );
    }
    return fetchJson<{ file_path: string | null; filename: string | null; parent_dir: string | null }>(
      '/api/media/save-file-dialog',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          initial_dir: initialDir,
          default_filename: defaultFilename || 'subtitles.ara.ass',
          default_ext: defaultExt || '.ass',
        }),
      }
    );
  },

  openInExplorer: async (targetPath: string) => {
    const tauri = getTauriInternals();
    if (tauri) {
      await bootstrapTauriSession();
      const success = await tauri.invoke<boolean>('reveal_in_explorer', { targetPath });
      return { success, target_path: targetPath };
    }
    return fetchJson<{ success: boolean; target_path: string }>('/api/media/open-in-explorer', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ target_path: targetPath }),
    });
  },

  takePendingOpenFile: async (): Promise<{
    file_path: string;
    filename: string;
    parent_dir: string;
  } | null> => {
    const tauri = getTauriInternals();
    if (!tauri) return null;
    await bootstrapTauriSession();
    return tauri.invoke<{
      file_path: string;
      filename: string;
      parent_dir: string;
    } | null>('take_pending_open_file');
  },

  // Translation
  startTranslation: (projectId: string, config: TranslationConfig) =>
    fetchJson<TranslationJob>('/api/translate/start', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId, config }),
    }),

  pauseTranslation: (jobId: string) =>
    fetchJson<{ status: string }>('/api/translate/pause', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ job_id: jobId }),
    }),

  resumeTranslation: (jobId: string) =>
    fetchJson<{ status: string }>('/api/translate/resume', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ job_id: jobId }),
    }),

  cancelTranslation: (jobId: string) =>
    fetchJson<{ status: string }>('/api/translate/cancel', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ job_id: jobId }),
    }),

  estimateTokensCost: (projectId: string, config: TranslationConfig) =>
    fetchJson<{ cues_count: number; total_tokens: number; estimated_cost_usd: number; is_free: boolean }>('/api/translate/estimate', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId, config }),
    }),

  generateCueAlternatives: (projectId: string, cueId: number, config?: TranslationConfig) =>
    fetchJson<{ cue_id: number; locked: boolean; alternatives: CueAlternative[] }>(
      '/api/translate/alternatives',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ project_id: projectId, cue_id: cueId, config }),
      }
    ),

  getModels: (provider: string, endpointUrl?: string, apiKey?: string) =>
    fetchJson<{ provider: string; models: string[]; model_details?: ProviderModelInfo[]; error?: string }>('/api/translate/models', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ provider, endpoint_url: endpointUrl, api_key: apiKey }),
    }),

  testConnection: (provider: string, endpointUrl?: string, apiKey?: string) =>
    fetchJson<ConnectionTestResult>('/api/translate/test-connection', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ provider, endpoint_url: endpointUrl, api_key: apiKey }),
    }),

  clearSessionCache: (sessionId: string) =>
    fetchJson<{ cleared: boolean; entries_removed: number; session_id?: string }>(
      `/api/sessions/${encodeURIComponent(sessionId)}/cache`,
      { method: 'DELETE' }
    ),

  getTranslationPresets: () =>
    fetchJson<{
      presets: TranslationPresetSpec[];
      batch_size_bounds: { min: number; max: number };
      default_preset: TranslationPresetId;
    }>('/api/translate/presets'),

  getTranslationSettings: () =>
    fetchJson<{
      translation_preset: TranslationPresetId | 'auto';
      batch_size: number;
      presets?: TranslationPresetSpec[];
    }>('/api/translate/settings'),

  saveTranslationSettings: (payload: { translation_preset?: TranslationPresetId | 'auto'; batch_size?: number }) =>
    fetchJson<{ translation_preset: TranslationPresetId | 'auto'; batch_size: number }>('/api/translate/settings', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  // QA & Sync
  lintProject: (projectId: string) =>
    fetchJson<{ project_id: string; warnings: QAWarning[]; total_warnings: number }>(`/api/qa-sync/lint/${encodeURIComponent(projectId)}`),

  autoFixProject: (projectId: string) =>
    fetchJson<{ status: string; fixes_applied: number; cues_count: number } & Partial<QcAutoFixSummary>>(
      `/api/qa-sync/auto-fix/${encodeURIComponent(projectId)}`,
      {
        method: 'POST',
      }
    ),

  scanProjectQc: (
    projectId: string,
    optsOrCps: number | { cpsLimit?: number; cplLimit?: number; checkDiacritics?: boolean } = 20,
    cplLimitArg = 42
  ) => {
    const cpsLimit = typeof optsOrCps === 'number' ? optsOrCps : (optsOrCps.cpsLimit ?? 20);
    const cplLimit = typeof optsOrCps === 'number' ? cplLimitArg : (optsOrCps.cplLimit ?? 42);
    const checkDiacritics = typeof optsOrCps === 'object' && Boolean(optsOrCps.checkDiacritics);
    const params = new URLSearchParams({
      cps_limit: String(cpsLimit),
      cpl_limit: String(cplLimit),
    });
    if (checkDiacritics) params.set('check_diacritics', 'true');
    return fetchJson<{ project_id: string; issues: QcIssue[]; total_issues: number }>(
      `/api/qa/${encodeURIComponent(projectId)}/qc-scan?${params.toString()}`
    );
  },

  getSeasonQueueStatus: (batchId: string) =>
    fetchJson<SeasonQueueStatus>(`/api/batch/${encodeURIComponent(batchId)}/season-status`),

  shiftTime: (projectId: string, deltaMs: number) =>
    fetchJson<{ status: string; cues: SubtitleCue[] }>('/api/qa-sync/shift', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId, delta_ms: deltaMs }),
    }),

  linearDriftSync: (projectId: string, t1Orig: number, t1Target: number, t2Orig: number, t2Target: number) =>
    fetchJson<{ status: string; cues: SubtitleCue[] }>('/api/qa-sync/linear-drift', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        project_id: projectId,
        t1_orig: t1Orig,
        t1_target: t1Target,
        t2_orig: t2Orig,
        t2_target: t2Target,
      }),
    }),

  convertFramerate: (projectId: string, fromFps: number, toFps: number) =>
    fetchJson<{ status: string; cues: SubtitleCue[] }>('/api/qa-sync/framerate', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId, from_fps: fromFps, to_fps: toFps }),
    }),

  enforceMinGap: (projectId: string, minGapMs = 80) =>
    fetchJson<{ status: string; cues: SubtitleCue[] }>('/api/qa-sync/min-gap', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project_id: projectId, min_gap_ms: minGapMs }),
    }),

  normalizeProjectGlossary: (projectId: string) =>
    fetchJson<{ status: string; updated_cues: number; cues: SubtitleCue[] }>(
      `/api/qa-sync/normalize-glossary/${encodeURIComponent(projectId)}`,
      { method: 'POST' }
    ),

  condenseProjectCues: (
    projectId: string,
    data: { cue_ids: number[]; cps_limit?: number; cpl_limit?: number; config?: TranslationConfig }
  ) =>
    fetchJson<{
      status: string;
      updated_cues: number;
      updated: Array<[number, string]>;
      skipped_locked_ids: number[];
      failed_ids: number[];
      cues: SubtitleCue[];
    }>(`/api/qa-sync/condense/${encodeURIComponent(projectId)}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(data),
    }),

  // Permanent Works Archive
  listWorks: (q?: string, mediaType?: string) => {
    const params = new URLSearchParams();
    if (q) params.set('q', q);
    if (mediaType && mediaType !== 'all') params.set('media_type', mediaType);
    const qs = params.toString();
    return fetchJson<{ works: WorkSummary[]; total: number }>(`/api/works${qs ? `?${qs}` : ''}`);
  },

  getWork: (workId: string) =>
    fetchJson<WorkArchiveItem>(`/api/works/${encodeURIComponent(workId)}`),

  createWork: (payload: {
    canonical_title: string;
    arabic_title?: string;
    media_type?: MediaWorkType;
    aliases?: string[];
    synopsis?: string;
    world_rules?: string;
    default_style_preset?: string | null;
  }) =>
    fetchJson<WorkArchiveItem>('/api/works', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  updateWork: (
    workId: string,
    payload: Partial<{
      canonical_title: string;
      arabic_title: string;
      media_type: MediaWorkType;
      aliases: string[];
      synopsis: string;
      world_rules: string;
      default_style_preset: string | null;
    }>
  ) =>
    fetchJson<WorkArchiveItem>(`/api/works/${encodeURIComponent(workId)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  deleteWork: (workId: string) =>
    fetchJson<{ success: boolean }>(`/api/works/${encodeURIComponent(workId)}`, { method: 'DELETE' }),

  matchWork: (filenameOrTitle: string) =>
    fetchJson<{ matched: boolean; work: WorkArchiveItem | null }>('/api/works/match', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ filename_or_title: filenameOrTitle }),
    }),

  researchWork: (payload: {
    query: string;
    media_type?: MediaWorkType;
    work_id?: string | null;
    project_id?: string | null;
    mode?: 'preview' | 'save' | 'merge';
    config?: TranslationConfig;
    task_id?: string;
    custom_urls?: string[];
    use_llm?: boolean;
  }) =>
    fetchJson<{
      status: string;
      mode: string;
      work: WorkArchiveItem;
      merge_summary?: {
        added_characters: number;
        updated_characters: number;
        skipped_locked_characters: number;
        added_terms: number;
        updated_terms: number;
        skipped_locked_terms: number;
      } | null;
    }>('/api/works/research', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  addWorkCharacter: (workId: string, charData: Partial<WorkCharacter>) =>
    fetchJson<WorkCharacter>(`/api/works/${encodeURIComponent(workId)}/characters`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(charData),
    }),

  updateWorkCharacter: (workId: string, charId: string, charData: Partial<WorkCharacter>) =>
    fetchJson<WorkCharacter>(`/api/works/${encodeURIComponent(workId)}/characters/${encodeURIComponent(charId)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(charData),
    }),

  deleteWorkCharacter: (workId: string, charId: string) =>
    fetchJson<{ success: boolean }>(`/api/works/${encodeURIComponent(workId)}/characters/${encodeURIComponent(charId)}`, {
      method: 'DELETE',
    }),

  addWorkTerm: (workId: string, termData: Partial<WorkTerm> & { auto_forbidden?: boolean }) =>
    fetchJson<WorkTerm>(`/api/works/${encodeURIComponent(workId)}/terms`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(termData),
    }),

  updateWorkTerm: (workId: string, termId: string, termData: Partial<WorkTerm> & { auto_forbidden?: boolean }) =>
    fetchJson<WorkTerm>(`/api/works/${encodeURIComponent(workId)}/terms/${encodeURIComponent(termId)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(termData),
    }),

  deleteWorkTerm: (workId: string, termId: string) =>
    fetchJson<{ success: boolean }>(`/api/works/${encodeURIComponent(workId)}/terms/${encodeURIComponent(termId)}`, {
      method: 'DELETE',
    }),

  linkProjectToWork: (workId: string, projectId: string) =>
    fetchJson<{ status: string; work_id: string; project_id: string; work: WorkArchiveItem }>(
      `/api/works/${encodeURIComponent(workId)}/link-project/${encodeURIComponent(projectId)}`,
      { method: 'POST' }
    ),

  unlinkProjectFromWork: (projectId: string) =>
    fetchJson<{ status: string; project_id: string }>(
      `/api/works/unlink-project/${encodeURIComponent(projectId)}`,
      { method: 'DELETE' }
    ),

  searchWorkTm: (workId: string, q: string, approvedOnly = true, limit = 50) => {
    const params = new URLSearchParams();
    if (q.trim()) params.set('q', q.trim());
    params.set('approved_only', String(approvedOnly));
    params.set('limit', String(limit));
    return fetchJson<{ work_id: string; hits: WorkTmHit[]; total: number }>(
      `/api/works/${encodeURIComponent(workId)}/tm?${params.toString()}`
    );
  },

  harvestWorkGlossary: (workId: string, approvedOnly = false, minOccurrences = 2) => {
    const params = new URLSearchParams({
      approved_only: String(approvedOnly),
      min_occurrences: String(minOccurrences),
    });
    return fetchJson<{
      work_id: string;
      episodes_scanned: number;
      cues_scanned: number;
      candidates: HarvestedTermCandidate[];
    }>(`/api/works/${encodeURIComponent(workId)}/harvest?${params.toString()}`);
  },

  promoteHarvestedTerms: (
    workId: string,
    terms: Array<{ term: string; target: string; category?: string; notes?: string; is_locked?: boolean }>
  ) =>
    fetchJson<{ added: number; skipped_duplicates: number; work?: WorkArchiveItem }>(
      `/api/works/${encodeURIComponent(workId)}/harvest/promote`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ terms }),
      }
    ),

  importWorksJson: (payload: any) =>
    fetchJson<{ status: string; imported_count: number; works: WorkArchiveItem[] }>('/api/works/import', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ payload }),
    }),

  mergeWork: (workId: string, researchedWork: WorkArchiveItem) =>
    fetchJson<{
      status: string;
      work: WorkArchiveItem;
      merge_summary: {
        added_characters: number;
        updated_characters: number;
        skipped_locked_characters: number;
        added_terms: number;
        updated_terms: number;
        skipped_locked_terms: number;
      };
    }>(`/api/works/${encodeURIComponent(workId)}/merge`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(researchedWork),
    }),

  exportWorkBlob: async (workId: string, format: 'json' | 'csv'): Promise<Blob> => {
    await bootstrapTauriSession();
    const res = await fetch(
      `${BASE_URL}/api/works/${encodeURIComponent(workId)}/export?format=${encodeURIComponent(format)}`,
      { headers: getAuthHeaders() }
    );
    if (!res.ok) {
      throw new ApiError(formatUserError({ message: `HTTP error ${res.status}`, status: res.status }), {
        status: res.status,
      });
    }
    return res.blob();
  },

  // Series Bible & Character Cards
  listSeriesBibles: () =>
    fetchJson<{ bibles: SeriesBible[] }>('/api/series-bibles'),

  createSeriesBible: (data: Partial<SeriesBible> & { title: string }) =>
    fetchJson<{ bible: SeriesBible }>('/api/series-bibles', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(data),
    }),

  getSeriesBible: (bibleId: string) =>
    fetchJson<{ bible: SeriesBible }>(`/api/series-bibles/${encodeURIComponent(bibleId)}`),

  updateSeriesBible: (bibleId: string, data: Partial<SeriesBible>) =>
    fetchJson<{ bible: SeriesBible }>(`/api/series-bibles/${encodeURIComponent(bibleId)}`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(data),
    }),

  deleteSeriesBible: (bibleId: string) =>
    fetchJson<{ deleted: boolean }>(`/api/series-bibles/${encodeURIComponent(bibleId)}`, {
      method: 'DELETE',
    }),

  upsertCharacterCard: (bibleId: string, card: Partial<CharacterCard> & { name: string }) =>
    fetchJson<{ character: CharacterCard }>(
      `/api/series-bibles/${encodeURIComponent(bibleId)}/characters`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(card),
      }
    ),

  deleteCharacterCard: (bibleId: string, charId: string) =>
    fetchJson<{ deleted: boolean }>(
      `/api/series-bibles/${encodeURIComponent(bibleId)}/characters/${encodeURIComponent(charId)}`,
      { method: 'DELETE' }
    ),

  bindProjectSeriesBible: (projectId: string, seriesBibleId: string | null) =>
    fetchJson<{ project_id: string; series_bible_id: string | null }>(
      '/api/series-bibles/bind-project',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ project_id: projectId, series_bible_id: seriesBibleId }),
      }
    ),

  importSeriesBibleFromWork: (req: ImportFromWorkRequest) =>
    fetchJson<ImportFromWorkSummary>('/api/series-bibles/import-from-work', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    }),

  // Phase 4: Waveform Peaks, Live ASS Preview, Cue Timing Delta & Whisper.cpp
  getWaveformPeaks: (mediaPath: string, peaksPerSecond?: number, taskId?: string) =>
    fetchJson<WaveformPeaksResponse>('/api/media/waveform', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        media_path: mediaPath,
        peaks_per_second: peaksPerSecond,
        task_id: taskId,
      }),
    }),

  getLiveAssPreview: (
    projectId: string,
    mode: 'translated' | 'source' | 'bilingual' = 'translated',
    fontName?: string,
    fontSize?: number
  ) => {
    const params = new URLSearchParams({ mode });
    if (fontName) params.set('font_name', fontName);
    if (fontSize) params.set('font_size', String(fontSize));
    return fetchJson<LiveAssPreviewResponse>(
      `/api/projects/${encodeURIComponent(projectId)}/preview-ass?${params.toString()}`
    );
  },

  updateCueTiming: (projectId: string, cueId: number, payload: CueTimingPatchRequest) =>
    fetchJson<{ cue: SubtitleCue }>(
      `/api/projects/${encodeURIComponent(projectId)}/cues/${cueId}/timing`,
      {
        method: 'PATCH',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      }
    ),

  getWhisperStatus: () =>
    fetchJson<WhisperStatusResponse>('/api/media/whisper/status'),

  downloadWhisperAsset: (req: WhisperDownloadRequest) =>
    fetchJson<WhisperDownloadResponse>('/api/media/whisper/download', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
      timeoutMs: 0,
    }),

  cancelWhisperTask: (taskId: string) =>
    fetchJson<{ cancelled: boolean }>('/api/media/tasks/cancel', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ task_id: taskId }),
    }),

  transcribeWithWhisper: (req: WhisperTranscribeRequest) =>
    fetchJson<WhisperTranscribeResponse>('/api/media/whisper/transcribe', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
      timeoutMs: 0,
    }),

  // Wave 1: Scene Cuts, Snap & .subnova-pack
  detectSceneCuts: (req: SceneDetectRequest) =>
    fetchJson<SceneDetectResponse>('/api/media/scene-cuts', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
      timeoutMs: 0,
    }),

  snapToSceneCuts: (req: SnapToScenesRequest) =>
    fetchJson<SnapToScenesResponse>('/api/qa-sync/snap-scenes', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    }),

  exportSubnovaPackBlob: async (
    bibleId: string,
    projectId?: string | null,
    workId?: string | null
  ): Promise<Blob> => {
    await bootstrapTauriSession();
    const params = new URLSearchParams();
    if (projectId) params.set('project_id', projectId);
    if (workId) params.set('work_id', workId);
    const qs = params.toString();
    const res = await fetch(
      `${BASE_URL}/api/series-bibles/${encodeURIComponent(bibleId)}/pack${qs ? `?${qs}` : ''}`,
      { headers: getAuthHeaders() }
    );
    if (!res.ok) {
      throw new ApiError(formatUserError({ message: `HTTP error ${res.status}`, status: res.status }), {
        status: res.status,
      });
    }
    return res.blob();
  },

  importSubnovaPack: async (
    file: File,
    projectId?: string | null
  ): Promise<SubnovaPackImportSummary> => {
    await bootstrapTauriSession();
    const form = new FormData();
    form.append('file', file);
    if (projectId) form.append('project_id', projectId);
    const res = await fetch(`${BASE_URL}/api/series-bibles/pack/import`, {
      method: 'POST',
      headers: getAuthHeaders(),
      body: form,
    });
    if (!res.ok) {
      let msg = `HTTP error ${res.status}`;
      try {
        const payload = await res.json();
        if (payload?.detail) msg = String(payload.detail);
        else if (payload?.error) msg = String(payload.error);
      } catch {}
      throw new ApiError(formatUserError({ message: msg, status: res.status }), {
        status: res.status,
      });
    }
    return res.json();
  },

  // Wave 2: Audio Auto-Sync, GPU Encoders & Source Subtitle Fetcher
  audioAutoSync: (req: AudioAutoSyncRequest) =>
    fetchJson<AudioAutoSyncResponse>('/api/qa-sync/audio-auto-sync', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
      timeoutMs: 0,
    }),

  getGpuEncoders: () =>
    fetchJson<GpuEncoderCapabilities>('/api/media/encoders'),

  searchSourceSubtitles: (req: SubtitleFetchSearchRequest) =>
    fetchJson<SubtitleFetchSearchResponse>('/api/research/subtitles/search', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    }),

  downloadSourceSubtitle: (req: SubtitleFetchDownloadRequest) =>
    fetchJson<SubtitleFetchDownloadResponse>('/api/research/subtitles/download', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    }),

  // Wave 3: VLM Frame Preview, Shorts Karaoke ASS, Speaker Diarization & Speaker Map
  previewVideoFrame: (mediaPath: string, timestampMs: number, cueId?: number) =>
    fetchJson<VisualFrameAttachment>('/api/media/frame-preview', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        media_path: mediaPath,
        timestamp_ms: timestampMs,
        cue_id: cueId,
      }),
    }),

  exportShortsAssBlob: async (
    projectId: string,
    preset: 'highlight' | 'pop' | 'karaoke' = 'highlight',
    fontName?: string,
    fontSize?: number
  ): Promise<Blob> => {
    await bootstrapTauriSession();
    const params = new URLSearchParams({ preset });
    if (fontName) params.set('font_name', fontName);
    if (fontSize) params.set('font_size', String(fontSize));
    const res = await fetch(
      `${BASE_URL}/api/projects/${encodeURIComponent(projectId)}/export-shorts-ass?${params.toString()}`,
      { headers: getAuthHeaders() }
    );
    if (!res.ok) {
      throw new ApiError(formatUserError({ message: `HTTP error ${res.status}`, status: res.status }), {
        status: res.status,
      });
    }
    return res.blob();
  },

  diarizeProject: (projectId: string, req: DiarizationRequest = {}) =>
    fetchJson<DiarizationResponse>(`/api/media/diarize/${encodeURIComponent(projectId)}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
      timeoutMs: 0,
    }),

  updateProjectSpeakerMap: (projectId: string, speakerMap: Record<string, string>) =>
    fetchJson<{ project_id: string; speaker_map: Record<string, string> }>(
      `/api/projects/${encodeURIComponent(projectId)}/speaker-map`,
      {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ speaker_map: speakerMap }),
      }
    ),

  // Feature P1: Speaker, Addressee & Gender Classification Pre-Pass + Review
  startSpeakerClassify: (projectId: string, payload: SpeakerClassifyStartRequest = {}) =>
    fetchJson<SpeakerClassifyStartResponse>(
      `/api/projects/${encodeURIComponent(projectId)}/classify-speakers/start`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      }
    ),

  cancelSpeakerClassify: (projectId: string, taskId?: string) => {
    const body: SpeakerClassifyCancelRequest = taskId ? { task_id: taskId } : {};
    return fetchJson<{ project_id: string; cancelled: boolean }>(
      `/api/projects/${encodeURIComponent(projectId)}/classify-speakers/cancel`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      }
    );
  },

  patchCueLabels: (projectId: string, payload: BulkCueLabelsPatchRequest) =>
    fetchJson<CueLabelUpdateResult>(
      `/api/projects/${encodeURIComponent(projectId)}/cue-labels`,
      {
        method: 'PATCH',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      }
    ),

  clearCueLabels: (projectId: string, payload: ClearCueLabelsRequest = {}) =>
    fetchJson<CueLabelUpdateResult>(
      `/api/projects/${encodeURIComponent(projectId)}/cue-labels`,
      {
        method: 'DELETE',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      }
    ),
};
