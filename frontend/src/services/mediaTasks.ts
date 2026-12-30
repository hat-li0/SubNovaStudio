import { api, ApiError } from './api';
import { formatUserError } from '../core/errorFormatter';
import { getLanguageLabel } from '../core/languages';
import { MediaTrack, Project } from '../core/types';
import { useProjectStore } from '../store/projectStore';
import { usePlayerStore } from '../store/playerStore';
import { useSettingsStore } from '../store/settingsStore';
import { useToastStore } from '../store/toastStore';
import { useTaskStore, createTaskId, TaskStep } from '../store/taskStore';
import { translate, useI18nStore } from '../store/i18nStore';

export const VIDEO_EXTS = ['mkv', 'mp4', 'mov', 'webm', 'avi', 'ts'];
export const SUB_EXTS = ['srt', 'ass', 'ssa', 'vtt', 'sub', 'sbv'];

export function isDesktopRuntime(): boolean {
  if (typeof window === 'undefined') return false;
  return Boolean((window as any).pywebview || (window as any).__SUBNOVA_DESKTOP__);
}

function isCancelledError(err: any): boolean {
  return Boolean(
    err instanceof ApiError && (err.code === 'task_cancelled' || err.code === 'mux_cancelled' || err.status === 499)
  );
}

export function applyImportLanguageDetection(
  res:
    | {
        project?: Project;
        detected_source_lang?: string | null;
        auto_adjusted_target_lang?: string | null;
      }
    | null
    | undefined
): void {
  if (!res) return;
  const detected = res.detected_source_lang?.trim() || null;
  const adjustedTarget = res.auto_adjusted_target_lang?.trim() || null;
  if (detected) {
    useProjectStore.getState().setDetectedSourceLang(detected);
  }
  const locale = useI18nStore.getState().locale;
  if (detected && adjustedTarget) {
    useToastStore.getState().addToast(
      'info',
      translate('langAutoDetectedAndAdjustedToast', {
        source: getLanguageLabel(detected, locale),
        target: getLanguageLabel(adjustedTarget, locale),
      })
    );
  } else if (detected) {
    useToastStore.getState().addToast(
      'info',
      translate('langAutoDetectedToast', {
        source: getLanguageLabel(detected, locale),
      })
    );
  } else if (adjustedTarget) {
    useToastStore.getState().addToast(
      'info',
      translate('langAutoAdjustedTargetToast', {
        target: getLanguageLabel(adjustedTarget, locale),
      })
    );
  }
}

export async function runBackgroundWaveformExtraction(
  projectId: string,
  mediaPath: string,
  filename?: string
): Promise<void> {
  if (!mediaPath) return;
  const store = useTaskStore.getState();
  const existing = store.tasks.find(
    (t) => t.kind === 'extract_waveform' && t.status === 'running' && t.filename === (filename || mediaPath)
  );
  if (existing) return;

  const taskId = createTaskId('wave');
  store.startTask({
    id: taskId,
    kind: 'extract_waveform',
    title: translate('mediaWaveformTitle'),
    stage: translate('mediaWaveformStage'),
    filename: filename || mediaPath.split(/[\\/]/).pop() || mediaPath,
    percent: null,
    mode: 'background',
    cancellable: true,
  });

  try {
    const wave = await api.extractWaveform(mediaPath, taskId);
    if (useProjectStore.getState().currentProject?.id === projectId && wave.filename) {
      usePlayerStore.getState().setAudioSrc(`/media/stream?path=${encodeURIComponent(wave.filename)}`);
    }
    if (wave.cached) {
      useTaskStore.getState().completeTask(taskId, translate('mediaWaveformLoaded'), 600);
    } else {
      useTaskStore.getState().completeTask(taskId, translate('mediaWaveformDone'), 2200);
    }
  } catch (err: any) {
    if (isCancelledError(err)) {
      useTaskStore.getState().markCancelled(taskId, translate('mediaWaveformCancelled'));
      return;
    }
    useTaskStore.getState().failTask(taskId, formatUserError(err));
  }
}

