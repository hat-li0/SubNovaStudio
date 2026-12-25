import React, { Suspense, useRef, useEffect, useState, useMemo, useCallback } from 'react';
import {
  usePlayerStore,
  isSandboxStyleCustomized,
  SubtitleOverlayMode,
  SubtitleSandboxStyle,
} from '../../store/playerStore';
import { useProjectStore } from '../../store/projectStore';
import { useHistoryStore } from '../../store/historyStore';
import { useToastStore } from '../../store/toastStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { SubtitleCue } from '../../core/types';
import {
  Play,
  Pause,
  Volume2,
  VolumeX,
  Maximize2,
  EyeOff,
  FastForward,
  Type,
  SlidersHorizontal,
  Sparkles,
  Crosshair,
  AlertTriangle,
  RotateCcw,
  Download,
  FolderOpen,
  Cpu,
} from 'lucide-react';
import { api } from '../../services/api';
import {
  isTauriRuntime,
  mpvStatus,
  mpvInstall,
  mpvBrowseDll,
  mpvLoad,
  mpvSetBounds,
  mpvSetVisible,
  mpvCommandPlayPause,
  mpvSeek,
  mpvSetRate,
  mpvSetVolume,
  mpvSyncAss,
  mpvUnload,
  onMpvState,
  onMpvInstallProgress,
  onMpvVideoClick,
  resolveLocalMediaPath,
  type MpvStatusPayload,
} from '../../core/mpvBridge';
import {
  parseSubtitleLayout,
  getAlignmentPlacement,
  extractAssStyleFonts,
  listAssHeaderFonts,
} from '../../core/subtitleLayout';
import {
  DEFAULT_ARABIC_FONT,
  ensureAllArabicFontsLoaded,
  ensureArabicFontLoaded,
  getArabicFontCssFamily,
  getArabicFontLabel,
  isSourceDefaultFont,
} from '../../core/arabicFonts';
import { SubtitleStyleSandboxPopover } from './SubtitleStyleSandboxPopover';

const FontBrowserModal = React.lazy(() =>
  import('../modals/FontBrowserModal').then((m) => ({ default: m.FontBrowserModal }))
);
const AssCanvasOverlay = React.lazy(() =>
  import('./AssCanvasOverlay').then((m) => ({ default: m.AssCanvasOverlay }))
);

const VECTOR_DRAWING_TAG_RE =
  /\{[^}]*(?:\\p[1-9]|\\fn(?:Webdings|Wingdings\s*\d*|Marlett|Symbol)\b)[^}]*\}/i;

interface CueTimeIndex {
  sorted: SubtitleCue[];
  prefixMaxEnd: number[];
}

function buildCueTimeIndex(cues: SubtitleCue[]): CueTimeIndex {
  let isSorted = true;
  for (let i = 1; i < cues.length; i++) {
    if (cues[i].start_ms < cues[i - 1].start_ms) {
      isSorted = false;
      break;
    }
  }
  const sorted = isSorted ? cues : [...cues].sort((a, b) => a.start_ms - b.start_ms);
  const prefixMaxEnd = new Array<number>(sorted.length);
  let maxEnd = -Infinity;
  for (let i = 0; i < sorted.length; i++) {
    if (sorted[i].end_ms > maxEnd) {
      maxEnd = sorted[i].end_ms;
    }
    prefixMaxEnd[i] = maxEnd;
  }
  return { sorted, prefixMaxEnd };
}

function findActiveCuesAtTime(index: CueTimeIndex, timeMs: number): SubtitleCue[] {
  const { sorted, prefixMaxEnd } = index;
  if (sorted.length === 0) return [];

  let lo = 0;
  let hi = sorted.length - 1;
  let rightmost = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    if (sorted[mid].start_ms <= timeMs) {
      rightmost = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }

  if (rightmost < 0) return [];

  const matches: SubtitleCue[] = [];
  for (let i = rightmost; i >= 0 && prefixMaxEnd[i] >= timeMs; i--) {
    const cue = sorted[i];
    if (cue.end_ms >= timeMs) {
      if (VECTOR_DRAWING_TAG_RE.test(cue.text || '')) {
        continue;
      }
      matches.push(cue);
      if (matches.length >= 12) break;
    }
  }
  matches.reverse();
  return matches;
}

function formatPlayerTime(ms: number): string {
  if (isNaN(ms) || ms < 0 || !isFinite(ms)) return '00:00';
  const totalSeconds = Math.floor(ms / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) {
    return `${hours}:${minutes.toString().padStart(2, '0')}:${seconds.toString().padStart(2, '0')}`;
  }
  return `${minutes.toString().padStart(2, '0')}:${seconds.toString().padStart(2, '0')}`;
}

const PlayerTimeDisplay = React.memo<{ durationMs: number }>(({ durationMs }) => {
  const currentTimeMs = usePlayerStore((s) => s.currentTimeMs);
  return (
    <div className="font-mono text-[11px] text-slate-400 ltr-isolated tabular-nums">
      <span className="text-slate-200">{formatPlayerTime(currentTimeMs)}</span>
      {' / '}
      <span>{formatPlayerTime(durationMs)}</span>
    </div>
  );
});
PlayerTimeDisplay.displayName = 'PlayerTimeDisplay';

interface SubtitleOverlayLayerProps {
  overlayMode: SubtitleOverlayMode;
  arabicFont: string;
  sandboxStyle: SubtitleSandboxStyle;
  previewScale: number;
  assStyleFonts: Record<string, string>;
  videoRef: React.RefObject<HTMLVideoElement>;
  hideVisuals?: boolean;
}

