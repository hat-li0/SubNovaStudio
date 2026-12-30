import { create } from 'zustand';
import { BatchScanResult, BatchJob, ScannedFileItem } from '../core/batchTypes';
import { batchApi } from '../services/batchApi';
import { api, ApiError } from '../services/api';
import { useTaskStore, createTaskId } from './taskStore';
import { translate } from './i18nStore';

const BATCH_PREFS_KEY = 'subnova_batch_prefs_v1';

interface BatchPrefs {
  outputMode?: 'subtitle_only' | 'soft_mux' | 'both';
  subFormat?: 'ass' | 'srt';
  outputSuffix?: string;
  preserveSourceStyle?: boolean;
  bidiRlmAnchor?: boolean;
  runQaGate?: boolean;
  autoFixBeforeExport?: boolean;
  pauseExportOnErrors?: boolean;
  continueOnError?: boolean;
  outputDir?: string;
}

function loadBatchPrefs(): BatchPrefs {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = localStorage.getItem(BATCH_PREFS_KEY);
    return raw ? JSON.parse(raw) || {} : {};
  } catch {
    return {};
  }
}

function saveBatchPrefs(prefs: BatchPrefs) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      localStorage.setItem(BATCH_PREFS_KEY, JSON.stringify(prefs));
    }
  } catch {}
}

const initialBatchPrefs = loadBatchPrefs();
import { TranslationConfig, StylePreset } from '../core/types';
import {
  isAutoLanguage,
  resolveLanguage,
  resolveNonSelfTargetLang,
} from '../core/languages';
import { useSettingsStore } from './settingsStore';
import { useProjectStore } from './projectStore';

const STANDARD_DEFAULT_SUFFIXES = new Set([
  '',
  '.ara',
  '.eng',
  '.jpn',
  '.kor',
  '.zho',
  '.spa',
  '.fra',
  '.deu',
  '.ita',
  '.por',
  '.rus',
  '.tur',
]);

function maybeAutoUpdateSuffix(currentSuffix: string, nextTargetLang: string): string {
  const normalized = (currentSuffix || '').trim().toLowerCase();
  if (!STANDARD_DEFAULT_SUFFIXES.has(normalized)) {
    return currentSuffix;
  }
  return resolveLanguage(nextTargetLang)?.defaultSuffix ?? '.ara';
}

export interface BatchOverrides {
  source_lang: string;
  target_lang: string;
  batch_size: number;
  concurrency: number;
  temperature: number;
  context_prev_count: number;
  style_preset: StylePreset;
  custom_instruction: string;
  skip_signs: boolean;
  skip_songs: boolean;
  use_translation_cache: boolean;
}

export interface SeasonProgressPayload {
  batch_id: string;
  series_bible_id?: string | null;
  active_episode_id?: string | null;
  completed_episodes: number;
  total_episodes: number;
  tm_entries_propagated: number;
  progress_percent: number;
  status: string;
}

interface BatchState {
  isModalOpen: boolean;
  folderPath: string;
  outputDir: string;
  outputSuffix: string;
  glossaryProjectId: string | null;
  workId: string | null;
  seriesBibleId: string | null;
  seasonProgress: SeasonProgressPayload | null;
  preserveSourceStyle: boolean;
  bidiRlmAnchor: boolean;
  runQaGate: boolean;
  autoFixBeforeExport: boolean;
  pauseExportOnErrors: boolean;
  overrides: BatchOverrides;
  isScanning: boolean;
  scanResult: BatchScanResult | null;
  queueItems: ScannedFileItem[];
  selectedFilenames: Set<string>;
  selectedTracks: Record<string, number>;
  customOutputNames: Record<string, string>;
  outputMode: 'subtitle_only' | 'soft_mux' | 'both';
  subFormat: 'ass' | 'srt';
  continueOnError: boolean;
  activeJob: BatchJob | null;
  batchHistory: BatchJob[];
  isLoadingHistory: boolean;
  isProcessing: boolean;
  errorMessage: string | null;