export async function runBackgroundMediaRecognition(
  projectId: string,
  filename: string,
  mode: 'background' | 'modal' = 'background'
) {
  const taskId = createTaskId('rec');
  useTaskStore.getState().startTask({
    id: taskId,
    kind: 'recognize_media',
    title: translate('mediaResearchTitle'),
    stage: translate('mediaResearchStage'),
    filename,
    percent: 10,
    mode,
    cancellable: false,
  });

  try {
    const res = await api.recognizeMedia({
      filename,
      project_id: projectId,
      config: useSettingsStore.getState().config,
      task_id: taskId,
    });
    if (res?.saved_count > 0 && useProjectStore.getState().currentProject?.id === projectId) {
      const updated = await api.getProject(projectId);
      useProjectStore.getState().mergeProjectGlossary(projectId, updated.glossary || []);
    }
    useTaskStore.getState().completeTask(
      taskId,
      translate('mediaResearchSaved', { count: res?.saved_count ?? 0 }),
      mode === 'modal' ? 1400 : 2200
    );
    return res;
  } catch (err: any) {
    if (mode === 'modal') {
      useTaskStore.getState().failTask(taskId, formatUserError(err));
    } else {
      useTaskStore.getState().dismissTask(taskId);
    }
    throw err;
  }
}

