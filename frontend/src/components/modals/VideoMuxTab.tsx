import React, { useState, useEffect, useRef, useMemo } from 'react';
import { api, ApiError } from '../../services/api';
import { GpuEncoderCapabilities } from '../../core/types';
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
  Cpu,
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
  const [gpuEncoder, setGpuEncoder] = useState<string>(initialPrefs.gpuEncoder || 'auto');
  const [embedSubsetFonts, setEmbedSubsetFonts] = useState<boolean>(
    typeof initialPrefs.embedSubsetFonts === 'boolean' ? initialPrefs.embedSubsetFonts : true
  );
  const [gpuCaps, setGpuCaps] = useState<GpuEncoderCapabilities>({
    available: ['libx264'],
    recommended: 'libx264',
  });
  const [embeddedFontsCount, setEmbeddedFontsCount] = useState<number | null>(null);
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
    saveMuxPrefs({ muxType, targetContainer: activeContainer, gpuEncoder, embedSubsetFonts });
  }, [muxType, activeContainer, gpuEncoder, embedSubsetFonts]);

  useEffect(() => {
    let active = true;
    api
      .getGpuEncoders()
      .then((caps) => {
        if (!active || !caps) return;
        const available =
          Array.isArray(caps.available) && caps.available.length > 0 ? caps.available : ['libx264'];
        setGpuCaps({
          available,
          recommended: caps.recommended || available[0] || 'libx264',
        });
      })
      .catch(() => {
        if (!active) return;
        setGpuCaps({ available: ['libx264'], recommended: 'libx264' });
      });
    return () => {
      active = false;
    };
  }, []);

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
      setErrorMessage(t('muxNoVideoContainerErr'));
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
    setEmbeddedFontsCount(null);
    setErrorMessage(null);

    // Enforce safe non-colliding output filename with matching target container extension
    const stem = outputFilename.replace(/\.[^/.]+$/, '');
    const mediaName = mediaPath.split(/[\\/]/).pop() || '';
    let safeName = `${stem}.${activeContainer}`;
    if (safeName.toLowerCase() === mediaName.toLowerCase()) {
      safeName = `${stem}_subtitled.${activeContainer}`;
    }

    const resolvedGpuEncoder = muxType === 'hard' && gpuEncoder !== 'auto' ? gpuEncoder : undefined;
    const resolvedEmbedSubsetFonts = muxType === 'soft' && activeContainer === 'mkv' ? embedSubsetFonts : undefined;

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
        gpuEncoder: resolvedGpuEncoder,
        embedSubsetFonts: resolvedEmbedSubsetFonts,
      });
      syncLegacySourceDir(res.directory, res.source_dir);
      setEmbeddedFontsCount(typeof res.embedded_fonts === 'number' ? res.embedded_fonts : null);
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
              gpuEncoder: resolvedGpuEncoder,
              embedSubsetFonts: resolvedEmbedSubsetFonts,
            });
            syncLegacySourceDir(retryRes.directory, retryRes.source_dir);
            setEmbeddedFontsCount(typeof retryRes.embedded_fonts === 'number' ? retryRes.embedded_fonts : null);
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
          <button onClick={() => setErrorMessage(null)} className="text-rose-400 hover:text-rose-100">✕</button>
        </div>
      )}

      {/* FFmpeg Output Method */}
      <div>
        <label className="text-[11px] text-studio-secondary mb-1 block">{t('muxOutputMethodLabel')}</label>
        <div className="grid grid-cols-2 gap-2">
          <button
            onClick={() => setMuxType('soft')}
            className={`p-3 rounded border text-start flex flex-col gap-1 transition-all ${
              muxType === 'soft'
                ? 'bg-accent-indigo/15 border-accent-indigo text-studio-primary'
                : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:border-studio-border'
            }`}
          >
            <span className="font-semibold text-xs text-studio-primary">{t('muxSoftTitle')}</span>
            <span className="text-[10px] text-studio-muted">
              {t('muxSoftDesc')}
            </span>
          </button>

          <button
            onClick={() => setMuxType('hard')}
            className={`p-3 rounded border text-start flex flex-col gap-1 transition-all ${
              muxType === 'hard'
                ? 'bg-accent-indigo/15 border-accent-indigo text-studio-primary'
                : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:border-studio-border'
            }`}
          >
            <span className="font-semibold text-xs text-studio-primary">{t('muxHardTitle')}</span>
            <span className="text-[10px] text-studio-muted">
              {t('muxHardDesc')}
            </span>
          </button>
        </div>
      </div>

      {/* Container Format */}
      <div>
        <label className="text-[11px] text-studio-secondary mb-1 block">{t('muxContainerFormatLabel')}</label>
        <select
          value={activeContainer}
          onChange={(e) => {
            setLocalContainer(e.target.value);
            onContainerChange?.(e.target.value);
          }}
          className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary outline-none"
        >
          <option value="mkv">{t('muxContainerMkvOption')}</option>
          <option value="mp4">{t('muxContainerMp4Option')}</option>
        </select>
      </div>

      {/* GPU Hardware Encoder Selector (Hardsub only) */}
      {muxType === 'hard' && (
        <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <label htmlFor="mux-gpu-encoder" className="text-[11px] font-medium text-studio-secondary flex items-center gap-1.5">
              <Cpu className="w-3.5 h-3.5 text-indigo-400" />
              <span>{t('muxGpuEncoderLabel')}</span>
            </label>
            <span className="px-1.5 py-0.5 rounded bg-indigo-950/70 border border-indigo-500/40 text-accent-indigo text-[10px] font-mono ltr-isolated">
              {gpuCaps.recommended}
            </span>
          </div>
          <select
            id="mux-gpu-encoder"
            value={gpuEncoder}
            onChange={(e) => setGpuEncoder(e.target.value)}
            disabled={isMuxing}
            className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1.5 text-studio-primary text-xs outline-none ltr-isolated"
          >
            <option value="auto">
              {t('muxEncoderAuto')} — {gpuCaps.recommended}
            </option>
            {gpuCaps.available.map((enc) => (
              <option key={enc} value={enc}>
                {enc}
                {enc === gpuCaps.recommended ? ` (${t('muxEncoderAuto')})` : ''}
              </option>
            ))}
          </select>
          <p className="text-[10px] text-studio-muted">{t('muxEncoderCpuFallback')}</p>
        </div>
      )}

      {/* Embed & Subset ASS Fonts Toggle (Soft MKV only) */}
      {muxType === 'soft' && activeContainer === 'mkv' && (
        <label className="bg-obsidian-canvas px-3 py-2.5 rounded-md border border-obsidian-border flex items-start gap-2.5 cursor-pointer">
          <input
            type="checkbox"
            checked={embedSubsetFonts}
            onChange={(e) => setEmbedSubsetFonts(e.target.checked)}
            disabled={isMuxing}
            className="mt-0.5 rounded border-obsidian-border bg-obsidian-hover accent-indigo-500 cursor-pointer"
          />
          <div className="flex flex-col gap-0.5 min-w-0">
            <span className="text-xs font-medium text-studio-primary">{t('muxEmbedFontsLabel')}</span>
            <span className="text-[10px] text-studio-muted">{t('muxEmbedFontsHint')}</span>
          </div>
        </label>
      )}

      {/* Subtitle Font for Video Mux/Burn */}
      <div className="flex items-center justify-between gap-2 bg-obsidian-canvas px-3 py-2 rounded-md border border-obsidian-border">
        <div className="flex flex-col min-w-0">
          <span className="text-[10px] text-studio-secondary">{t('muxFontLabel')}</span>
          <span className="text-xs font-semibold text-studio-primary truncate">
            {getArabicFontLabel(arabicFont)}
          </span>
        </div>
        <button
          type="button"
          onClick={() => setIsFontBrowserOpen(true)}
          className="px-2.5 py-1.5 rounded bg-indigo-950/70 hover:bg-indigo-900/80 border border-indigo-500/40 text-accent-indigo text-[10px] font-semibold flex items-center gap-1 shrink-0 transition-colors"
        >
          <Type className="w-3.5 h-3.5" />
          <span>{t('muxFontBrowserBtn')}</span>
        </button>
      </div>

      {muxSuccessPath && (
        <div className="p-2.5 rounded bg-emerald-950/60 border border-emerald-800/40 text-emerald-300 text-[11px] flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5 min-w-0">
            <Check className="w-4 h-4 text-emerald-400 shrink-0" />
            <span className="truncate">
              {t('exportSavedToPrefix')}{' '}
              <span dir="ltr" className="ltr-isolated">
                {muxSuccessPath}
              </span>
            </span>
            {embeddedFontsCount !== null && embeddedFontsCount > 0 && (
              <span className="px-1.5 py-0.5 rounded bg-emerald-900/70 border border-emerald-700/50 text-status-success text-[10px] shrink-0">
                {t('muxFontsEmbeddedBadge', { count: embeddedFontsCount })}
              </span>
            )}
          </div>
          <button
            onClick={() => handleOpenFolder(muxSuccessPath)}
            className="px-2 py-0.5 rounded bg-emerald-900/80 hover:bg-emerald-800 text-white text-[10px] shrink-0 flex items-center gap-1"
          >
            <ExternalLink className="w-3 h-3" />
            <span>{t('exportOpenFolderBtn')}</span>
          </button>
        </div>
      )}

      {isMuxing && (
        <div className="p-3 rounded-lg bg-obsidian-canvas border border-indigo-500/40 flex flex-col gap-2">
          <div className="flex items-center justify-between text-[11px]">
            <span className="text-studio-primary font-medium truncate">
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
            className="self-end px-3 py-1 rounded bg-rose-950/70 hover:bg-rose-900/80 disabled:opacity-50 text-status-danger border border-rose-800/50 text-[11px] flex items-center gap-1.5 transition-colors"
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