  openModal: (initialPath?: string) => void;
  closeModal: () => void;
  setFolderPath: (path: string) => void;
  setOutputDir: (dir: string) => void;
  setOutputSuffix: (suffix: string) => void;
  setGlossaryProjectId: (projectId: string | null) => void;
  setWorkId: (workId: string | null) => void;
  setSeriesBibleId: (bibleId: string | null) => void;
  applySeasonQueueProgress: (payload: SeasonProgressPayload) => void;
  setPreserveSourceStyle: (val: boolean) => void;
  setBidiRlmAnchor: (val: boolean) => void;
  setRunQaGate: (val: boolean) => void;
  setAutoFixBeforeExport: (val: boolean) => void;
  setPauseExportOnErrors: (val: boolean) => void;
  overridesCustomized: boolean;
  setOverride: <K extends keyof BatchOverrides>(key: K, value: BatchOverrides[K]) => void;
  swapBatchLanguages: () => void;
  syncOverridesFromConfig: (config: TranslationConfig) => void;
  scanFolder: (path: string) => Promise<void>;
  addManualFile: (filePath: string, filename: string) => void;
  removeQueueItem: (filename: string) => void;
  moveQueueItem: (index: number, direction: -1 | 1) => void;
  setCustomOutputName: (filename: string, stem: string) => void;
  toggleSelectFile: (filename: string) => void;
  selectAllFiles: () => void;
  deselectAllFiles: () => void;
  setTrackForFile: (filename: string, streamIndex: number) => void;
  setOutputMode: (mode: 'subtitle_only' | 'soft_mux' | 'both') => void;
  setSubFormat: (fmt: 'ass' | 'srt') => void;
  setContinueOnError: (val: boolean) => void;
  startBatch: (baseConfig: TranslationConfig) => Promise<void>;
  applyLiveConfig: (baseConfig: TranslationConfig) => Promise<void>;
  retryFailedBatch: () => Promise<void>;
  retrySingleEpisode: (episodeId: string) => Promise<void>;
  pauseBatch: () => Promise<void>;
  resumeBatch: () => Promise<void>;
  cancelBatch: () => Promise<void>;
  refreshJobStatus: () => Promise<void>;
  loadBatchHistory: () => Promise<void>;
  selectHistoryJob: (job: BatchJob) => Promise<void>;
  deleteHistoryJob: (batchId: string) => Promise<void>;
  clearError: () => void;
}

function persistBatchPrefs(s: BatchState) {
  saveBatchPrefs({
    outputMode: s.outputMode,
    subFormat: s.subFormat,
    outputSuffix: s.outputSuffix,
    preserveSourceStyle: s.preserveSourceStyle,
    bidiRlmAnchor: s.bidiRlmAnchor,
    runQaGate: s.runQaGate,
    autoFixBeforeExport: s.autoFixBeforeExport,
    pauseExportOnErrors: s.pauseExportOnErrors,
    continueOnError: s.continueOnError,
    outputDir: s.outputDir,
  });
}

const initialSettingsConfig = useSettingsStore.getState().config;

const DEFAULT_OVERRIDES: BatchOverrides = {
  source_lang: initialSettingsConfig.source_lang || 'English',
  target_lang: initialSettingsConfig.target_lang || 'Arabic',
  batch_size: 8,
  concurrency: 1,
  temperature: 0.15,
  context_prev_count: 4,
  style_preset: 'faithful_source',
  custom_instruction: '',
  skip_signs: false,
  skip_songs: true,
  use_translation_cache: true,
};