export async function ingestFileFlow(params: {
  filePath: string;
  filename: string;
  parentDir?: string;
  fileBlob?: File;
  droppedAtMs?: number;
  ingestMode?: 'native_drop' | 'file_dialog' | 'http_upload';
  sourceLang?: string;
  targetLang?: string;
  onOpenExtractor: (mediaPath: string, tracks: MediaTrack[]) => void;
  onSuccessClose?: () => void;
  onError?: (msg: string) => void;
}): Promise<void> {
  const { filePath, filename, parentDir, fileBlob, droppedAtMs, ingestMode, sourceLang, targetLang, onOpenExtractor, onSuccessClose, onError } = params;
  const tStart = performance.now();
  if (droppedAtMs) {
    console.info(`[PERF] drop_to_ingest_ms=${Math.max(0, Date.now() - droppedAtMs)}`);
  }
  const ext = filename.split('.').pop()?.toLowerCase() || '';
  if (!VIDEO_EXTS.includes(ext) && !SUB_EXTS.includes(ext)) {
    const msg = translate('mediaUnsupportedExt', { ext: ext || translate('mediaUnknownExt') });
    onError?.(msg);
    useToastStore.getState().addToast('error', msg);
    return;
  }

  const isVideo = VIDEO_EXTS.includes(ext);
  if (isVideo && !filePath && isDesktopRuntime()) {
    const msg = translate('mediaNoLocalPath');
    onError?.(msg);
    useToastStore.getState().addToast('error', msg);
    return;
  }
  const needsUpload = isVideo && !filePath && Boolean(fileBlob);
  const resolvedMode = ingestMode || (needsUpload ? 'http_upload' : 'native_path');
  console.info(`[DROP] mode=${resolvedMode} path=${filePath || '(blob)'} filename=${filename}`);
  const abortController = new AbortController();
  const taskId = createTaskId('ingest');

  const steps: TaskStep[] = isVideo
    ? [
        ...(needsUpload ? [{ id: 'upload', label: translate('mediaStepUploadVideo'), status: 'pending' as const }] : []),
        { id: 'create', label: translate('mediaStepCreateProject'), status: 'pending' as const },
        { id: 'inspect', label: translate('mediaStepInspectTracks'), status: 'pending' as const },
        { id: 'open', label: translate('mediaStepOpenWorkspace'), status: 'pending' as const },
      ]
    : [
        { id: 'create', label: translate('mediaStepCreateProject'), status: 'pending' as const },
        { id: 'parse', label: translate('mediaStepParseSubtitle'), status: 'pending' as const },
        { id: 'open', label: translate('mediaStepOpenWorkspace'), status: 'pending' as const },
      ];

  useTaskStore.getState().startTask({
    id: taskId,
    kind: 'ingest_file',
    title: isVideo ? translate('mediaImportVideoTitle') : translate('mediaImportSubTitle'),
    stage: needsUpload ? translate('mediaStageUploadingVideo') : translate('mediaStageCreatingProject'),
    filename,
    percent: needsUpload ? 0 : 15,
    mode: 'modal',
    cancellable: true,
    steps,
    onCancel: () => {
      abortController.abort();
    },
  });

  let createdProjectId: string | null = null;
  try {
    await useProjectStore.getState().flushPendingSave();
    const activeCfg = useSettingsStore.getState().config;
    const initialSourceLang = sourceLang || activeCfg.source_lang || 'English';
    const initialTargetLang = targetLang || activeCfg.target_lang || 'Arabic';
    const initialStylePreset = activeCfg.style_preset || 'modern_standard_arabic';
    if (isVideo) {
      let mediaPath = filePath;
      let actualFilename = filename;
      if (needsUpload && fileBlob) {
        useTaskStore.getState().setStepStatus(taskId, 'upload', 'running');
        const up = await api.uploadVideo(fileBlob, {
          signal: abortController.signal,
          onProgress: (pct, loaded, total) => {
            const mbLoaded = (loaded / (1024 * 1024)).toFixed(1);
            const mbTotal = (total / (1024 * 1024)).toFixed(1);
            useTaskStore.getState().updateTask(taskId, {
              percent: Math.round(pct * 0.7),
              stage: translate('mediaStageUploadingProgress', { loaded: mbLoaded, total: mbTotal }),
            });
          },
        });
        mediaPath = up.media_path;
        actualFilename = up.filename;
        useTaskStore.getState().setStepStatus(taskId, 'upload', 'done');
      }

      if (abortController.signal.aborted) {
        throw new ApiError(translate('mediaOpCancelled'), { status: 499, code: 'task_cancelled' });
      }

      let p;
      let inspection: { tracks: MediaTrack[] } | null = null;
      let createMs = 0;
      let inspectMs = 0;

      if (needsUpload) {
        useTaskStore.getState().setStepStatus(taskId, 'create', 'running');
        useTaskStore.getState().updateTask(taskId, {
          stage: translate('mediaStageCreatingProject'),
          percent: 75,
        });

        const tCreate = performance.now();
        p = await api.createProject(
          filename.replace(/\.[^/.]+$/, ''),
          initialSourceLang,
          initialTargetLang,
          initialStylePreset,
          {
            media_path: mediaPath,
            original_filename: filename,
            source_dir: parentDir,
            ingest_mode: resolvedMode,
          }
        );
        createMs = performance.now() - tCreate;
        createdProjectId = p.id;
        p.media_filename = actualFilename;
        useTaskStore.getState().setStepStatus(taskId, 'create', 'done');

        useTaskStore.getState().setStepStatus(taskId, 'inspect', 'running');
        useTaskStore.getState().updateTask(taskId, {
          stage: translate('mediaStageInspectingSubTracks'),
          percent: 82,
        });

        const tInspect = performance.now();
        try {
          inspection = await api.inspectMedia(mediaPath, taskId);
        } catch (inspectErr) {
          console.warn('Media inspection failed or ffprobe unavailable:', inspectErr);
        }
        inspectMs = performance.now() - tInspect;
        useTaskStore.getState().setStepStatus(taskId, 'inspect', 'done');
      } else {
        // Zero-Copy desktop path: create project and run fast ffprobe inspection in parallel
        useTaskStore.getState().setStepStatus(taskId, 'create', 'running');
        useTaskStore.getState().setStepStatus(taskId, 'inspect', 'running');
        useTaskStore.getState().updateTask(taskId, {
          stage: translate('mediaStageCreateAndInspect'),
          percent: 35,
        });

        const tCreate = performance.now();
        const createPromise = api
          .createProject(
            filename.replace(/\.[^/.]+$/, ''),
            initialSourceLang,
            initialTargetLang,
            initialStylePreset,
            {
              media_path: mediaPath,
              original_filename: filename,
              source_dir: parentDir,
              ingest_mode: resolvedMode,
            }
          )
          .then((proj) => {
            createMs = performance.now() - tCreate;
            return proj;
          });

        const tInspect = performance.now();
        const inspectPromise = api
          .inspectMedia(mediaPath, taskId)
          .then((res) => {
            inspectMs = performance.now() - tInspect;
            return res;
          })
          .catch((inspectErr) => {
            inspectMs = performance.now() - tInspect;
            console.warn('Media inspection failed or ffprobe unavailable:', inspectErr);
            return null;
          });

        const [createdProj, inspectRes] = await Promise.all([createPromise, inspectPromise]);
        p = createdProj;
        createdProjectId = p.id;
        p.media_filename = actualFilename;
        inspection = inspectRes;
        useTaskStore.getState().setStepStatus(taskId, 'create', 'done');
        useTaskStore.getState().setStepStatus(taskId, 'inspect', 'done');
      }

      if (abortController.signal.aborted) {
        throw new ApiError(translate('mediaOpCancelled'), { status: 499, code: 'task_cancelled' });
      }

      useTaskStore.getState().setStepStatus(taskId, 'open', 'running');
      useProjectStore.getState().setProject(p);
      usePlayerStore.getState().setAudioSrc(null);
      usePlayerStore.getState().setVideoSrc(`/media/stream?path=${encodeURIComponent(mediaPath || actualFilename)}`);
      useTaskStore.getState().setStepStatus(taskId, 'open', 'done');

      const readyMs = performance.now() - tStart;
      console.info(
        `[PERF] video_ingest_ready mode=${resolvedMode} filename=${filename} create_ms=${createMs.toFixed(1)} ffprobe_ms=${inspectMs.toFixed(1)} total_ms=${readyMs.toFixed(1)} tracks=${inspection?.tracks?.length ?? 0}`
      );

      const subTracks = inspection?.tracks?.filter((t) => t.track_type === 'subtitle') || [];
      if (subTracks.length > 0) {
        useTaskStore.getState().completeTask(taskId, translate('mediaTracksDetected'), 0);
        onSuccessClose?.();
        onOpenExtractor(mediaPath, inspection!.tracks);
        return;
      }

      useTaskStore.getState().completeTask(taskId, translate('mediaVideoOpened'), 700);
      onSuccessClose?.();
      runBackgroundWaveformExtraction(p.id, mediaPath, filename).catch(() => {});
    } else {
      useTaskStore.getState().setStepStatus(taskId, 'create', 'running');
      const p = await api.createProject(
        filename.replace(/\.[^/.]+$/, ''),
        initialSourceLang,
        initialTargetLang,
        initialStylePreset,
        {
          original_filename: filename,
          source_dir: parentDir,
          ingest_mode: resolvedMode,
        }
      );
      createdProjectId = p.id;
      useTaskStore.getState().setStepStatus(taskId, 'create', 'done');

      useTaskStore.getState().setStepStatus(taskId, 'parse', 'running');
      useTaskStore.getState().updateTask(taskId, {
        stage: translate('mediaStageParsingSub'),
        percent: 45,
      });

      let importRes: {
        project?: Project;
        detected_source_lang?: string | null;
        auto_adjusted_target_lang?: string | null;
      } | null = null;
      if (filePath) {
        importRes = await api.importLocalSubtitleFile(p.id, filePath, taskId);
      } else if (fileBlob) {
        importRes = await api.importSubtitles(p.id, fileBlob, taskId);
      }
      const importedProject = importRes?.project || null;
      useTaskStore.getState().setStepStatus(taskId, 'parse', 'done');

      useTaskStore.getState().setStepStatus(taskId, 'open', 'running');
      const finalProject = importedProject || (await api.getProject(p.id));
      useProjectStore.getState().setProject(finalProject);
      applyImportLanguageDetection(importRes);
      const player = usePlayerStore.getState();
      player.setVideoSrc(null);
      player.setAudioSrc(null);
      player.setDurationMs(0);
      player.setCurrentTimeMs(0);
      player.setIsPlaying(false);
      useTaskStore.getState().setStepStatus(taskId, 'open', 'done');

      useTaskStore.getState().completeTask(taskId, translate('mediaSubImported'), 700);
      onSuccessClose?.();

      runBackgroundMediaRecognition(p.id, filename, 'background').catch((err) => {
        console.debug('Background media recognition:', err);
      });
    }
  } catch (err: any) {
    if (createdProjectId) {
      await api.deleteProject(createdProjectId).catch(() => {});
    }
    if (isCancelledError(err) || abortController.signal.aborted) {
      useTaskStore.getState().markCancelled(taskId, translate('mediaAddFileCancelled'));
      return;
    }
    const msg = formatUserError(err);
    useTaskStore.getState().failTask(taskId, msg);
    onError?.(msg);
  }
}

