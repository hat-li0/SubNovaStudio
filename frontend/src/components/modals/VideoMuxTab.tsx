import React, { useState, useEffect, useRef, useMemo } from 'react';
import { api, ApiError } from '../../services/api';
import { runVideoMuxTask } from '../../services/mediaTasks';
import { formatUserError } from '../../core/errorFormatter';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import {
  DEFAULT_SUBTITLE_EXPORT_FONT_SIZE,
  getArabicFontLabel,
} from '../../core/arabicFonts';
import { listAssHeaderFonts } from '../../core/subtitleLayout';
import { FontBrowserModal } from './FontBrowserModal';
import {
  Film,
  Loader2,
  Check,
  ExternalLink,
  AlertCircle,
  XCircle,
  Type,
} from 'lucide-react';

const MUX_PREFS_KEY = 'subnova_mux_prefs_v2';

function loadMuxPrefs() {
  try {
    const raw = localStorage.getItem(MUX_PREFS_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

function saveMuxPrefs(prefs: Record<string, any>) {
  try {
    localStorage.setItem(MUX_PREFS_KEY, JSON.stringify(prefs));
  } catch {}
}

interface Props {
  projectId: string;
  mediaPath?: string | null;
  destinationDir: string;
  outputFilename: string;
  targetContainer?: string;
  onContainerChange?: (container: string) => void;
  onBusyChange?: (busy: boolean) => void;
  onDirectorySaved?: (dir: string, sourceDir?: string | null) => void;
}

export const VideoMuxTab: React.FC<Props> = ({
  projectId,
  mediaPath,
  destinationDir,
  outputFilename,
  targetContainer: propTargetContainer,
  onContainerChange,
  onBusyChange,
  onDirectorySaved,
}) => {
  const { t } = useI18nStore();
  const initialPrefs = loadMuxPrefs();
  const currentProject = useProjectStore((s) => s.currentProject);
  const arabicFont = usePlayerStore((s) => s.arabicFont);
  const setArabicFont = usePlayerStore((s) => s.setArabicFont);
  const [muxType, setMuxType] = useState<'soft' | 'hard'>(initialPrefs.muxType || 'soft');
  const [localContainer, setLocalContainer] = useState<string>(initialPrefs.targetContainer || 'mkv');
  const [isMuxing, setIsMuxing] = useState(false);
  const [isCancelling, setIsCancelling] = useState(false);
  const [muxProgress, setMuxProgress] = useState<{ percent: number; message: string } | null>(null);
  const [muxSuccessPath, setMuxSuccessPath] = useState<string | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [isFontBrowserOpen, setIsFontBrowserOpen] = useState(false);
  const userCancelledRef = useRef(false);

  const sourceHeaderFonts = useMemo(
    () => listAssHeaderFonts(currentProject?.raw_ass_header),
    [currentProject?.raw_ass_header]
  );

  const activeContainer = propTargetContainer ?? localContainer;

  useEffect(() => {
    saveMuxPrefs({ muxType, targetContainer: activeContainer });
  }, [muxType, activeContainer]);

  useEffect(() => {
    const onMuxProgress = (ev: Event) => {
      const detail = (ev as CustomEvent<{ project_id?: string; percent?: number; message?: string; status?: string }>).detail;
      if (!detail || detail.project_id !== projectId) return;
      if (detail.status === 'cancelled') {
        setMuxProgress(null);
        return;
      }
      setMuxProgress({
        percent: typeof detail.percent === 'number' ? detail.percent : 0,
        message: detail.message || '',
      });
    };
    window.addEventListener('subnova-mux-progress', onMuxProgress);
    return () => window.removeEventListener('subnova-mux-progress', onMuxProgress);
  }, [projectId]);

  const syncLegacySourceDir = (directory?: string | null, backendSourceDir?: string | null) => {
    const resolved = backendSourceDir || directory;
    if (!resolved) return;
    const cur = useProjectStore.getState().currentProject;
    if (cur && cur.id === projectId && !cur.source_dir) {
      useProjectStore.setState({ currentProject: { ...cur, source_dir: resolved } });
    }
    onDirectorySaved?.(resolved, backendSourceDir);
  };

  const notifyMuxSuccess = (outputPath: string) => {
    setMuxSuccessPath(outputPath);
    useToastStore.getState().addToast(
      'success',
      t('muxSavedSuccess', { path: outputPath }),
      {
        actionLabel: t('shellOpenFolder'),
        onAction: () => {
          api.openInExplorer(outputPath).catch(() => {});
        },
        durationMs: 7000,
      }
    );
  };

  const handleCancelMux = async () => {
    if (!isMuxing || isCancelling) return;
    userCancelledRef.current = true;
    setIsCancelling(true);
    try {
      await api.cancelMux(projectId);
    } catch {}
  };

  const handleStartMux = async () => {
    if (!mediaPath) {
      setErrorMessage('No video container associated with this project.');
      return;
    }
    userCancelledRef.current = false;
    setIsCancelling(false);
    setIsMuxing(true);
    setMuxProgress({
      percent: 5,
      message: muxType === 'soft' ? t('mediaMuxSoftStage') : t('mediaMuxHardStage'),
    });
    onBusyChange?.(true);
    setMuxSuccessPath(null);
    setErrorMessage(null);

    // Enforce safe non-colliding output filename with matching target container extension
    const stem = outputFilename.replace(/\.[^/.]+$/, '');
    const mediaName = mediaPath.split(/[\\/]/).pop() || '';
    let safeName = `${stem}.${activeContainer}`;
    if (safeName.toLowerCase() === mediaName.toLowerCase()) {
      safeName = `${stem}_subtitled.${activeContainer}`;
    }

    try {
      const res = await runVideoMuxTask({
        projectId,
        mediaPath,
        muxType,
        targetContainer: activeContainer,
        destinationDir: destinationDir || undefined,
        customFilename: safeName,
        fontName: arabicFont,
        fontSize: DEFAULT_SUBTITLE_EXPORT_FONT_SIZE,
        preserveSourceStyle: true,
      });
      syncLegacySourceDir(res.directory, res.source_dir);
      notifyMuxSuccess(res.output_path);
    } catch (e: any) {
      if (
        e instanceof ApiError &&
        (e.code === 'permission_denied' || e.code === 'destination_required' || e.status === 403 || e.status === 409)
      ) {
        useToastStore.getState().addToast(
          'warning',
          e.code === 'permission_denied'
            ? t('exportNoWritePermissionAlt')
            : t('exportMissingDirAlt')
        );
        try {
          const picked = await api.pickSaveFile(
            e.directory || destinationDir || undefined,
            e.suggested_filename || safeName,
            `.${activeContainer}`
          );
          if (picked.file_path) {
            const retryRes = await runVideoMuxTask({
              projectId,
              mediaPath,
              muxType,
              targetContainer: activeContainer,
              exactOutputPath: picked.file_path,
              fontName: arabicFont,
              fontSize: DEFAULT_SUBTITLE_EXPORT_FONT_SIZE,
              preserveSourceStyle: true,
            });
            syncLegacySourceDir(retryRes.directory, retryRes.source_dir);
            notifyMuxSuccess(retryRes.output_path);
          }
        } catch (retryErr: any) {
          if ((retryErr instanceof ApiError && (retryErr.code === 'mux_cancelled' || retryErr.status === 499)) || userCancelledRef.current) {
            setMuxProgress(null);
            setErrorMessage(null);
            useToastStore.getState().addToast('info', t('muxCancelledCleanedToast'));
          } else {
            const msg = t('muxFailedToast', { error: formatUserError(retryErr) });
            setErrorMessage(msg);
            useToastStore.getState().addToast('error', msg);
          }
        }
      } else if ((e instanceof ApiError && (e.code === 'mux_cancelled' || e.status === 499)) || userCancelledRef.current) {
        setMuxProgress(null);
        setErrorMessage(null);
        useToastStore.getState().addToast('info', t('muxCancelledCleanedToast'));
      } else {
        const msg = t('muxFailedToast', { error: formatUserError(e) });
        setErrorMessage(msg);
        useToastStore.getState().addToast('error', msg);
      }
    } finally {
      setIsMuxing(false);
      setIsCancelling(false);
      setMuxProgress(null);
      onBusyChange?.(false);
    }
  };

  const handleOpenFolder = async (path: string) => {
    try {
      await api.openInExplorer(path);
    } catch {}
  };

  return (
    <div className="flex flex-col gap-4">
      {errorMessage && (
        <div className="p-2.5 rounded bg-rose-950/70 border border-rose-800/50 text-rose-300 text-[11px] flex items-center justify-between">
          <div className="flex items-center gap-1.5">
            <AlertCircle className="w-3.5 h-3.5 shrink-0" />
            <span>{errorMessage}</span>
          </div>
          <button onClick={() => setErrorMessage(null)} className="text-rose-400 hover:text-white">✕</button>
        </div>
      )}

      {/* FFmpeg Output Method */}
      <div>
        <label className="text-[11px] text-slate-400 mb-1 block">FFmpeg Output Method</label>
        <div className="grid grid-cols-2 gap-2">
          <button
            onClick={() => setMuxType('soft')}
            className={`p-3 rounded border text-left flex flex-col gap-1 transition-all ${
              muxType === 'soft'
                ? 'bg-indigo-950/40 border-indigo-500 text-white'
                : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:border-slate-700'
            }`}
          >
            <span className="font-semibold text-xs text-slate-200">{t('muxSoftTitle')}</span>
            <span className="text-[10px] text-slate-500">
              Zero-loss packaging. Adds subtitle track without re-encoding video.
            </span>
          </button>

          <button
            onClick={() => setMuxType('hard')}
            className={`p-3 rounded border text-left flex flex-col gap-1 transition-all ${
              muxType === 'hard'
                ? 'bg-indigo-950/40 border-indigo-500 text-white'
                : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:border-slate-700'
            }`}
          >
            <span className="font-semibold text-xs text-slate-200">{t('muxHardTitle')}</span>
            <span className="text-[10px] text-slate-500">
              Permanently burns styled Arabic subtitles into the video pixels.
            </span>
          </button>
        </div>
      </div>

      {/* Container Format */}
      <div>
        <label className="text-[11px] text-slate-400 mb-1 block">Container Format</label>
        <select
          value={activeContainer}
          onChange={(e) => {
            setLocalContainer(e.target.value);
            onContainerChange?.(e.target.value);
          }}
          className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-slate-200 outline-none"
        >
          <option value="mkv">Matroska (.mkv) - Recommended for ASS styling</option>
          <option value="mp4">MP4 (.mp4) - Standard web container</option>
        </select>
      </div>

      {/* Subtitle Font for Video Mux/Burn */}
      <div className="flex items-center justify-between gap-2 bg-obsidian-canvas px-3 py-2 rounded-md border border-obsidian-border">
        <div className="flex flex-col min-w-0">
          <span className="text-[10px] text-slate-400">{t('muxFontLabel')}</span>
          <span className="text-xs font-semibold text-slate-100 truncate">
            {getArabicFontLabel(arabicFont)}
          </span>
        </div>
        <button
          type="button"
          onClick={() => setIsFontBrowserOpen(true)}
          className="px-2.5 py-1.5 rounded bg-indigo-950/70 hover:bg-indigo-900/80 border border-indigo-500/40 text-indigo-200 text-[10px] font-semibold flex items-center gap-1 shrink-0 transition-colors"
        >
          <Type className="w-3.5 h-3.5" />
          <span>{t('muxFontBrowserBtn')}</span>
        </button>
      </div>

      {muxSuccessPath && (
        <div className="p-2.5 rounded bg-emerald-950/60 border border-emerald-800/40 text-emerald-300 text-[11px] flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5 truncate">
            <Check className="w-4 h-4 text-emerald-400 shrink-0" />
            <span className="truncate">Saved to: {muxSuccessPath}</span>
          </div>
          <button
            onClick={() => handleOpenFolder(muxSuccessPath)}
            className="px-2 py-0.5 rounded bg-emerald-900/80 hover:bg-emerald-800 text-white text-[10px] shrink-0 flex items-center gap-1"
          >
            <ExternalLink className="w-3 h-3" />
            <span>Open Folder</span>
          </button>
        </div>
      )}

      {isMuxing && (
        <div className="p-3 rounded-lg bg-obsidian-canvas border border-indigo-500/40 flex flex-col gap-2">
          <div className="flex items-center justify-between text-[11px]">
            <span className="text-slate-200 font-medium truncate">
              {muxProgress?.message || t('muxProcessingDefault')}
            </span>
            <span className="font-mono text-indigo-300 shrink-0">
              {Math.round(muxProgress?.percent ?? 0)}%
            </span>
          </div>
          <div className="w-full bg-obsidian-hover rounded-full h-2 overflow-hidden">
            <div
              style={{ width: `${Math.min(100, Math.max(0, muxProgress?.percent ?? 0))}%` }}
              className="bg-indigo-500 h-full transition-all duration-300 rounded-full"
            />
          </div>
          <button
            type="button"
            onClick={handleCancelMux}
            disabled={isCancelling}
            className="self-end px-3 py-1 rounded bg-rose-950/70 hover:bg-rose-900/80 disabled:opacity-50 text-rose-200 border border-rose-800/50 text-[11px] flex items-center gap-1.5 transition-colors"
          >
            <XCircle className="w-3.5 h-3.5" />
            <span>{isCancelling ? t('muxCancelling') : t('muxCancelBtn')}</span>
          </button>
        </div>
      )}

      <button
        onClick={handleStartMux}
        disabled={isMuxing || !mediaPath}
        className="w-full py-2.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-semibold flex items-center justify-center gap-2 shadow-lg shadow-indigo-500/20 transition-all text-xs mt-1"
      >
        {isMuxing ? <Loader2 className="w-4 h-4 animate-spin" /> : <Film className="w-4 h-4" />}
        <span>{isMuxing ? t('muxProcessingFfmpeg') : t('muxStartExportBtn')}</span>
      </button>

      <FontBrowserModal
        isOpen={isFontBrowserOpen}
        onClose={() => setIsFontBrowserOpen(false)}
        currentFont={arabicFont}
        onApply={(fontId) => {
          setArabicFont(fontId);
          useSettingsStore.getState().setArabicFontName(fontId);
        }}
        sourceHeaderFonts={sourceHeaderFonts}
      />
    </div>
  );
};