export const useBatchStore = create<BatchState>((set, get) => ({
  isModalOpen: false,
  folderPath: '',
  outputDir: '',
  outputSuffix: initialBatchPrefs.outputSuffix ?? '.ara',
  glossaryProjectId: null,
  workId: null,
  seriesBibleId: null,
  seasonProgress: null,
  preserveSourceStyle: initialBatchPrefs.preserveSourceStyle ?? true,
  bidiRlmAnchor: initialBatchPrefs.bidiRlmAnchor ?? true,
  runQaGate: initialBatchPrefs.runQaGate ?? true,
  autoFixBeforeExport: initialBatchPrefs.autoFixBeforeExport ?? false,
  pauseExportOnErrors: initialBatchPrefs.pauseExportOnErrors ?? false,
  overridesCustomized: false,
  overrides: { ...DEFAULT_OVERRIDES },
  isScanning: false,
  scanResult: null,
  queueItems: [],
  selectedFilenames: new Set(),
  selectedTracks: {},
  customOutputNames: {},
  outputMode: initialBatchPrefs.outputMode ?? 'both',
  subFormat: initialBatchPrefs.subFormat ?? 'ass',
  continueOnError: initialBatchPrefs.continueOnError ?? true,
  activeJob: null,
  batchHistory: [],
  isLoadingHistory: false,
  isProcessing: false,
  errorMessage: null,

  openModal: (initialPath = '') => {
    set({ isModalOpen: true, errorMessage: null });
    if (initialPath) {
      set({ folderPath: initialPath });
      get().scanFolder(initialPath);
    }
  },

  closeModal: () => set({ isModalOpen: false, errorMessage: null }),
  setFolderPath: (path) => set({ folderPath: path }),
  setOutputDir: (dir) => {
    set({ outputDir: dir });
  },
  setOutputSuffix: (suffix) => {
    set({ outputSuffix: suffix });
    persistBatchPrefs(get());
  },
  setGlossaryProjectId: (projectId) => set({ glossaryProjectId: projectId }),
  setWorkId: (workId) => set({ workId }),
  setSeriesBibleId: (seriesBibleId) => set({ seriesBibleId }),
  applySeasonQueueProgress: (payload) => set({ seasonProgress: payload }),
  setPreserveSourceStyle: (val) => {
    set({ preserveSourceStyle: val });
    persistBatchPrefs(get());
  },
  setBidiRlmAnchor: (val) => {
    set({ bidiRlmAnchor: val });
    persistBatchPrefs(get());
  },
  setRunQaGate: (val) => {
    set({ runQaGate: val });
    persistBatchPrefs(get());
  },
  setAutoFixBeforeExport: (val) => {
    set({ autoFixBeforeExport: val });
    persistBatchPrefs(get());
  },
  setPauseExportOnErrors: (val) => {
    set({ pauseExportOnErrors: val });
    persistBatchPrefs(get());
  },
  clearError: () => set({ errorMessage: null }),

  setOverride: (key, value) => {
    set((s) => {
      const nextOverrides: BatchOverrides = { ...s.overrides, [key]: value };
      let nextSuffix = s.outputSuffix;

      if (key === 'source_lang') {
        const nextSrc = (String(value) || '').trim() || 'auto';
        nextOverrides.source_lang = nextSrc;
        const adjustedTarget = resolveNonSelfTargetLang(nextSrc, s.overrides.target_lang);
        if (adjustedTarget) {
          nextOverrides.target_lang = adjustedTarget;
          nextSuffix = maybeAutoUpdateSuffix(s.outputSuffix, adjustedTarget);
        }
      } else if (key === 'target_lang') {
        const rawTgt = (String(value) || '').trim();
        const nextTgt = !rawTgt || isAutoLanguage(rawTgt) ? 'Arabic' : rawTgt;
        nextOverrides.target_lang = nextTgt;
        const adjustedSource = resolveNonSelfTargetLang(nextTgt, s.overrides.source_lang);
        if (adjustedSource) {
          nextOverrides.source_lang = adjustedSource;
        }
        nextSuffix = maybeAutoUpdateSuffix(s.outputSuffix, nextTgt);
      }

      return {
        overridesCustomized: true,
        overrides: nextOverrides,
        outputSuffix: nextSuffix,
      };
    });
    if (key === 'source_lang' || key === 'target_lang') {
      persistBatchPrefs(get());
    }
  },

  swapBatchLanguages: () => {
    set((s) => {
      let resolvedSource = s.overrides.source_lang;
      if (isAutoLanguage(resolvedSource)) {
        const projState = useProjectStore.getState();
        const candidate =
          projState.detectedSourceLang || projState.currentProject?.source_lang || null;
        resolvedSource = candidate && !isAutoLanguage(candidate) ? candidate : 'English';
      }
      const nextSource = (s.overrides.target_lang || '').trim() || 'Arabic';
      let nextTarget = resolvedSource;
      const adjustedTarget = resolveNonSelfTargetLang(nextSource, nextTarget);
      if (adjustedTarget) {
        nextTarget = adjustedTarget;
      }
      const nextSuffix = maybeAutoUpdateSuffix(s.outputSuffix, nextTarget);
      return {
        overridesCustomized: true,
        outputSuffix: nextSuffix,
        overrides: {
          ...s.overrides,
          source_lang: nextSource,
          target_lang: nextTarget,
        },
      };
    });
    persistBatchPrefs(get());
  },

  syncOverridesFromConfig: (config) => {
    if (get().overridesCustomized) return;
    const nextSource = config.source_lang || 'English';
    const rawTarget = config.target_lang || 'Arabic';
    const nextTarget = resolveNonSelfTargetLang(nextSource, rawTarget) ?? rawTarget;
    const nextSuffix = maybeAutoUpdateSuffix(get().outputSuffix, nextTarget);
    set({
      outputSuffix: nextSuffix,
      overrides: {
        source_lang: nextSource,
        target_lang: nextTarget,
        batch_size: config.batch_size || 8,
        concurrency: config.concurrency || 1,
        temperature: config.temperature ?? 0.15,
        context_prev_count: config.context_prev_count ?? 4,
        style_preset: config.style_preset || 'faithful_source',
        custom_instruction: config.custom_instruction || '',
        skip_signs: config.skip_signs ?? false,
        skip_songs: config.skip_songs ?? true,
        use_translation_cache: config.use_translation_cache ?? true,
      },
    });
  },

  scanFolder: async (path) => {
    if (!path.trim()) return;
    set({ isScanning: true, errorMessage: null });
    const taskId = createTaskId('scan');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'batch_scan',
      title: translate('batchScanFolderTitle'),
      stage: translate('batchScanFolderStage'),
      filename: path.trim(),
      percent: 5,
      mode: 'modal',
      cancellable: true,
    });
    try {
      const result = await batchApi.scanBatchFolder(path.trim(), taskId);
      const selected = new Set(result.items.map((i) => i.filename));
      const tracks: Record<string, number> = {};
      result.items.forEach((item) => {
        if (item.suggested_stream_index !== undefined && item.suggested_stream_index !== null) {
          tracks[item.filename] = item.suggested_stream_index;
        } else if (item.tracks.length > 0) {
          tracks[item.filename] = item.tracks[0].index;
        }
      });
      set({
        folderPath: path.trim(),
        outputDir: '',
        scanResult: result,
        queueItems: [...result.items],
        selectedFilenames: selected,
        selectedTracks: tracks,
        customOutputNames: {},
      });
      useTaskStore.getState().completeTask(taskId, translate('batchScanFolderDone', { count: result.items.length }), 800);
    } catch (e: any) {
      if (e instanceof ApiError && (e.code === 'task_cancelled' || e.status === 499)) {
        useTaskStore.getState().markCancelled(taskId, translate('batchScanFolderCancelled'));
      } else {
        const msg = e?.message || 'Failed to scan folder';
        useTaskStore.getState().failTask(taskId, msg);
        set({ errorMessage: msg });
      }
    } finally {
      set({ isScanning: false });
    }
  },

  addManualFile: (filePath, filename) => {
    const ext = filename.split('.').pop()?.toLowerCase() || '';
    const isSub = ['srt', 'ass', 'ssa', 'vtt', 'sub', 'sbv'].includes(ext);
    const parentDir = filePath.split(/[\\/]/).slice(0, -1).join('\\');
    const newItem: ScannedFileItem = {
      file_path: filePath,
      filename,
      file_type: isSub ? 'subtitle' : 'video',
      size_bytes: 0,
      duration_sec: 0,
      tracks: [],
    };
    set((s) => {
      if (s.queueItems.some((i) => i.file_path === filePath)) return s;
      const nextSelected = new Set(s.selectedFilenames);
      nextSelected.add(filename);
      return {
        folderPath: s.folderPath || parentDir,
        queueItems: [...s.queueItems, newItem],
        selectedFilenames: nextSelected,
      };
    });
    if (!isSub) {
      const taskId = createTaskId('inspect');
      useTaskStore.getState().startTask({
        id: taskId,
        kind: 'inspect_media',
        title: translate('batchProbeVideoTitle'),
        stage: translate('batchProbeVideoStage'),
        filename,
        percent: 20,
        mode: 'background',
        cancellable: false,
      });
      api.inspectMedia(filePath, taskId).then((info) => {
        const subTracks = (info?.tracks || []).filter((t) => t.track_type === 'subtitle');
        const textTracks = subTracks.filter((t) => !t.is_bitmap);
        const best =
          textTracks.find((t) => (t.language || '').toLowerCase().startsWith('en')) ||
          textTracks.find((t) => t.is_default) ||
          textTracks[0];
        set((s) => ({
          queueItems: s.queueItems.map((it) =>
            it.file_path === filePath ? { ...it, tracks: subTracks } : it
          ),
          selectedTracks: best
            ? { ...s.selectedTracks, [filename]: best.index }
            : s.selectedTracks,
        }));
        useTaskStore.getState().completeTask(taskId, translate('batchProbeVideoDone'), 800);
      }).catch(() => {
        useTaskStore.getState().dismissTask(taskId);
      });
    }
  },

  removeQueueItem: (filename) =>
    set((s) => {
      const nextSelected = new Set(s.selectedFilenames);
      nextSelected.delete(filename);
      return {
        queueItems: s.queueItems.filter((i) => i.filename !== filename),
        selectedFilenames: nextSelected,
      };
    }),

  moveQueueItem: (index, direction) =>
    set((s) => {
      const target = index + direction;
      if (target < 0 || target >= s.queueItems.length) return s;
      const copy = [...s.queueItems];
      const [moved] = copy.splice(index, 1);
      copy.splice(target, 0, moved);
      return { queueItems: copy };
    }),

  setCustomOutputName: (filename, stem) =>
    set((s) => ({
      customOutputNames: { ...s.customOutputNames, [filename]: stem },
    })),

  toggleSelectFile: (filename) => {
    const cur = new Set(get().selectedFilenames);
    if (cur.has(filename)) cur.delete(filename);
    else cur.add(filename);
    set({ selectedFilenames: cur });
  },

  selectAllFiles: () => {
    set({ selectedFilenames: new Set(get().queueItems.map((i) => i.filename)) });
  },

  deselectAllFiles: () => set({ selectedFilenames: new Set() }),

  setTrackForFile: (filename, streamIndex) => {
    set((state) => ({
      selectedTracks: { ...state.selectedTracks, [filename]: streamIndex },
    }));
  },

  setOutputMode: (mode) => {
    set({ outputMode: mode });
    persistBatchPrefs(get());
  },
  setSubFormat: (fmt) => {
    set({ subFormat: fmt });
    persistBatchPrefs(get());
  },
  setContinueOnError: (val) => {
    set({ continueOnError: val });
    persistBatchPrefs(get());
  },

  startBatch: async (baseConfig) => {
    const {
      queueItems,
      selectedFilenames,
      selectedTracks,
      customOutputNames,
      outputMode,
      subFormat,
      continueOnError,
      folderPath,
      outputDir,
      outputSuffix,
      glossaryProjectId,
      workId,
      seriesBibleId,
      preserveSourceStyle,
      bidiRlmAnchor,
      runQaGate,
      autoFixBeforeExport,
      pauseExportOnErrors,
      overrides,
    } = get();

    const activeItems = queueItems.filter((i) => selectedFilenames.has(i.filename));
    if (activeItems.length === 0) return;

    const detectSubtitleCodec = (filename: string): string => {
      const lower = filename.toLowerCase();
      if (lower.endsWith('.ass') || lower.endsWith('.ssa')) return 'ass';
      if (lower.endsWith('.vtt')) return 'webvtt';
      return 'subrip';
    };

    const mergedConfig: TranslationConfig = {
      ...baseConfig,
      source_lang: overrides.source_lang || baseConfig.source_lang,
      target_lang: overrides.target_lang || baseConfig.target_lang,
      translation_preset: 'custom',
      batch_size_explicit: true,
      force_prev_ctx: true,
      batch_size: Math.max(1, Math.min(50, overrides.batch_size)),
      concurrency: Math.max(1, Math.min(20, overrides.concurrency)),
      temperature: overrides.temperature,
      context_prev_count: Math.max(0, Math.min(10, overrides.context_prev_count ?? 4)),
      style_preset: overrides.style_preset,
      custom_instruction: overrides.custom_instruction || undefined,
      skip_signs: overrides.skip_signs,
      skip_songs: overrides.skip_songs,
      bidi_rlm_anchor: bidiRlmAnchor,
      use_translation_cache: overrides.use_translation_cache,
      smooth_pc_mode: overrides.concurrency > 1 ? false : baseConfig.smooth_pc_mode,
    };

    const episodesPayload = activeItems.map((item) => {
      const streamIdx = selectedTracks[item.filename] ?? 0;
      const codec =
        item.tracks.find((t) => t.index === streamIdx)?.codec_name ||
        (item.file_type === 'subtitle' || !item.tracks.length ? detectSubtitleCodec(item.filename) : 'subrip');
      return {
        file_path: item.file_path,
        filename: item.filename,
        file_type: item.file_type,
        selected: true,
        stream_index: streamIdx,
        codec_name: codec,
        matched_sub_path: item.matched_sub_path,
        custom_output_name: customOutputNames[item.filename]?.trim() || undefined,
      };
    });

    set({ isProcessing: true, errorMessage: null });
    try {
      const job = await batchApi.createBatchJob({
        folder_path: folderPath || activeItems[0].file_path.split(/[\\/]/).slice(0, -1).join('\\'),
        config: mergedConfig,
        output_mode: outputMode,
        sub_format: subFormat,
        continue_on_error: continueOnError,
        output_dir: outputDir.trim() || undefined,
        output_suffix: outputSuffix,
        glossary_project_id: glossaryProjectId,
        work_id: workId,
        series_bible_id: seriesBibleId,
        preserve_source_style: preserveSourceStyle,
        bidi_rlm_anchor: bidiRlmAnchor,
        run_qa_gate: runQaGate,
        auto_fix_before_export: autoFixBeforeExport,
        pause_export_on_errors: pauseExportOnErrors,
        episodes: episodesPayload,
      });

      await batchApi.startBatch(job.id);
      set({ activeJob: { ...job, status: 'running' } });
      await get().refreshJobStatus();
    } catch (e: any) {
      set({ errorMessage: e?.message || 'Failed to start batch' });
      throw e;
    } finally {
      set({ isProcessing: false });
    }
  },

  applyLiveConfig: async (baseConfig) => {
    const {
      activeJob,
      outputMode,
      subFormat,
      continueOnError,
      outputDir,
      outputSuffix,
      glossaryProjectId,
      workId,
      seriesBibleId,
      preserveSourceStyle,
      bidiRlmAnchor,
      runQaGate,
      autoFixBeforeExport,
      pauseExportOnErrors,
      overrides,
    } = get();
    if (!activeJob) return;

    const mergedConfig: TranslationConfig = {
      ...baseConfig,
      source_lang: overrides.source_lang || baseConfig.source_lang,
      target_lang: overrides.target_lang || baseConfig.target_lang,
      translation_preset: 'custom',
      batch_size_explicit: true,
      force_prev_ctx: true,
      batch_size: Math.max(1, Math.min(50, overrides.batch_size)),
      concurrency: Math.max(1, Math.min(20, overrides.concurrency)),
      temperature: overrides.temperature,
      context_prev_count: Math.max(0, Math.min(10, overrides.context_prev_count ?? 4)),
      style_preset: overrides.style_preset,
      custom_instruction: overrides.custom_instruction || undefined,
      skip_signs: overrides.skip_signs,
      skip_songs: overrides.skip_songs,
      bidi_rlm_anchor: bidiRlmAnchor,
      use_translation_cache: overrides.use_translation_cache,
      smooth_pc_mode: overrides.concurrency > 1 ? false : baseConfig.smooth_pc_mode,
    };

    const updated = await batchApi.updateBatchConfig(activeJob.id, {
      config: mergedConfig,
      output_mode: outputMode,
      sub_format: subFormat,
      continue_on_error: continueOnError,
      output_dir: outputDir.trim() || undefined,
      output_suffix: outputSuffix,
      glossary_project_id: glossaryProjectId,
      work_id: workId,
      series_bible_id: seriesBibleId,
      preserve_source_style: preserveSourceStyle,
      bidi_rlm_anchor: bidiRlmAnchor,
      run_qa_gate: runQaGate,
      auto_fix_before_export: autoFixBeforeExport,
      pause_export_on_errors: pauseExportOnErrors,
    });
    set({ activeJob: updated });
  },

  retryFailedBatch: async () => {
    const job = get().activeJob;
    if (!job) return;
    set({ isProcessing: true, errorMessage: null });
    try {
      await batchApi.retryFailedBatch(job.id);
      await get().refreshJobStatus();
    } catch (e: any) {
      set({ errorMessage: e?.message || 'Failed to retry episodes' });
    } finally {
      set({ isProcessing: false });
    }
  },

  retrySingleEpisode: async (episodeId: string) => {
    const job = get().activeJob;
    if (!job) return;
    set({ isProcessing: true, errorMessage: null });
    try {
      await batchApi.retryFailedBatch(job.id, episodeId);
      await get().refreshJobStatus();
    } catch (e: any) {
      set({ errorMessage: e?.message || 'Failed to retry episode' });
    } finally {
      set({ isProcessing: false });
    }
  },

  pauseBatch: async () => {
    const job = get().activeJob;
    if (!job) return;
    try {
      await batchApi.pauseBatch(job.id);
      await get().refreshJobStatus();
    } catch (e: any) {
      set({ errorMessage: e?.message });
    }
  },

  resumeBatch: async () => {
    const job = get().activeJob;
    if (!job) return;
    try {
      await batchApi.resumeBatch(job.id);
      await get().refreshJobStatus();
    } catch (e: any) {
      set({ errorMessage: e?.message });
    }
  },

  cancelBatch: async () => {
    const job = get().activeJob;
    if (!job) return;
    try {
      await batchApi.cancelBatch(job.id);
      await get().refreshJobStatus();
    } catch (e: any) {
      set({ errorMessage: e?.message });
    }
  },

  refreshJobStatus: async () => {
    const job = get().activeJob;
    if (!job) return;
    try {
      const updated = await batchApi.getBatch(job.id);
      set({ activeJob: updated });
    } catch {}
  },

  loadBatchHistory: async () => {
    set({ isLoadingHistory: true });
    try {
      const list = await batchApi.getBatches();
      set({ batchHistory: list });
    } catch {
      set({ batchHistory: [] });
    } finally {
      set({ isLoadingHistory: false });
    }
  },

  selectHistoryJob: async (job) => {
    let fullJob = job;
    try {
      fullJob = await batchApi.getBatch(job.id);
    } catch {
      fullJob = { ...job, episodes: job.episodes || [] };
    }
    const episodes = fullJob.episodes || [];
    const rebuiltQueue: ScannedFileItem[] = episodes.map((ep) => ({
      file_path: ep.file_path,
      filename: ep.filename,
      file_type: ep.file_type,
      size_bytes: 0,
      duration_sec: 0,
      tracks: [],
    }));
    const rebuiltSelected = new Set(episodes.filter((ep) => ep.selected).map((ep) => ep.filename));
    set({
      activeJob: fullJob,
      queueItems: rebuiltQueue.length > 0 ? rebuiltQueue : get().queueItems,
      selectedFilenames: rebuiltQueue.length > 0 ? rebuiltSelected : get().selectedFilenames,
      folderPath: fullJob.folder_path,
      outputDir: fullJob.output_dir || '',
      outputSuffix: fullJob.output_suffix || '.ara',
      glossaryProjectId: fullJob.glossary_project_id || null,
      workId: fullJob.work_id || null,
      outputMode: fullJob.output_mode,
      subFormat: fullJob.sub_format,
      continueOnError: fullJob.continue_on_error,
      preserveSourceStyle: fullJob.preserve_source_style ?? true,
      bidiRlmAnchor: fullJob.bidi_rlm_anchor ?? true,
      runQaGate: fullJob.run_qa_gate ?? true,
      autoFixBeforeExport: fullJob.auto_fix_before_export ?? false,
      pauseExportOnErrors: fullJob.pause_export_on_errors ?? false,
    });
  },

  deleteHistoryJob: async (batchId) => {
    await batchApi.deleteBatch(batchId);
    set((s) => ({
      batchHistory: s.batchHistory.filter((b) => b.id !== batchId),
      activeJob: s.activeJob?.id === batchId ? null : s.activeJob,
    }));
  },
}));