export async function openLocalPathFlow(params: {
  filePath: string;
  filename?: string;
  parentDir?: string;
  droppedAtMs?: number;
  ingestMode?: 'native_drop' | 'file_dialog';
  sourceLang?: string;
  targetLang?: string;
  onOpenExtractor: (mediaPath: string, tracks: MediaTrack[]) => void;
  onSuccessClose?: () => void;
  onError?: (msg: string) => void;
}): Promise<void> {
  const { filePath, droppedAtMs, ingestMode = 'native_drop', sourceLang, targetLang, onOpenExtractor, onSuccessClose, onError } = params;
  const resolvedName = params.filename || filePath.split(/[\\/]/).pop() || filePath;
  const resolvedParent =
    params.parentDir ||
    (filePath.includes('\\') || filePath.includes('/')
      ? filePath.split(/[\\/]/).slice(0, -1).join('\\')
      : undefined);
  await ingestFileFlow({
    filePath,
    filename: resolvedName,
    parentDir: resolvedParent,
    droppedAtMs,
    ingestMode,
    sourceLang,
    targetLang,
    onOpenExtractor,
    onSuccessClose,
    onError,
  });
}

export async function runTrackExtractionTask(params: {
  projectId: string;
  mediaPath: string;
  streamIndex: number;
  codecName: string;
  extractAudio: boolean;
  onComplete?: () => void;
  onError?: (msg: string) => void;
}): Promise<void> {
  const { projectId, mediaPath, streamIndex, codecName, extractAudio, onComplete, onError } = params;
  const filename = mediaPath.split(/[\\/]/).pop() || mediaPath;
  const taskId = createTaskId('extract');

  useTaskStore.getState().startTask({
    id: taskId,
    kind: 'extract_track',
    title: translate('mediaExtractTitle'),
    stage: translate('mediaExtractStage'),
    filename,
    percent: 5,
    mode: 'modal',
    cancellable: true,
  });

  const t0 = performance.now();
  try {
    const res = await api.extractTrack(projectId, mediaPath, streamIndex, codecName, taskId);
    console.info(
      `[PERF] track_extract_complete stream=${streamIndex} cues=${res.cues_count} elapsed_ms=${(performance.now() - t0).toFixed(1)}`
    );
    const updatedProj = res.project || (await api.getProject(projectId));
    useProjectStore.getState().setProject(updatedProj);
    applyImportLanguageDetection(res);
    useTaskStore.getState().completeTask(taskId, translate('mediaExtractDone', { count: res.cues_count }), 900);
    onComplete?.();

    if (extractAudio) {
      runBackgroundWaveformExtraction(projectId, mediaPath, filename).catch(() => {});
    }
    runBackgroundMediaRecognition(projectId, mediaPath, 'background').catch((err) => {
      console.debug('Background media recognition:', err);
    });
  } catch (err: any) {
    if (isCancelledError(err)) {
      useTaskStore.getState().markCancelled(taskId, translate('mediaExtractCancelled'));
      useToastStore.getState().addToast('info', translate('mediaExtractCancelledToast'));
      return;
    }
    const msg = formatUserError(err);
    useTaskStore.getState().failTask(taskId, msg);
    onError?.(msg);
  }
}