const SubtitleOverlayLayer = React.memo<SubtitleOverlayLayerProps>(
  ({ overlayMode, arabicFont, sandboxStyle, previewScale, assStyleFonts, videoRef, hideVisuals }) => {
    const currentTimeMs = usePlayerStore((s) => s.currentTimeMs);
    const isPlaying = usePlayerStore((s) => s.isPlaying);
    const cues = useProjectStore((s) => s.cues);
    const setActiveCueId = useProjectStore((s) => s.setActiveCueId);

    const cueIndex = useMemo(() => buildCueTimeIndex(cues), [cues]);
    const activeCues = useMemo(
      () => findActiveCuesAtTime(cueIndex, currentTimeMs),
      [cueIndex, currentTimeMs]
    );

    // Keep activeCueId synced in store for auto-scrolling grid
    useEffect(() => {
      if (isPlaying && activeCues.length > 0) {
        const nextId = activeCues[0].id;
        if (useProjectStore.getState().activeCueId !== nextId) {
          setActiveCueId(nextId);
        }
      }
    }, [isPlaying, activeCues, setActiveCueId]);

    if (hideVisuals || overlayMode === 'off' || activeCues.length === 0) {
      return null;
    }

    const baseFontPx = Math.max(12, Math.round(sandboxStyle.exportFontSize * previewScale));
    const outlinePx =
      sandboxStyle.outlineWidth > 0
        ? +(sandboxStyle.outlineWidth * 2 * previewScale).toFixed(2)
        : 0;
    const shadowPx =
      sandboxStyle.shadowDepth > 0
        ? +(sandboxStyle.shadowDepth * 1.5 * previewScale).toFixed(2)
        : 0;
    const marginVPx = Math.round(sandboxStyle.marginV * previewScale);
    const strokeValue =
      outlinePx > 0 ? `${outlinePx}px ${sandboxStyle.outlineColor}` : '0px transparent';
    const shadowValue =
      shadowPx > 0
        ? `0px ${shadowPx}px ${Math.max(2, +(shadowPx * 2).toFixed(1))}px rgba(0, 0, 0, 0.92)`
        : 'none';

    const dims = videoRef.current
      ? { width: videoRef.current.videoWidth, height: videoRef.current.videoHeight }
      : undefined;

    return (
      <>
        {activeCues.map((cue) => {
          const arabicRaw = cue.translated_text.trim();
          const sourceRaw = cue.text.trim();

          const arabicLayout = arabicRaw ? parseSubtitleLayout(arabicRaw, cue.style, dims) : null;
          const sourceLayout = sourceRaw ? parseSubtitleLayout(sourceRaw, cue.style, dims) : null;

          const primaryLayout =
            overlayMode === 'source'
              ? sourceLayout
              : overlayMode === 'arabic'
                ? arabicLayout?.cleanText
                  ? arabicLayout
                  : sourceLayout
                : arabicLayout?.cleanText
                  ? arabicLayout
                  : sourceLayout;

          if (!primaryLayout || !primaryLayout.cleanText) return null;

          const hasArabic = Boolean(arabicLayout && arabicLayout.cleanText);
          const hasSource = Boolean(sourceLayout && sourceLayout.cleanText);

          const showArabicLine =
            overlayMode === 'arabic'
              ? hasArabic
              : overlayMode === 'bilingual'
                ? hasArabic
                : false;
          const showSourceLine =
            overlayMode === 'source'
              ? hasSource
              : overlayMode === 'bilingual'
                ? hasSource
                : overlayMode === 'arabic'
                  ? !hasArabic && hasSource
                  : false;

          if (!showArabicLine && !showSourceLine) return null;

          const placement = getAlignmentPlacement(primaryLayout.alignment);
          const scaledFontSize = Math.max(
            11,
            Math.round(baseFontPx * primaryLayout.fontSizeMultiplier)
          );
          const secondaryFontSize = Math.max(10, Math.round(scaledFontSize * 0.76));

          const isAbsolutePos = Boolean(primaryLayout.position);
          const positionStyle: React.CSSProperties = isAbsolutePos
            ? {
                position: 'absolute',
                left: `${primaryLayout.position!.x}%`,
                top: `${primaryLayout.position!.y}%`,
                transform: 'translate(-50%, -50%)',
                zIndex: 25,
              }
            : primaryLayout.alignment <= 3
              ? { bottom: `${marginVPx}px` }
              : primaryLayout.alignment >= 7
                ? { top: `${marginVPx}px` }
                : {};

          const sourceCueFont =
            primaryLayout.inlineFont ||
            assStyleFonts[(cue.style || 'Default').toLowerCase()] ||
            assStyleFonts['default'] ||
            DEFAULT_ARABIC_FONT;
          const arabicFontFamily = isSourceDefaultFont(arabicFont)
            ? getArabicFontCssFamily(arabicFont, sourceCueFont)
            : getArabicFontCssFamily(arabicFont);

          const boxClasses = primaryLayout.isSignOrTitle
            ? 'bg-black/70 border border-amber-400/50 text-amber-200 shadow-md px-3.5 py-1.5 rounded-md'
            : sandboxStyle.opaqueBox
              ? 'bg-black/75 px-3.5 py-1.5 rounded-md'
              : 'bg-transparent px-2 py-0.5';

          const sharedTextStyle: React.CSSProperties = {
            paintOrder: 'stroke fill',
            WebkitTextStroke: strokeValue,
            textShadow: shadowValue,
            textRendering: 'optimizeLegibility',
            lineHeight: 1.4,
          };

          return (
            <div
              key={cue.id}
              className={`absolute pointer-events-none z-20 flex flex-col max-w-[92%] ${
                isAbsolutePos ? '' : placement.wrapperClass
              }`}
              style={positionStyle}
            >
              <div
                className={`flex flex-col gap-0.5 ${placement.textAlignClass} ${boxClasses}`}
                style={{ unicodeBidi: 'isolate' }}
              >
                {showArabicLine && arabicLayout && (
                  <div
                    dir="rtl"
                    style={{
                      ...sharedTextStyle,
                      unicodeBidi: 'plaintext',
                      fontFamily: arabicFontFamily,
                      fontSize: `${scaledFontSize}px`,
                      color: arabicLayout.customColor || '#FFFFFF',
                      fontStyle: arabicLayout.isItalic ? 'italic' : 'normal',
                      fontWeight: arabicLayout.isBold ? 800 : 700,
                    }}
                  >
                    {arabicLayout.lines.map((line, idx) => (
                      <React.Fragment key={`ar-${idx}`}>
                        {idx > 0 && <br />}
                        {line}
                      </React.Fragment>
                    ))}
                  </div>
                )}
                {showSourceLine && sourceLayout && (
                  <div
                    dir="ltr"
                    style={{
                      ...sharedTextStyle,
                      unicodeBidi: 'isolate',
                      fontFamily: 'inherit',
                      fontSize: `${showArabicLine ? secondaryFontSize : scaledFontSize}px`,
                      color: showArabicLine
                        ? '#E2E8F0'
                        : sourceLayout.customColor || '#FFFFFF',
                      fontStyle: sourceLayout.isItalic ? 'italic' : 'normal',
                      fontWeight: showArabicLine ? 600 : sourceLayout.isBold ? 800 : 700,
                    }}
                  >
                    {sourceLayout.lines.map((line, idx) => (
                      <React.Fragment key={`src-${idx}`}>
                        {idx > 0 && <br />}
                        {line}
                      </React.Fragment>
                    ))}
                  </div>
                )}
              </div>
            </div>
          );
        })}
      </>
    );
  }
);
SubtitleOverlayLayer.displayName = 'SubtitleOverlayLayer';

interface VideoSurfaceProps {
  videoSrc: string;
  onTimeUpdate: () => void;
  onLoadedMetadata: () => void;
  onEnded: () => void;
  onClick: () => void;
  onMediaError: () => void;
  onClearError: () => void;
  videoRef: React.RefObject<HTMLVideoElement>;
  reloadKey: number;
}

const VideoSurface = React.memo<VideoSurfaceProps>(
  ({
    videoSrc,
    onTimeUpdate,
    onLoadedMetadata,
    onEnded,
    onClick,
    onMediaError,
    onClearError,
    videoRef,
    reloadKey,
  }) => {
    const lastReloadKeyRef = useRef(reloadKey);

    useEffect(() => {
      if (lastReloadKeyRef.current !== reloadKey) {
        lastReloadKeyRef.current = reloadKey;
        videoRef.current?.load();
      }
    }, [reloadKey, videoRef]);

    const handleLoadedMetadata = useCallback(() => {
      const el = videoRef.current;
      if (el && el.videoWidth === 0) {
        onMediaError();
      } else if (el && el.videoWidth > 0) {
        onClearError();
      }
      onLoadedMetadata();
    }, [videoRef, onLoadedMetadata, onMediaError, onClearError]);

    const handleClearIfHasVideo = useCallback(() => {
      const el = videoRef.current;
      if (el && el.videoWidth > 0) {
        onClearError();
      }
    }, [videoRef, onClearError]);

    return (
      <video
        ref={videoRef}
        src={videoSrc}
        preload="auto"
        onTimeUpdate={onTimeUpdate}
        onLoadedMetadata={handleLoadedMetadata}
        onLoadedData={handleClearIfHasVideo}
        onCanPlay={handleClearIfHasVideo}
        onError={onMediaError}
        onEnded={onEnded}
        onClick={onClick}
        className="w-full h-full object-contain cursor-pointer"
      />
    );
  }
);
VideoSurface.displayName = 'VideoSurface';