export async function runVideoMuxTask(params: {
  projectId: string;
  mediaPath: string;
  muxType: 'soft' | 'hard';
  targetContainer: string;
  destinationDir?: string;
  customFilename?: string;
  exactOutputPath?: string;
  fontName?: string;
  fontSize?: number;
  preserveSourceStyle?: boolean;
  gpuEncoder?: string;
  embedSubsetFonts?: boolean;
  bidiRlmAnchor?: boolean;
}): Promise<{ output_path: string; directory: string; source_dir?: string | null; encoder_used?: string; embedded_fonts?: number }> {
  const {
    projectId,
    mediaPath,
    muxType,
    targetContainer,
    destinationDir,
    customFilename,
    exactOutputPath,
    fontName,
    fontSize,
    preserveSourceStyle,
    gpuEncoder,
    embedSubsetFonts,
    bidiRlmAnchor,
  } = params;
  const effectiveBidiRlmAnchor = bidiRlmAnchor ?? useSettingsStore.getState().config.bidi_rlm_anchor ?? true;
  const filename = customFilename || mediaPath.split(/[\\/]/).pop() || mediaPath;
  const taskId = createTaskId('mux');

  useTaskStore.getState().startTask({
    id: taskId,
    kind: 'mux_video',
    title: muxType === 'soft' ? translate('mediaMuxSoftTitle') : translate('mediaMuxHardTitle'),
    stage: muxType === 'soft' ? translate('mediaMuxSoftStage') : translate('mediaMuxHardStage'),
    filename,
    percent: 5,
    mode: 'background',
    cancellable: true,
    onCancel: () => {
      api.cancelMux(projectId).catch(() => {});
    },
  });

  try {
    await useProjectStore.getState().flushPendingSave();
    const res = await api.muxVideo(
      projectId,
      mediaPath,
      muxType,
      targetContainer,
      destinationDir,
      customFilename,
      exactOutputPath,
      taskId,
      fontName,
      fontSize,
      preserveSourceStyle,
      gpuEncoder,
      embedSubsetFonts,
      effectiveBidiRlmAnchor
    );
    useTaskStore.getState().completeTask(taskId, translate('mediaMuxDone'), 2200);
    return res;
  } catch (err: any) {
    if (isCancelledError(err)) {
      useTaskStore.getState().markCancelled(taskId, translate('mediaMuxCancelled'));
    } else {
      useTaskStore.getState().failTask(taskId, formatUserError(err));
    }
    throw err;
  }
}