export const VideoPlayer: React.FC = () => {
  const videoRef = useRef<HTMLVideoElement>(null);
  const videoContainerRef = useRef<HTMLDivElement>(null);
  const setCurrentTimeMs = usePlayerStore((s) => s.setCurrentTimeMs);
  const durationMs = usePlayerStore((s) => s.durationMs);
  const setDurationMs = usePlayerStore((s) => s.setDurationMs);
  const isPlaying = usePlayerStore((s) => s.isPlaying);
  const setIsPlaying = usePlayerStore((s) => s.setIsPlaying);
  const videoSrc = usePlayerStore((s) => s.videoSrc);
  const playbackRate = usePlayerStore((s) => s.playbackRate);
  const setPlaybackRate = usePlayerStore((s) => s.setPlaybackRate);
  const overlayMode = usePlayerStore((s) => s.overlayMode);
  const setOverlayMode = usePlayerStore((s) => s.setOverlayMode);
  const arabicFont = usePlayerStore((s) => s.arabicFont);
  const setArabicFont = usePlayerStore((s) => s.setArabicFont);
  const sandboxStyle = usePlayerStore((s) => s.sandboxStyle);
  const updateSandboxStyle = usePlayerStore((s) => s.updateSandboxStyle);
  const volume = usePlayerStore((s) => s.volume);
  const setVolume = usePlayerStore((s) => s.setVolume);
  const visualAssEditMode = usePlayerStore((s) => s.visualAssEditMode);
  const toggleVisualAssEditMode = usePlayerStore((s) => s.toggleVisualAssEditMode);
  const visualTimeMs = usePlayerStore((s) => (s.visualAssEditMode ? s.currentTimeMs : -1));

  const currentProject = useProjectStore((s) => s.currentProject);
  const cues = useProjectStore((s) => s.cues);
  const activeCueId = useProjectStore((s) => s.activeCueId);
  const isTranslating = useProjectStore((s) => s.activeJob?.status === 'running');
  const t = useI18nStore((s) => s.t);
  const isTauri = useMemo(() => isTauriRuntime(), []);
  const [useHtml5Fallback, setUseHtml5Fallback] = useState(false);
  const [mpvInfo, setMpvInfo] = useState<MpvStatusPayload>({
    available: false,
    dllPath: null,
    initialized: false,
    installing: false,
    installProgress: 0,
    error: null,
  });
  const [mpvInstallError, setMpvInstallError] = useState<string | null>(null);
  const [mpvError, setMpvError] = useState<string | null>(null);
  const [hasBlockingOverlay, setHasBlockingOverlay] = useState(false);
  const [isMuted, setIsMuted] = useState(false);
  const [isFontBrowserOpen, setIsFontBrowserOpen] = useState(false);
  const [isSandboxOpen, setIsSandboxOpen] = useState(false);
  const [containerHeight, setContainerHeight] = useState(540);
  const [liveAssEnabled, setLiveAssEnabled] = useState(true);
  const [liveAssReady, setLiveAssReady] = useState(false);
  const [liveAssFallback, setLiveAssFallback] = useState(false);
  const [mediaError, setMediaError] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  const isInternalUpdateRef = useRef(false);
  const isMpvTimeUpdateRef = useRef(false);
  const isMpvPlayStateUpdateRef = useRef(false);
  const playPauseGuardUntilRef = useRef(0);
  const mpvErrorRef = useRef<string | null>(null);
  mpvErrorRef.current = mpvError;
  const lastMpvPositionMsRef = useRef(0);
  const lastMpvAssRef = useRef<string | null>(null);
  const mpvAssTimerRef = useRef<number | null>(null);
  const mpvAssInFlightRef = useRef(false);
  const mpvAssPendingRef = useRef(false);
  const lastMpvAssPushRef = useRef(0);
  const wasMpvTranslatingRef = useRef(false);
  const pendingResumeTimeRef = useRef<number | null>(null);

  const localMediaPath = useMemo(
    () => resolveLocalMediaPath(currentProject?.media_path, videoSrc),
    [currentProject?.media_path, videoSrc]
  );

  const nativeMpvActive =
    isTauri && !useHtml5Fallback && mpvInfo.available && Boolean(localMediaPath);

  const showMpvMissingCard =
    isTauri && Boolean(videoSrc || localMediaPath) && !mpvInfo.available && !useHtml5Fallback;

  const nativeMpvActiveRef = useRef(nativeMpvActive);
  nativeMpvActiveRef.current = nativeMpvActive;

  const isAnyBlockingOverlay = hasBlockingOverlay || isFontBrowserOpen || isSandboxOpen;
  const isAnyBlockingOverlayRef = useRef(isAnyBlockingOverlay);
  isAnyBlockingOverlayRef.current = isAnyBlockingOverlay;

  useEffect(() => {
    setMediaError(false);
    setMpvError(null);
    pendingResumeTimeRef.current = null;
  }, [videoSrc]);

  useEffect(() => {
    setLiveAssFallback(false);
    setLiveAssReady(false);
  }, [currentProject?.id, videoSrc]);

  const useLiveAss =
    !nativeMpvActive &&
    liveAssEnabled &&
    !liveAssFallback &&
    overlayMode !== 'off' &&
    Boolean(videoSrc) &&
    Boolean(currentProject?.id);

  useEffect(() => {
    if (!useLiveAss) {
      setLiveAssReady(false);
    }
  }, [useLiveAss]);

  // Query libmpv availability and subscribe to native events inside Tauri
  useEffect(() => {
    if (!isTauri) return;
    let disposed = false;
    let unlistenProgress: (() => void) | null = null;
    let unlistenState: (() => void) | null = null;

    mpvStatus()
      .then((status) => {
        if (!disposed) {
          setMpvInfo(status);
          setMpvInstallError(status.error);
        }
      })
      .catch(() => {});

    onMpvInstallProgress((ev) => {
      if (disposed) return;
      setMpvInfo((prev) => ({
        ...prev,
        installing: ev.installing,
        installProgress: ev.progress,
        error: ev.error,
      }));
      if (ev.error) {
        setMpvInstallError(ev.error);
      } else if (!ev.installing) {
        setMpvInstallError(null);
        mpvStatus()
          .then((status) => {
            if (!disposed) setMpvInfo(status);
          })
          .catch(() => {});
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenProgress = fn;
      })
      .catch(() => {});

    onMpvState((ev) => {
      if (disposed || !nativeMpvActiveRef.current) return;
      const nextErr = ev.error || null;
      if (nextErr !== mpvErrorRef.current) {
        setMpvError(nextErr);
      }
      const ps = usePlayerStore.getState();
      if (ev.durationMs > 0 && Math.abs(ev.durationMs - ps.durationMs) > 250) {
        ps.setDurationMs(Math.round(ev.durationMs));
      }
      if (Number.isFinite(ev.positionMs)) {
        const nextMs = Math.max(0, Math.round(ev.positionMs));
        lastMpvPositionMsRef.current = nextMs;
        if (Math.abs(nextMs - ps.currentTimeMs) >= 16) {
          isMpvTimeUpdateRef.current = true;
          ps.setCurrentTimeMs(nextMs);
        }
      }
      if (ev.ended) {
        if (ps.isPlaying) {
          isMpvPlayStateUpdateRef.current = true;
          ps.setIsPlaying(false);
        }
      } else if (
        Date.now() >= playPauseGuardUntilRef.current &&
        ev.playing !== ps.isPlaying
      ) {
        isMpvPlayStateUpdateRef.current = true;
        ps.setIsPlaying(ev.playing);
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenState = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlistenProgress?.();
      unlistenState?.();
    };
  }, [isTauri]);

  // Subscribe to native libmpv video surface clicks
  useEffect(() => {
    if (!isTauri || !nativeMpvActive) return;
    let disposed = false;
    let unlistenClick: (() => void) | null = null;

    onMpvVideoClick(() => {
      if (disposed) return;
      const ps = usePlayerStore.getState();
      if (!ps.visualAssEditMode) {
        ps.setIsPlaying(!ps.isPlaying);
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenClick = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlistenClick?.();
    };
  }, [isTauri, nativeMpvActive]);

  // Detect blocking modals / overlays so native child HWND auto-hides cleanly
  useEffect(() => {
    if (!isTauri) return;

    const checkOverlays = () => {
      const candidates = document.querySelectorAll(
        '.fixed.inset-0, [role="dialog"], [aria-modal="true"]'
      );
      let found = false;
      for (let i = 0; i < candidates.length; i++) {
        const el = candidates[i] as HTMLElement;
        const rect = el.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) continue;
        const style = window.getComputedStyle(el);
        if (style.display !== 'none' && style.visibility !== 'hidden') {
          found = true;
          break;
        }
      }
      setHasBlockingOverlay(found);
    };

    checkOverlays();
    const observer = new MutationObserver(checkOverlays);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['class', 'style', 'open', 'aria-modal', 'role'],
    });

    return () => {
      observer.disconnect();
    };
  }, [isTauri]);

  // Load/unload local file in native libmpv
  useEffect(() => {
    if (!isTauri || !nativeMpvActive || !localMediaPath) {
      return;
    }

    let cancelled = false;
    lastMpvAssRef.current = null;
    setMpvError(null);
    setMediaError(false);
    playPauseGuardUntilRef.current = Date.now() + 180;
    setIsPlaying(false);
    mpvLoad(localMediaPath)
      .then(() => {
        if (cancelled) return;
        const ps = usePlayerStore.getState();
        playPauseGuardUntilRef.current = Date.now() + 180;
        mpvCommandPlayPause(false).catch(() => {});
        mpvSetRate(ps.playbackRate).catch(() => {});
        mpvSetVolume(ps.volume, ps.volume === 0).catch(() => {});
      })
      .catch((err) => {
        if (!cancelled) {
          console.warn('[VideoPlayer] mpvLoad failed:', err);
          setMpvError(err instanceof Error ? err.message : String(err));
          setMediaError(true);
        }
      });

    return () => {
      cancelled = true;
      lastMpvAssRef.current = null;
      mpvUnload().catch(() => {});
    };
  }, [isTauri, nativeMpvActive, localMediaPath, setIsPlaying]);

  // Native child HWND physical pixel bounds & overlay auto-hide sync coalesced in rAF
  useEffect(() => {
    if (!isTauri) return;

    if (!nativeMpvActive || isAnyBlockingOverlay || Boolean(mpvError)) {
      mpvSetVisible(false).catch(() => {});
      return;
    }

    const viewportEl = videoContainerRef.current;
    if (!viewportEl) {
      mpvSetVisible(false).catch(() => {});
      return;
    }

    let rafId: number | null = null;
    let lastKey = '';

    const hideViewport = () => {
      if (lastKey !== 'hidden') {
        lastKey = 'hidden';
        mpvSetVisible(false).catch(() => {});
      }
    };

    const syncBounds = () => {
      rafId = null;
      if (
        document.hidden ||
        !nativeMpvActiveRef.current ||
        isAnyBlockingOverlayRef.current ||
        Boolean(mpvErrorRef.current)
      ) {
        hideViewport();
        return;
      }
      const rect = viewportEl.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      const x = Math.round(rect.left * dpr);
      const y = Math.round(rect.top * dpr);
      const width = Math.round(rect.width * dpr);
      const height = Math.round(rect.height * dpr);

      if (width <= 0 || height <= 0) {
        hideViewport();
        return;
      }

      const key = `${x},${y},${width},${height}`;
      if (key !== lastKey) {
        lastKey = key;
        mpvSetBounds(x, y, width, height).catch(() => {});
        mpvSetVisible(true).catch(() => {});
      }
    };

    const scheduleSync = () => {
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(syncBounds);
    };

    scheduleSync();
    window.addEventListener('resize', scheduleSync);
    window.addEventListener('scroll', scheduleSync, true);
    document.addEventListener('visibilitychange', scheduleSync);

    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(scheduleSync);
      observer.observe(viewportEl);
    }

    return () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      window.removeEventListener('resize', scheduleSync);
      window.removeEventListener('scroll', scheduleSync, true);
      document.removeEventListener('visibilitychange', scheduleSync);
      observer?.disconnect();
      mpvSetVisible(false).catch(() => {});
    };
  }, [isTauri, nativeMpvActive, isAnyBlockingOverlay, mpvError]);

  // Compact signature for live ASS sync to native libmpv
  const mpvCuesSignature = useMemo(() => {
    if (!nativeMpvActive) return '';
    let h = cues.length;
    for (let i = 0; i < cues.length; i++) {
      const c = cues[i];
      h = ((h << 5) - h + c.id + c.start_ms + c.end_ms) | 0;
      const s = c.text || '';
      const tText = c.translated_text || '';
      h = ((h << 5) - h + s.length + tText.length) | 0;
      const sLim = Math.min(s.length, 32);
      for (let j = 0; j < sLim; j++) h = ((h << 5) - h + s.charCodeAt(j)) | 0;
      const tLim = Math.min(tText.length, 32);
      for (let j = 0; j < tLim; j++) h = ((h << 5) - h + tText.charCodeAt(j)) | 0;
    }
    return `${cues.length}:${h}`;
  }, [nativeMpvActive, cues]);

  const mpvEffectiveFont = isSourceDefaultFont(arabicFont) ? 'Cairo' : arabicFont;
  const mpvApiMode: 'translated' | 'source' | 'bilingual' =
    overlayMode === 'source'
      ? 'source'
      : overlayMode === 'bilingual'
        ? 'bilingual'
        : 'translated';

  const latestMpvAssParamsRef = useRef({
    nativeMpvActive,
    projectId: currentProject?.id ?? null,
    overlayMode,
    liveAssEnabled,
    mpvApiMode,
    mpvEffectiveFont,
    exportFontSize: sandboxStyle.exportFontSize,
  });
  latestMpvAssParamsRef.current = {
    nativeMpvActive,
    projectId: currentProject?.id ?? null,
    overlayMode,
    liveAssEnabled,
    mpvApiMode,
    mpvEffectiveFont,
    exportFontSize: sandboxStyle.exportFontSize,
  };

  const pushMpvAssTrack = useCallback(async () => {
    const p = latestMpvAssParamsRef.current;
    if (!p.nativeMpvActive) return;

    if (p.overlayMode === 'off' || !p.liveAssEnabled || !p.projectId) {
      if (lastMpvAssRef.current !== '') {
        lastMpvAssRef.current = '';
        await mpvSyncAss('').catch(() => {});
      }
      return;
    }

    if (mpvAssInFlightRef.current) {
      mpvAssPendingRef.current = true;
      return;
    }

    mpvAssInFlightRef.current = true;
    lastMpvAssPushRef.current = Date.now();
    try {
      const preview = await api.getLiveAssPreview(
        p.projectId,
        p.mpvApiMode,
        p.mpvEffectiveFont,
        p.exportFontSize
      );
      if (!latestMpvAssParamsRef.current.nativeMpvActive) return;
      if (preview.ass_content === lastMpvAssRef.current) return;
      lastMpvAssRef.current = preview.ass_content;
      await mpvSyncAss(preview.ass_content).catch(() => {});
    } catch (err) {
      console.warn('[VideoPlayer] mpvSyncAss preview failed:', err);
    } finally {
      mpvAssInFlightRef.current = false;
      if (mpvAssPendingRef.current) {
        mpvAssPendingRef.current = false;
        void pushMpvAssTrack();
      }
    }
  }, []);

  useEffect(() => {
    if (!nativeMpvActive) {
      if (mpvAssTimerRef.current !== null) {
        window.clearTimeout(mpvAssTimerRef.current);
        mpvAssTimerRef.current = null;
      }
      return;
    }

    if (overlayMode === 'off' || !liveAssEnabled || !currentProject?.id) {
      if (mpvAssTimerRef.current !== null) {
        window.clearTimeout(mpvAssTimerRef.current);
        mpvAssTimerRef.current = null;
      }
      void pushMpvAssTrack();
      return;
    }

    if (isTranslating) {
      if (mpvAssTimerRef.current !== null) return;
      const elapsed = Date.now() - lastMpvAssPushRef.current;
      const delay = Math.max(0, 2000 - elapsed);
      mpvAssTimerRef.current = window.setTimeout(() => {
        mpvAssTimerRef.current = null;
        void pushMpvAssTrack();
      }, delay);
      return;
    }

    if (mpvAssTimerRef.current !== null) {
      window.clearTimeout(mpvAssTimerRef.current);
      mpvAssTimerRef.current = null;
    }
    mpvAssTimerRef.current = window.setTimeout(() => {
      mpvAssTimerRef.current = null;
      void pushMpvAssTrack();
    }, 180);
  }, [
    nativeMpvActive,
    currentProject?.id,
    overlayMode,
    liveAssEnabled,
    mpvApiMode,
    mpvEffectiveFont,
    sandboxStyle.exportFontSize,
    mpvCuesSignature,
    isTranslating,
    pushMpvAssTrack,
  ]);

  // Trailing ASS refresh when translation finishes
  useEffect(() => {
    const wasTranslating = wasMpvTranslatingRef.current;
    wasMpvTranslatingRef.current = isTranslating;
    if (nativeMpvActive && wasTranslating && !isTranslating) {
      if (mpvAssTimerRef.current !== null) {
        window.clearTimeout(mpvAssTimerRef.current);
        mpvAssTimerRef.current = null;
      }
      void pushMpvAssTrack();
    }
  }, [nativeMpvActive, isTranslating, pushMpvAssTrack]);

  // Clear timer on unmount
  useEffect(() => {
    return () => {
      if (mpvAssTimerRef.current !== null) {
        window.clearTimeout(mpvAssTimerRef.current);
        mpvAssTimerRef.current = null;
      }
    };
  }, []);

  const handleMpvInstall = useCallback(async () => {
    setMpvInstallError(null);
    setMpvInfo((prev) => ({ ...prev, installing: true, installProgress: 0, error: null }));
    try {
      const status = await mpvInstall();
      setMpvInfo(status);
      if (status.error) setMpvInstallError(status.error);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setMpvInstallError(msg);
      setMpvInfo((prev) => ({ ...prev, installing: false, error: msg }));
    }
  }, []);

  const handleMpvBrowseDll = useCallback(async () => {
    setMpvInstallError(null);
    try {
      const status = await mpvBrowseDll();
      setMpvInfo(status);
      if (status.error) setMpvInstallError(status.error);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setMpvInstallError(msg);
    }
  }, []);

  const isCustomized = isSandboxStyleCustomized(sandboxStyle);
  const previewScale = Math.max(0.28, Math.min(1.5, containerHeight / 1080));

  useEffect(() => {
    ensureArabicFontLoaded(arabicFont);
  }, [arabicFont]);

  useEffect(() => {
    if (isFontBrowserOpen) {
      ensureAllArabicFontsLoaded();
    }
  }, [isFontBrowserOpen]);

  const fontBrowserPreviewText = useMemo(() => {
    if (!isFontBrowserOpen) return undefined;
    const stateCues = useProjectStore.getState().cues;
    const nowMs = usePlayerStore.getState().currentTimeMs;
    const active = findActiveCuesAtTime(buildCueTimeIndex(stateCues), nowMs);
    const first = active[0];
    if (!first) return undefined;
    return first.translated_text.trim() || first.text;
  }, [isFontBrowserOpen]);

  useEffect(() => {
    const el = videoContainerRef.current;
    if (!el) return;
    const updateHeight = () => {
      const h = el.getBoundingClientRect().height;
      if (h > 0) setContainerHeight(h);
    };
    updateHeight();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.contentRect.height > 0) {
          setContainerHeight(entry.contentRect.height);
        }
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const assStyleFonts = useMemo(
    () => extractAssStyleFonts(currentProject?.raw_ass_header),
    [currentProject?.raw_ass_header]
  );
  const sourceHeaderFonts = useMemo(
    () => listAssHeaderFonts(currentProject?.raw_ass_header),
    [currentProject?.raw_ass_header]
  );

  const cueIndex = useMemo(() => buildCueTimeIndex(cues), [cues]);

  const visualActiveCue = useMemo(() => {
    if (!visualAssEditMode || visualTimeMs < 0) return null;
    const activeAtPlayhead = findActiveCuesAtTime(cueIndex, visualTimeMs);
    if (activeAtPlayhead.length === 0) return null;
    if (activeCueId != null) {
      const preferred = activeAtPlayhead.find((c) => c.id === activeCueId);
      if (preferred) return preferred;
    }
    return activeAtPlayhead[0];
  }, [visualAssEditMode, visualTimeMs, cueIndex, activeCueId]);

  const handleCommitVisualAssText = useCallback(
    (cueId: number, updatedText: string) => {
      const currentCues = useProjectStore.getState().cues;
      useHistoryStore.getState().pushState(currentCues);
      useProjectStore
        .getState()
        .updateCue(
          cueId,
          overlayMode === 'source' ? { text: updatedText } : { translated_text: updatedText }
        );
      useToastStore.getState().addToast('success', t('visualAssCommitToast'), { durationMs: 2200 });
    },
    [overlayMode, t]
  );

  // Sync isPlaying state with native libmpv (handles Spacebar, transport button, video click)
  useEffect(() => {
    if (!nativeMpvActive) return;
    if (isMpvPlayStateUpdateRef.current) {
      isMpvPlayStateUpdateRef.current = false;
      return;
    }
    playPauseGuardUntilRef.current = Date.now() + 180;
    mpvCommandPlayPause(isPlaying).catch(() => {});
  }, [isPlaying, nativeMpvActive]);

  // Sync isPlaying state with HTML5 video element
  useEffect(() => {
    if (nativeMpvActive) return;
    if (!videoRef.current) return;
    if (isPlaying && videoRef.current.paused) {
      videoRef.current.play().catch(() => setIsPlaying(false));
    } else if (!isPlaying && !videoRef.current.paused) {
      videoRef.current.pause();
    }
  }, [isPlaying, nativeMpvActive, setIsPlaying]);

  // Handle external seek requests without feedback loop stutter (isolated via store subscription)
  useEffect(() => {
    return usePlayerStore.subscribe((state, prev) => {
      if (state.currentTimeMs === prev.currentTimeMs) return;

      if (nativeMpvActiveRef.current) {
        if (isMpvTimeUpdateRef.current) {
          isMpvTimeUpdateRef.current = false;
          return;
        }
        if (Math.abs(lastMpvPositionMsRef.current - state.currentTimeMs) > 250) {
          lastMpvPositionMsRef.current = state.currentTimeMs;
          mpvSeek(state.currentTimeMs).catch(() => {});
        }
        return;
      }

      if (!videoRef.current) return;
      if (isInternalUpdateRef.current) {
        isInternalUpdateRef.current = false;
        return;
      }
      const currentVideoMs = Math.round(videoRef.current.currentTime * 1000);
      if (Math.abs(currentVideoMs - state.currentTimeMs) > 250) {
        videoRef.current.currentTime = state.currentTimeMs / 1000;
      }
    });
  }, []);

  const handleTimeUpdate = useCallback(() => {
    if (!videoRef.current) return;
    isInternalUpdateRef.current = true;
    setCurrentTimeMs(Math.round(videoRef.current.currentTime * 1000));
  }, [setCurrentTimeMs]);

  const handleLoadedMetadata = useCallback(() => {
    const el = videoRef.current;
    if (!el) return;
    if (Number.isFinite(el.duration)) {
      setDurationMs(Math.round(el.duration * 1000));
    }
    const ps = usePlayerStore.getState();
    el.playbackRate = ps.playbackRate;
    el.volume = ps.volume;
    const resumeTime = pendingResumeTimeRef.current;
    pendingResumeTimeRef.current = null;
    if (resumeTime !== null && resumeTime > 0 && Number.isFinite(el.duration) && el.duration > 0) {
      try {
        isInternalUpdateRef.current = true;
        el.currentTime = Math.min(resumeTime, el.duration);
      } catch {}
    }
  }, [setDurationMs]);

  const handleVideoEnded = useCallback(() => {
    setIsPlaying(false);
  }, [setIsPlaying]);

  const handleVideoClick = useCallback(() => {
    const ps = usePlayerStore.getState();
    if (!ps.visualAssEditMode) {
      ps.setIsPlaying(!ps.isPlaying);
    }
  }, []);

  const handleMediaError = useCallback(() => {
    setMediaError(true);
  }, []);

  const handleClearError = useCallback(() => {
    setMediaError(false);
  }, []);

  const handleReloadVideo = useCallback(() => {
    if (nativeMpvActiveRef.current && localMediaPath) {
      setMediaError(false);
      setMpvError(null);
      playPauseGuardUntilRef.current = Date.now() + 180;
      setIsPlaying(false);
      mpvLoad(localMediaPath)
        .then(() => {
          const ps = usePlayerStore.getState();
          playPauseGuardUntilRef.current = Date.now() + 180;
          mpvCommandPlayPause(false).catch(() => {});
          mpvSetRate(ps.playbackRate).catch(() => {});
          mpvSetVolume(ps.volume, ps.volume === 0).catch(() => {});
        })
        .catch((err) => {
          setMpvError(err instanceof Error ? err.message : String(err));
          setMediaError(true);
        });
      return;
    }
    const cur = videoRef.current?.currentTime ?? 0;
    pendingResumeTimeRef.current = Number.isFinite(cur) && cur > 0 ? cur : null;
    setMediaError(false);
    setReloadKey((k) => k + 1);
  }, [localMediaPath, setIsPlaying]);

  const togglePlay = () => {
    const next = !isPlaying;
    playPauseGuardUntilRef.current = Date.now() + 180;
    setIsPlaying(next);
  };

  const toggleMute = () => {
    const nextMuted = !isMuted;
    setIsMuted(nextMuted);
    if (nativeMpvActive) {
      mpvSetVolume(volume, nextMuted).catch(() => {});
      return;
    }
    if (videoRef.current) {
      videoRef.current.muted = nextMuted;
    }
  };

  const changeRate = (rate: number) => {
    setPlaybackRate(rate);
    if (nativeMpvActive) {
      mpvSetRate(rate).catch(() => {});
      return;
    }
    if (videoRef.current) {
      videoRef.current.playbackRate = rate;
    }
  };

  const toggleFullscreen = () => {
    const target = videoContainerRef.current ?? videoRef.current?.parentElement;
    if (!target) return;
    if (document.fullscreenElement) {
      document.exitFullscreen();
    } else {
      target.requestFullscreen();
    }
  };

  const overlayModes: Array<{ id: SubtitleOverlayMode; label: string; title: string }> = [
    { id: 'arabic', label: 'AR', title: t('playerModeArabicTitle') },
    { id: 'source', label: 'SRC', title: t('playerModeSourceTitle') },
    { id: 'bilingual', label: 'BI', title: t('playerModeBilingualTitle') },
    { id: 'off', label: 'OFF', title: t('playerModeOffTitle') },
  ];

  return (
    <div
      className="relative flex flex-col h-full bg-obsidian-canvas border border-obsidian-border rounded-lg overflow-hidden select-none group"
    >
      {/* Video Container & Canvas Overlay */}
      <div
        ref={videoContainerRef}
        data-mpv-viewport=""
        className="relative flex-1 bg-black flex items-center justify-center overflow-hidden"
      >
        {nativeMpvActive ? (
          <div
            onClick={togglePlay}
            className="w-full h-full cursor-pointer bg-transparent"
            aria-label={t('playerPlayPauseTitle')}
          />
        ) : videoSrc && !showMpvMissingCard ? (
          <VideoSurface
            videoRef={videoRef}
            videoSrc={videoSrc}
            reloadKey={reloadKey}
            onTimeUpdate={handleTimeUpdate}
            onLoadedMetadata={handleLoadedMetadata}
            onEnded={handleVideoEnded}
            onClick={handleVideoClick}
            onMediaError={handleMediaError}
            onClearError={handleClearError}
          />
        ) : !showMpvMissingCard ? (
          <div className="flex flex-col items-center justify-center text-slate-600 text-sm gap-2">
            <div className="w-16 h-12 border-2 border-dashed border-slate-700 rounded-lg flex items-center justify-center">
              <Play className="w-6 h-6 stroke-1 text-slate-500" />
            </div>
            <span>{t('playerNoVideoTitle')}</span>
            <span className="text-xs text-slate-700">{t('playerNoVideoDesc')}</span>
          </div>
        ) : null}

        {/* Native libmpv Setup Card (inside Tauri when DLL is missing and fallback not chosen) */}
        {showMpvMissingCard && (
          <div className="absolute inset-0 z-30 flex items-center justify-center bg-obsidian-canvas/95 p-4 pointer-events-auto">
            <div className="flex flex-col items-center text-center gap-3 max-w-md w-full px-5 py-5 rounded-xl bg-obsidian-card border border-obsidian-border shadow-2xl">
              <div className="w-10 h-10 rounded-lg bg-indigo-500/15 border border-indigo-500/30 flex items-center justify-center">
                <Cpu className="w-5 h-5 text-indigo-400" />
              </div>
              <div className="text-sm font-semibold text-slate-100">
                {t('mpvMissingTitle')}
              </div>
              <p className="text-xs text-slate-400 leading-relaxed">
                {t('mpvMissingDesc')}
              </p>

              {mpvInfo.installing && (
                <div className="w-full space-y-1.5">
                  <div className="flex items-center justify-between text-[11px] text-indigo-300">
                    <span>{t('mpvDownloadingLabel')}</span>
                    <span className="font-mono tabular-nums">
                      {Math.round(mpvInfo.installProgress)}%
                    </span>
                  </div>
                  <div className="w-full h-1.5 rounded-full bg-obsidian-hover overflow-hidden">
                    <div
                      className="h-full bg-indigo-500 transition-all duration-150"
                      style={{
                        width: `${Math.max(4, Math.min(100, mpvInfo.installProgress))}%`,
                      }}
                    />
                  </div>
                </div>
              )}

              {(mpvInstallError || mpvInfo.error) && (
                <div className="w-full px-3 py-2 rounded-lg bg-rose-950/60 border border-rose-500/40 text-[11px] text-rose-200 text-start break-words">
                  {t('mpvInstallFailed')}
                  {': '}
                  {mpvInstallError || mpvInfo.error}
                </div>
              )}

              <div className="flex flex-wrap items-center justify-center gap-2 pt-1 w-full">
                <button
                  type="button"
                  disabled={mpvInfo.installing}
                  onClick={handleMpvInstall}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-60 text-xs font-medium text-white transition-colors cursor-pointer"
                >
                  <Download className="w-3.5 h-3.5 shrink-0" />
                  <span>
                    {mpvInfo.installing ? t('mpvDownloadingLabel') : t('mpvDownloadBtn')}
                  </span>
                </button>
                <button
                  type="button"
                  disabled={mpvInfo.installing}
                  onClick={handleMpvBrowseDll}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-obsidian-hover hover:bg-slate-700/70 disabled:opacity-60 border border-obsidian-border text-xs font-medium text-slate-200 transition-colors cursor-pointer"
                >
                  <FolderOpen className="w-3.5 h-3.5 shrink-0" />
                  <span>{t('mpvBrowseDllBtn')}</span>
                </button>
              </div>

              <button
                type="button"
                onClick={() => setUseHtml5Fallback(true)}
                className="text-[11px] text-slate-400 hover:text-slate-200 underline underline-offset-2 transition-colors cursor-pointer"
              >
                {t('mpvUseHtml5Btn')}
              </button>
            </div>
          </div>
        )}

        {/* Media Error Banner (only on media error, mpv error, or videoWidth === 0) */}
        {(videoSrc || localMediaPath) && (mediaError || Boolean(mpvError)) && (
          <div className="absolute inset-0 z-30 flex items-center justify-center bg-black/75 p-4 pointer-events-auto">
            <div className="flex flex-col items-center text-center gap-2.5 max-w-md px-5 py-4 rounded-xl bg-obsidian-card/95 border border-amber-500/40 shadow-2xl">
              <AlertTriangle className="w-7 h-7 text-amber-400 shrink-0" />
              <div className="text-sm font-semibold text-slate-100">
                {t('playerMediaErrorTitle')}
              </div>
              <p className="text-xs text-slate-400 leading-relaxed break-words">
                {mpvError || t('playerMediaErrorCodecHint')}
              </p>
              <div className="mt-1 flex flex-wrap items-center justify-center gap-2">
                <button
                  type="button"
                  onClick={handleReloadVideo}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-amber-500/20 hover:bg-amber-500/30 border border-amber-500/50 text-xs font-medium text-amber-200 transition-colors cursor-pointer"
                >
                  <RotateCcw className="w-3.5 h-3.5 shrink-0" />
                  <span>{t('playerReloadVideoBtn')}</span>
                </button>
                {nativeMpvActive && (
                  <button
                    type="button"
                    onClick={() => {
                      setMpvError(null);
                      setMediaError(false);
                      setUseHtml5Fallback(true);
                    }}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-obsidian-hover hover:bg-slate-700/70 border border-obsidian-border text-xs font-medium text-slate-200 transition-colors cursor-pointer"
                  >
                    <span>{t('mpvUseHtml5Btn')}</span>
                  </button>
                )}
              </div>
            </div>
          </div>
        )}

        {/* True Live libass WASM Overlay (with Arabic Cairo.ttf fallback font) */}
        {useLiveAss && (
          <Suspense fallback={null}>
            <AssCanvasOverlay
              videoRef={videoRef}
              projectId={currentProject?.id ?? null}
              overlayMode={overlayMode}
              arabicFont={arabicFont}
              exportFontSize={sandboxStyle.exportFontSize}
              cues={cues}
              enabled={useLiveAss}
              onReadyChange={setLiveAssReady}
              onFallback={() => {
                setLiveAssFallback(true);
                setLiveAssReady(false);
              }}
              visualEditMode={visualAssEditMode}
              rawAssHeader={currentProject?.raw_ass_header}
              activeCue={visualActiveCue}
              onCommitCueText={handleCommitVisualAssText}
            />
          </Suspense>
        )}

        {/* Real-Time Rendered Subtitle Overlay (Fallback + Active Cue Sync) */}
        <SubtitleOverlayLayer
          overlayMode={overlayMode}
          arabicFont={arabicFont}
          sandboxStyle={sandboxStyle}
          previewScale={previewScale}
          assStyleFonts={assStyleFonts}
          videoRef={videoRef}
          hideVisuals={nativeMpvActive || (useLiveAss && liveAssReady)}
        />
      </div>

      {/* Collapsible Style Sandbox Popover */}
      <SubtitleStyleSandboxPopover
        isOpen={isSandboxOpen}
        onClose={() => setIsSandboxOpen(false)}
      />

      {/* Media Player Controls Bar */}
      <div className="flex flex-wrap items-center justify-between gap-x-2 gap-y-1.5 min-w-0 px-3 py-2 bg-obsidian-card border-t border-obsidian-border text-xs text-slate-300">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 min-w-0">
          <button
            onClick={togglePlay}
            className="p-1.5 rounded-md hover:bg-obsidian-hover text-slate-200 hover:text-white transition-colors"
            title={t('playerPlayPauseTitle')}
          >
            {isPlaying ? <Pause className="w-4 h-4" /> : <Play className="w-4 h-4 fill-current" />}
          </button>

          {/* Time Display (Isolated from Player Controls) */}
          <PlayerTimeDisplay durationMs={durationMs} />

          {/* Native libmpv Active Badge / Switch Back Button */}
          {nativeMpvActive && (
            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-950/70 border border-emerald-500/40 text-[10px] font-mono text-emerald-300">
              <Cpu className="w-2.5 h-2.5 shrink-0" />
              {t('mpvEngineBadge')}
            </span>
          )}
          {isTauri && mpvInfo.available && useHtml5Fallback && (
            <button
              type="button"
              onClick={() => setUseHtml5Fallback(false)}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-indigo-950/70 hover:bg-indigo-900/70 border border-indigo-500/40 text-[10px] font-medium text-indigo-200 transition-colors cursor-pointer"
            >
              <Cpu className="w-2.5 h-2.5 shrink-0" />
              <span>{t('mpvSwitchNativeBtn')}</span>
            </button>
          )}
        </div>

        {/* Right Controls */}
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5 min-w-0">
          {/* Visual ASS Typesetting Mode Toggle */}
          <button
            type="button"
            onClick={toggleVisualAssEditMode}
            aria-pressed={visualAssEditMode}
            title={t('visualAssToggle')}
            className={`flex items-center gap-1 px-2 py-0.5 rounded border text-[10px] font-medium transition-colors ${
              visualAssEditMode
                ? 'bg-amber-950/70 border-amber-500/50 text-amber-200'
                : 'bg-obsidian-hover hover:bg-slate-700/70 border-obsidian-border text-slate-400'
            }`}
          >
            <Crosshair className="w-3 h-3 shrink-0" />
            <span className="hidden xl:inline">
              {visualAssEditMode ? t('visualAssActiveBadge') : t('visualAssToggle')}
            </span>
          </button>

          {/* Live ASS Renderer Toggle */}
          <button
            type="button"
            onClick={() => {
              if (liveAssFallback) {
                setLiveAssFallback(false);
                setLiveAssEnabled(true);
              } else {
                setLiveAssEnabled((v) => !v);
              }
            }}
            aria-pressed={useLiveAss}
            title={
              liveAssFallback
                ? t('assLiveFallback')
                : useLiveAss && !liveAssReady
                  ? t('assLiveLoading')
                  : t('assLiveToggle')
            }
            className={`flex items-center gap-1 px-2 py-0.5 rounded border text-[10px] font-medium transition-colors ${
              useLiveAss && liveAssReady
                ? 'bg-emerald-950/70 border-emerald-500/50 text-emerald-200'
                : useLiveAss
                  ? 'bg-indigo-950/70 border-indigo-500/50 text-indigo-200'
                  : 'bg-obsidian-hover hover:bg-slate-700/70 border-obsidian-border text-slate-400'
            }`}
          >
            <Sparkles className="w-3 h-3 shrink-0" />
            <span className="hidden xl:inline">
              {useLiveAss && liveAssReady ? t('assLiveActiveBadge') : t('assLiveToggle')}
            </span>
          </button>

          {/* Compact 4-Mode Overlay Switcher */}
          <div
            className="flex items-center bg-obsidian-hover p-0.5 rounded border border-obsidian-border"
            role="group"
            aria-label={t('playerSubModeAria')}
          >
            {overlayModes.map((m) => {
              const active = overlayMode === m.id;
              return (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => setOverlayMode(m.id)}
                  aria-pressed={active}
                  title={m.title}
                  className={`px-1.5 py-0.5 rounded text-[10px] font-semibold transition-colors flex items-center justify-center ${
                    active
                      ? m.id === 'off'
                        ? 'bg-slate-700 text-slate-100'
                        : 'bg-indigo-600/90 text-white'
                      : 'text-slate-400 hover:text-slate-200'
                  }`}
                >
                  {m.id === 'off' ? <EyeOff className="w-3 h-3" /> : m.label}
                </button>
              );
            })}
          </div>

          {/* Playback Speed */}
          <div className="flex items-center gap-1 bg-obsidian-hover px-1.5 py-0.5 rounded border border-obsidian-border">
            <FastForward className="w-3 h-3 text-slate-500" />
            <select
              value={playbackRate}
              onChange={(e) => changeRate(parseFloat(e.target.value))}
              className="bg-transparent text-[11px] font-mono text-slate-300 outline-none cursor-pointer"
            >
              <option value="0.5">0.5x</option>
              <option value="0.75">0.75x</option>
              <option value="1.0">1.0x</option>
              <option value="1.25">1.25x</option>
              <option value="1.5">1.5x</option>
              <option value="2.0">2.0x</option>
            </select>
          </div>

          {/* Subtitle Font Browser Button */}
          <button
            type="button"
            onClick={() => setIsFontBrowserOpen(true)}
            className="flex items-center gap-1 bg-obsidian-hover hover:bg-slate-700/70 px-2 py-0.5 rounded border border-obsidian-border text-[10px] text-slate-200 transition-colors max-w-[140px]"
            title={t('playerChangeFontTitle', { font: getArabicFontLabel(arabicFont) })}
          >
            <Type className="w-3 h-3 text-amber-400 shrink-0" />
            <span className="truncate">
              {isSourceDefaultFont(arabicFont) ? t('playerSourceFontShort') : getArabicFontLabel(arabicFont).split(' (')[0]}
            </span>
          </button>

          {/* Style Sandbox Toggle */}
          <button
            type="button"
            onClick={() => setIsSandboxOpen((v) => !v)}
            aria-pressed={isSandboxOpen}
            className={`relative flex items-center gap-1 px-2 py-0.5 rounded border text-[10px] transition-colors ${
              isSandboxOpen
                ? 'bg-indigo-950/80 border-indigo-500/60 text-indigo-200'
                : 'bg-obsidian-hover hover:bg-slate-700/70 border-obsidian-border text-slate-200'
            }`}
            title={t('playerStyleTitle')}
          >
            <SlidersHorizontal className="w-3 h-3 text-indigo-400 shrink-0" />
            <span className="hidden sm:inline">{t('playerStyleLabel')}</span>
            {isCustomized && (
              <span
                className="w-1.5 h-1.5 rounded-full bg-indigo-400 shrink-0"
                aria-label={t('playerCustomStyleAria')}
              />
            )}
          </button>

          {/* Subtitle Font Size Stepper (Export Scale) */}
          <div className="flex items-center gap-0.5 bg-obsidian-hover px-1 py-0.5 rounded border border-obsidian-border text-[10px]">
            <button
              type="button"
              onClick={() =>
                updateSandboxStyle({ exportFontSize: Math.max(24, sandboxStyle.exportFontSize - 2) })
              }
              className="px-1 text-slate-300 hover:text-white"
              title={t('playerFontSmallerTitle')}
            >
              A-
            </button>
            <span className="font-mono text-slate-400 px-0.5">{sandboxStyle.exportFontSize}</span>
            <button
              type="button"
              onClick={() =>
                updateSandboxStyle({ exportFontSize: Math.min(96, sandboxStyle.exportFontSize + 2) })
              }
              className="px-1 text-slate-300 hover:text-white"
              title={t('playerFontLargerTitle')}
            >
              A+
            </button>
          </div>

          {/* Volume */}
          <div className="flex items-center gap-1">
            <button
              onClick={toggleMute}
              className="p-1.5 rounded-md hover:bg-obsidian-hover text-slate-400 hover:text-slate-200 transition-colors"
              title={t('playerMuteTitle')}
            >
              {isMuted || volume === 0 ? <VolumeX className="w-4 h-4" /> : <Volume2 className="w-4 h-4" />}
            </button>
            <input
              type="range"
              min={0}
              max={1}
              step={0.05}
              value={isMuted ? 0 : volume}
              onChange={(e) => {
                const v = parseFloat(e.target.value);
                setVolume(v);
                setIsMuted(v === 0);
                if (nativeMpvActive) {
                  mpvSetVolume(v, v === 0).catch(() => {});
                  return;
                }
                if (videoRef.current) {
                  videoRef.current.volume = v;
                  videoRef.current.muted = v === 0;
                }
              }}
              aria-label={t('playerVolumeAria')}
              className="w-16 accent-brand-primary cursor-pointer"
            />
          </div>

          {/* Fullscreen */}
          <button
            onClick={toggleFullscreen}
            title={t('playerFullscreenTitle')}
            aria-label={t('playerFullscreenTitle')}
            className="p-1.5 rounded-md hover:bg-obsidian-hover text-slate-400 hover:text-slate-200 transition-colors"
          >
            <Maximize2 className="w-4 h-4" />
          </button>
        </div>
      </div>

      {isFontBrowserOpen && (
        <Suspense fallback={null}>
          <FontBrowserModal
            isOpen={isFontBrowserOpen}
            onClose={() => setIsFontBrowserOpen(false)}
            currentFont={arabicFont}
            onApply={(fontId) => {
              setArabicFont(fontId);
              useSettingsStore.getState().setArabicFontName(fontId);
            }}
            previewText={fontBrowserPreviewText}
            sourceHeaderFonts={sourceHeaderFonts}
          />
        </Suspense>
      )}
    </div>
  );
};
