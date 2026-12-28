import React, { useEffect, useMemo, useRef, useState, useCallback } from 'react';
import JASSUB from 'jassub';
import { Move, RotateCw, RotateCcw, Minus, Plus } from 'lucide-react';
import { api } from '../../services/api';
import { SubtitleCue } from '../../core/types';
import { SubtitleOverlayMode } from '../../store/playerStore';
import { useI18nStore } from '../../store/i18nStore';
import { useProjectStore } from '../../store/projectStore';
import { isSourceDefaultFont } from '../../core/arabicFonts';
import {
  AssQuickTemplate,
  RenderedVideoRect,
  applyAssQuickTemplate,
  clientPointToPlayRes,
  computeRenderedVideoRect,
  getDefaultAnchorPlayRes,
  parsePlayRes,
  parseVisualAssTags,
  playResToOverlayPoint,
  upsertVisualAssTags,
} from '../../core/assVisualTags';

interface AssCanvasOverlayProps {
  videoRef: React.RefObject<HTMLVideoElement | null>;
  projectId: string | null;
  overlayMode: SubtitleOverlayMode;
  arabicFont: string;
  exportFontSize: number;
  cues: SubtitleCue[];
  enabled: boolean;
  onReadyChange: (ready: boolean) => void;
  onFallback: (reason: string) => void;
  visualEditMode?: boolean;
  rawAssHeader?: string | null;
  activeCue?: SubtitleCue | null;
  onCommitCueText?: (cueId: number, updatedText: string) => void;
}

const DEBOUNCE_MS = 180;
const TRANSLATING_THROTTLE_MS = 2000;
const AN_GRID_ROWS = [
  [7, 8, 9],
  [4, 5, 6],
  [1, 2, 3],
] as const;

function resolvePublicAssetUrl(relativePath: string): string {
  try {
    return new URL(relativePath, window.location.href).href;
  } catch {
    return relativePath;
  }
}

function toApiPreviewMode(mode: SubtitleOverlayMode): 'translated' | 'source' | 'bilingual' {
  if (mode === 'source') return 'source';
  if (mode === 'bilingual') return 'bilingual';
  return 'translated';
}

function hashTextSample(seed: number, str: string): number {
  let h = (seed ^ str.length) | 0;
  const limit = Math.min(str.length, 64);
  for (let i = 0; i < limit; i++) {
    h = ((h << 5) - h + str.charCodeAt(i)) | 0;
  }
  return h;
}

function stripAssTagsForGhost(raw: string): string {
  return (raw || '')
    .replace(/\{[^}]*\}?/g, '')
    .replace(/\\N|\\n/g, ' ')
    .replace(/\\h/g, ' ')
    .trim();
}

function normalizeDegrees(deg: number): number {
  let d = ((deg + 180) % 360 + 360) % 360 - 180;
  if (Object.is(d, -0)) d = 0;
  return Math.round(d * 10) / 10;
}

export const AssCanvasOverlay: React.FC<AssCanvasOverlayProps> = ({
  videoRef,
  projectId,
  overlayMode,
  arabicFont,
  exportFontSize,
  cues,
  enabled,
  onReadyChange,
  onFallback,
  visualEditMode = false,
  rawAssHeader,
  activeCue = null,
  onCommitCueText,
}) => {
  const instanceRef = useRef<JASSUB | null>(null);
  const lastAssRef = useRef<string>('');
  const readyRef = useRef<boolean>(false);
  const updateInFlightRef = useRef<boolean>(false);
  const pendingTrackUpdateRef = useRef<boolean>(false);
  const lastTrackPushRef = useRef<number>(0);
  const scheduledTimerRef = useRef<number | null>(null);
  const wasTranslatingRef = useRef<boolean>(false);

  const isTranslating = useProjectStore((s) => s.activeJob?.status === 'running');
  const locale = useI18nStore((s) => s.locale);
  const t = useI18nStore((s) => s.t);

  const [videoRect, setVideoRect] = useState<RenderedVideoRect>({
    left: 0,
    top: 0,
    width: 0,
    height: 0,
  });

  // Local 60 FPS pointer interaction state (never touches JASSUB or API until pointer-up)
  const [draftPos, setDraftPos] = useState<{ x: number; y: number } | null>(null);
  const [draftFrz, setDraftFrz] = useState<number | null>(null);
  const dragModeRef = useRef<'none' | 'move' | 'rotate'>('none');
  const draftPosRef = useRef<{ x: number; y: number } | null>(null);
  const draftFrzRef = useRef<number | null>(null);
  const overlayRef = useRef<HTMLDivElement | null>(null);

  // Compact content signature so setTrack runs when cue text, timing, or ASS tags change
  const cuesSignature = useMemo(() => {
    let h = cues.length;
    for (let i = 0; i < cues.length; i++) {
      const c = cues[i];
      h = ((h << 5) - h + c.id + c.start_ms + c.end_ms) | 0;
      h = hashTextSample(h, c.text);
      h = hashTextSample(h, c.translated_text);
    }
    return `${cues.length}:${h}`;
  }, [cues]);

  const effectiveFont = isSourceDefaultFont(arabicFont) ? 'Cairo' : arabicFont;
  const apiMode = toApiPreviewMode(overlayMode);

  const latestParamsRef = useRef({
    projectId,
    apiMode,
    effectiveFont,
    exportFontSize,
    enabled,
    overlayMode,
  });
  latestParamsRef.current = {
    projectId,
    apiMode,
    effectiveFont,
    exportFontSize,
    enabled,
    overlayMode,
  };

  const runTrackUpdate = useCallback(async () => {
    const p = latestParamsRef.current;
    if (!p.enabled || !p.projectId || p.overlayMode === 'off') return;
    const inst = instanceRef.current;
    if (!inst || !readyRef.current) return;

    if (updateInFlightRef.current) {
      pendingTrackUpdateRef.current = true;
      return;
    }

    updateInFlightRef.current = true;
    lastTrackPushRef.current = Date.now();
    try {
      const preview = await api.getLiveAssPreview(p.projectId, p.apiMode, p.effectiveFont, p.exportFontSize);
      if (!instanceRef.current || !readyRef.current || !latestParamsRef.current.enabled) return;
      if (preview.ass_content === lastAssRef.current) return;
      lastAssRef.current = preview.ass_content;
      await instanceRef.current.renderer.setTrack(preview.ass_content);
    } catch (err) {
      // Non-fatal transient preview fetch/setTrack error; keep last good frame rendered
      console.warn('[AssCanvasOverlay] setTrack/preview update failed:', err);
    } finally {
      updateInFlightRef.current = false;
      if (pendingTrackUpdateRef.current) {
        pendingTrackUpdateRef.current = false;
        void runTrackUpdate();
      }
    }
  }, []);

  // Lifecycle: create JASSUB worker once per (video element, projectId, enabled) and destroy cleanly on exit
  useEffect(() => {
    const destroyActiveInstance = (fallbackInstance?: JASSUB | null) => {
      readyRef.current = false;
      updateInFlightRef.current = false;
      pendingTrackUpdateRef.current = false;
      if (scheduledTimerRef.current !== null) {
        window.clearTimeout(scheduledTimerRef.current);
        scheduledTimerRef.current = null;
      }
      onReadyChange(false);
      const toDestroy = instanceRef.current || fallbackInstance || null;
      instanceRef.current = null;
      lastAssRef.current = '';
      if (toDestroy) {
        toDestroy.destroy().catch((err) => {
          console.warn('[AssCanvasOverlay] cleanup destroy failed:', err);
        });
      }
    };

    const videoEl = videoRef.current;
    if (!enabled || !projectId || overlayMode === 'off' || !videoEl) {
      destroyActiveInstance();
      return;
    }

    let cancelled = false;
    let created: JASSUB | null = null;

    const initWorker = async () => {
      try {
        const preview = await api.getLiveAssPreview(projectId, apiMode, effectiveFont, exportFontSize);
        if (cancelled) return;

        lastAssRef.current = preview.ass_content;
        const cairoFontUrl = resolvePublicAssetUrl('./fonts/Cairo.ttf');

        const inst = new JASSUB({
          video: videoEl,
          subContent: preview.ass_content,
          wasmUrl: resolvePublicAssetUrl('./jassub/jassub-worker.wasm'),
          modernWasmUrl: resolvePublicAssetUrl('./jassub/jassub-worker-modern.wasm'),
          wasmWorkerUrl: resolvePublicAssetUrl('./jassub/jassub-worker.js'),
          modernWasmWorkerUrl: resolvePublicAssetUrl('./jassub/jassub-worker-modern.js'),
          fonts: [cairoFontUrl],
          availableFonts: {
            cairo: cairoFontUrl,
            'cairo bold': cairoFontUrl,
            default: cairoFontUrl,
            arial: cairoFontUrl,
            tahoma: cairoFontUrl,
          },
          defaultFont: 'cairo',
          queryFonts: false,
          prescaleFactor: 1.0,
          prescaleHeightLimit: 1080,
        });

        created = inst;
        await inst.ready;

        if (cancelled) {
          await inst.destroy().catch((err) => {
            console.warn('[AssCanvasOverlay] destroy after cancel failed:', err);
          });
          return;
        }

        instanceRef.current = inst;
        readyRef.current = true;
        onReadyChange(true);
        await inst.resize(true).catch((err) => {
          console.warn('[AssCanvasOverlay] initial resize failed:', err);
        });
      } catch (err) {
        if (cancelled) return;
        readyRef.current = false;
        onReadyChange(false);
        const msg = err instanceof Error ? err.message : String(err);
        console.warn('[AssCanvasOverlay] JASSUB init failed:', msg);
        onFallback(msg);
      }
    };

    initWorker();

    return () => {
      cancelled = true;
      readyRef.current = false;
      updateInFlightRef.current = false;
      pendingTrackUpdateRef.current = false;
      if (scheduledTimerRef.current !== null) {
        window.clearTimeout(scheduledTimerRef.current);
        scheduledTimerRef.current = null;
      }
      onReadyChange(false);
      const toDestroy = instanceRef.current || created;
      instanceRef.current = null;
      lastAssRef.current = '';
      if (toDestroy) {
        toDestroy.destroy().catch((err) => {
          console.warn('[AssCanvasOverlay] cleanup destroy failed:', err);
        });
      }
    };
    // Re-instantiate ONLY when videoRef, projectId, or enabled changes (not on cue edits!)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, projectId, videoRef]);

  // Debounced (180ms) or throttled (2000ms while translating) live subtitle track update via setTrack()
  useEffect(() => {
    if (!enabled || !projectId || overlayMode === 'off') return;
    if (!instanceRef.current || !readyRef.current) return;

    if (isTranslating) {
      if (scheduledTimerRef.current !== null) return;
      const elapsed = Date.now() - lastTrackPushRef.current;
      const delay = Math.max(0, TRANSLATING_THROTTLE_MS - elapsed);
      scheduledTimerRef.current = window.setTimeout(() => {
        scheduledTimerRef.current = null;
        void runTrackUpdate();
      }, delay);
      return;
    }

    if (scheduledTimerRef.current !== null) {
      window.clearTimeout(scheduledTimerRef.current);
      scheduledTimerRef.current = null;
    }
    scheduledTimerRef.current = window.setTimeout(() => {
      scheduledTimerRef.current = null;
      void runTrackUpdate();
    }, DEBOUNCE_MS);
  }, [enabled, projectId, apiMode, effectiveFont, exportFontSize, cuesSignature, overlayMode, isTranslating, runTrackUpdate]);

  // Trailing refresh when translation transitions from running -> idle so the final batch always renders
  useEffect(() => {
    const wasTranslating = wasTranslatingRef.current;
    wasTranslatingRef.current = isTranslating;
    if (wasTranslating && !isTranslating) {
      if (scheduledTimerRef.current !== null) {
        window.clearTimeout(scheduledTimerRef.current);
        scheduledTimerRef.current = null;
      }
      void runTrackUpdate();
    }
  }, [isTranslating, runTrackUpdate]);

  // Recompute rendered video rect on resize & loadedmetadata when visual edit mode is active
  useEffect(() => {
    if (!visualEditMode) return;
    const videoEl = videoRef.current;
    if (!videoEl) return;

    const updateRect = () => {
      const rect = computeRenderedVideoRect(
        videoEl.clientWidth,
        videoEl.clientHeight,
        videoEl.videoWidth,
        videoEl.videoHeight
      );
      setVideoRect((prev) =>
        prev.left === rect.left &&
        prev.top === rect.top &&
        prev.width === rect.width &&
        prev.height === rect.height
          ? prev
          : rect
      );
    };

    updateRect();
    videoEl.addEventListener('loadedmetadata', updateRect);
    videoEl.addEventListener('resize', updateRect);
    window.addEventListener('resize', updateRect);

    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(updateRect);
      observer.observe(videoEl);
    }

    return () => {
      videoEl.removeEventListener('loadedmetadata', updateRect);
      videoEl.removeEventListener('resize', updateRect);
      window.removeEventListener('resize', updateRect);
      observer?.disconnect();
    };
  }, [visualEditMode, videoRef, enabled]);

  // Clear local draft state when switching cues or exiting visual edit mode
  useEffect(() => {
    dragModeRef.current = 'none';
    draftPosRef.current = null;
    draftFrzRef.current = null;
    setDraftPos(null);
    setDraftFrz(null);
  }, [activeCue?.id, visualEditMode]);

  const playRes = useMemo(() => parsePlayRes(rawAssHeader), [rawAssHeader]);

  const targetText = useMemo(() => {
    if (!activeCue) return '';
    if (overlayMode === 'source') return activeCue.text;
    return activeCue.translated_text.trim() ? activeCue.translated_text : activeCue.text;
  }, [activeCue, overlayMode]);

  const parsedTags = useMemo(() => parseVisualAssTags(targetText), [targetText]);

  const effectiveAn = parsedTags.an ?? 2;
  const basePos = useMemo(
    () => parsedTags.pos ?? getDefaultAnchorPlayRes(effectiveAn, playRes),
    [parsedTags.pos, effectiveAn, playRes]
  );
  const currentPos = draftPos ?? basePos;
  const currentFrz = draftFrz ?? parsedTags.frz ?? 0;
  const currentScale = Math.round(parsedTags.fscx ?? parsedTags.fscy ?? 100);

  const localVideoRect = useMemo<RenderedVideoRect>(
    () => ({ left: 0, top: 0, width: videoRect.width, height: videoRect.height }),
    [videoRect.width, videoRect.height]
  );

  const anchorPoint = useMemo(
    () => playResToOverlayPoint(currentPos.x, currentPos.y, localVideoRect, playRes),
    [currentPos.x, currentPos.y, localVideoRect, playRes]
  );

  const ghostPreviewText = useMemo(() => {
    const clean = stripAssTagsForGhost(targetText);
    if (!clean) return activeCue ? `#${activeCue.id}` : '';
    return clean.length > 42 ? `${clean.slice(0, 42)}…` : clean;
  }, [targetText, activeCue]);

  const commitPatch = useCallback(
    (updatedText: string) => {
      if (!activeCue || !onCommitCueText) return;
      if (updatedText === targetText) return;
      onCommitCueText(activeCue.id, updatedText);
    },
    [activeCue, onCommitCueText, targetText]
  );

  const handleMovePointerDown = useCallback(
    (e: React.PointerEvent<HTMLButtonElement>) => {
      e.preventDefault();
      e.stopPropagation();
      dragModeRef.current = 'move';
      e.currentTarget.setPointerCapture(e.pointerId);
      draftPosRef.current = currentPos;
      setDraftPos(currentPos);
    },
    [currentPos]
  );

  const handleMovePointerMove = useCallback(
    (e: React.PointerEvent<HTMLButtonElement>) => {
      if (dragModeRef.current !== 'move') return;
      const overlayEl = overlayRef.current;
      if (!overlayEl) return;
      const bounds = overlayEl.getBoundingClientRect();
      const nextPos = clientPointToPlayRes(
        e.clientX,
        e.clientY,
        { left: bounds.left, top: bounds.top, width: bounds.width, height: bounds.height },
        playRes
      );
      draftPosRef.current = nextPos;
      setDraftPos(nextPos);
    },
    [playRes]
  );

  const handleMovePointerUp = useCallback(
    (e: React.PointerEvent<HTMLButtonElement>) => {
      if (dragModeRef.current !== 'move') return;
      e.stopPropagation();
      dragModeRef.current = 'none';
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      const finalPos = draftPosRef.current;
      draftPosRef.current = null;
      setDraftPos(null);
      if (finalPos) {
        commitPatch(upsertVisualAssTags(targetText, { pos: finalPos }));
      }
    },
    [commitPatch, targetText]
  );

  const handleRotatePointerDown = useCallback(
    (e: React.PointerEvent<HTMLButtonElement>) => {
      e.preventDefault();
      e.stopPropagation();
      dragModeRef.current = 'rotate';
      e.currentTarget.setPointerCapture(e.pointerId);
      draftFrzRef.current = currentFrz;
      setDraftFrz(currentFrz);
    },
    [currentFrz]
  );

  const handleRotatePointerMove = useCallback(
    (e: React.PointerEvent<HTMLButtonElement>) => {
      if (dragModeRef.current !== 'rotate') return;
      const overlayEl = overlayRef.current;
      if (!overlayEl) return;
      const bounds = overlayEl.getBoundingClientRect();
      const anchorClientX = bounds.left + anchorPoint.left;
      const anchorClientY = bounds.top + anchorPoint.top;
      const dx = e.clientX - anchorClientX;
      const dy = e.clientY - anchorClientY;
      if (Math.hypot(dx, dy) < 4) return;
      // Handle sits directly above anchor (-90 deg in screen space); ASS \frz is counter-clockwise positive
      const screenAngleDeg = (Math.atan2(dy, dx) * 180) / Math.PI + 90;
      const assFrz = normalizeDegrees(-screenAngleDeg);
      draftFrzRef.current = assFrz;
      setDraftFrz(assFrz);
    },
    [anchorPoint.left, anchorPoint.top]
  );

  const handleRotatePointerUp = useCallback(
    (e: React.PointerEvent<HTMLButtonElement>) => {
      if (dragModeRef.current !== 'rotate') return;
      e.stopPropagation();
      dragModeRef.current = 'none';
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      const finalFrz = draftFrzRef.current;
      draftFrzRef.current = null;
      setDraftFrz(null);
      if (finalFrz !== null) {
        commitPatch(upsertVisualAssTags(targetText, { frz: finalFrz }));
      }
    },
    [commitPatch, targetText]
  );

  const handleScaleStep = useCallback(
    (delta: number) => {
      const next = Math.max(20, Math.min(300, currentScale + delta));
      commitPatch(upsertVisualAssTags(targetText, { fscx: next, fscy: next }));
    },
    [commitPatch, currentScale, targetText]
  );

  const handleAlignmentSelect = useCallback(
    (an: number) => {
      commitPatch(upsertVisualAssTags(targetText, { an }));
    },
    [commitPatch, targetText]
  );

  const handleTemplateApply = useCallback(
    (template: AssQuickTemplate) => {
      commitPatch(applyAssQuickTemplate(targetText, template, playRes));
    },
    [commitPatch, playRes, targetText]
  );

  if (!visualEditMode || !videoRef.current || videoRect.width <= 0 || videoRect.height <= 0) {
    return null;
  }

  const isInteracting = draftPos !== null || draftFrz !== null;
  const uiDir = locale === 'ar' ? 'rtl' : 'ltr';

  return (
    <div
      ref={overlayRef}
      dir="ltr"
      onClick={(e) => e.stopPropagation()}
      style={{
        left: `${videoRect.left}px`,
        top: `${videoRect.top}px`,
        width: `${videoRect.width}px`,
        height: `${videoRect.height}px`,
      }}
      className="absolute z-30 select-none overflow-hidden"
    >
      {/* Subtle frame border indicating active visual typesetting canvas */}
      <div className="absolute inset-0 pointer-events-none border border-amber-400/35" />

      {!activeCue ? (
        <div className="absolute inset-0 pointer-events-none flex items-end justify-center pb-5">
          <div
            dir={uiDir}
            className="px-3.5 py-1.5 rounded-full bg-obsidian-card/90 border border-obsidian-border text-studio-primary text-xs shadow-lg backdrop-blur-sm"
          >
            {t('visualAssNoActiveCue')}
          </div>
        </div>
      ) : (
        <>
          {/* Precision Crosshair Guides (visible while dragging/rotating) */}
          {isInteracting && (
            <div className="absolute inset-0 pointer-events-none">
              <div
                style={{ left: `${anchorPoint.left}px` }}
                className="absolute top-0 bottom-0 w-px border-l border-dashed border-amber-400/55"
              />
              <div
                style={{ top: `${anchorPoint.top}px` }}
                className="absolute left-0 right-0 h-px border-t border-dashed border-amber-400/55"
              />
            </div>
          )}

          {/* Interactive Anchor + Bounding Ghost + Rotation Handle */}
          <div
            style={{
              left: `${anchorPoint.left}px`,
              top: `${anchorPoint.top}px`,
            }}
            className="absolute"
          >
            {/* Ghost Bounding Box (rotated & scaled preview) */}
            <div
              style={{
                transform: `translate(-50%, -50%) rotate(${-currentFrz}deg) scale(${Math.max(
                  0.45,
                  Math.min(1.8, currentScale / 100)
                )})`,
              }}
              className="pointer-events-none px-3 py-1 rounded border border-dashed border-amber-400/80 bg-amber-500/10 text-status-warning/90 text-xs font-medium whitespace-nowrap shadow-sm"
            >
              <span dir="auto">{ghostPreviewText}</span>
            </div>

            {/* Rotation Stem & Handle */}
            <div
              style={{
                transform: `translate(-50%, -100%) rotate(${-currentFrz}deg)`,
                transformOrigin: 'bottom center',
              }}
              className="absolute left-0 top-0 flex flex-col items-center pointer-events-none"
            >
              <button
                type="button"
                onPointerDown={handleRotatePointerDown}
                onPointerMove={handleRotatePointerMove}
                onPointerUp={handleRotatePointerUp}
                onPointerCancel={handleRotatePointerUp}
                title={`${t('visualAssRotateLabel')} (${currentFrz}°)`}
                aria-label={t('visualAssRotateLabel')}
                className="pointer-events-auto w-6 h-6 rounded-full bg-obsidian-card/95 border border-amber-400 text-amber-300 hover:bg-amber-500/20 flex items-center justify-center shadow-md cursor-grab active:cursor-grabbing transition-colors"
              >
                <RotateCw className="w-3 h-3" />
              </button>
              <div className="w-px h-6 bg-amber-400/75" />
            </div>

            {/* Center Position Drag Handle */}
            <button
              type="button"
              onPointerDown={handleMovePointerDown}
              onPointerMove={handleMovePointerMove}
              onPointerUp={handleMovePointerUp}
              onPointerCancel={handleMovePointerUp}
              title={t('visualAssDragHint')}
              aria-label={t('visualAssPosLabel')}
              style={{ transform: 'translate(-50%, -50%)' }}
              className="absolute left-0 top-0 w-7 h-7 rounded-full bg-amber-500/90 hover:bg-amber-400 border-2 border-obsidian-canvas text-obsidian-canvas flex items-center justify-center shadow-lg cursor-grab active:cursor-grabbing transition-colors"
            >
              <Move className="w-3.5 h-3.5" />
            </button>

            {/* Live Coordinate / Angle Readout Pill during drag */}
            {isInteracting && (
              <div
                style={{ transform: 'translate(-50%, 18px)' }}
                className="absolute left-0 top-0 pointer-events-none px-2 py-0.5 rounded bg-obsidian-canvas/95 border border-amber-400/60 text-[10px] font-mono text-status-warning whitespace-nowrap tabular-nums shadow-md"
              >
                {draftFrz !== null
                  ? `${currentFrz}°`
                  : `${currentPos.x}, ${currentPos.y}`}
              </div>
            )}
          </div>

          {/* Compact Floating Typesetting Toolbar */}
          <div
            dir={uiDir}
            onClick={(e) => e.stopPropagation()}
            className="absolute top-2.5 left-1/2 -translate-x-1/2 max-w-[96%] flex flex-wrap items-center justify-center gap-2 px-2.5 py-1.5 rounded-lg bg-obsidian-card/92 border border-obsidian-border shadow-xl backdrop-blur-md text-[11px] text-studio-primary"
          >
            {/* Coordinates & Rotation Telemetry */}
            <div
              dir="ltr"
              className="flex items-center gap-2 font-mono text-[10px] text-studio-secondary tabular-nums px-1.5 py-0.5 rounded bg-obsidian-canvas/70 border border-obsidian-border/70"
              title={t('visualAssDragHint')}
            >
              <span>
                {currentPos.x},{currentPos.y}
              </span>
              <span className="text-slate-600">|</span>
              <span>{currentFrz}°</span>
            </div>

            {/* Scale Stepper (\fscx / \fscy) */}
            <div
              className="flex items-center gap-0.5 bg-obsidian-hover px-1 py-0.5 rounded border border-obsidian-border"
              title={t('visualAssScaleLabel')}
            >
              <button
                type="button"
                onClick={() => handleScaleStep(-10)}
                aria-label={`${t('visualAssScaleLabel')} -10%`}
                className="p-0.5 rounded hover:bg-studio-hover/70 text-studio-secondary hover:text-studio-primary transition-colors"
              >
                <Minus className="w-3 h-3" />
              </button>
              <span
                dir="ltr"
                className="font-mono text-[10px] text-studio-primary tabular-nums min-w-[34px] text-center"
              >
                {currentScale}%
              </span>
              <button
                type="button"
                onClick={() => handleScaleStep(10)}
                aria-label={`${t('visualAssScaleLabel')} +10%`}
                className="p-0.5 rounded hover:bg-studio-hover/70 text-studio-secondary hover:text-studio-primary transition-colors"
              >
                <Plus className="w-3 h-3" />
              </button>
            </div>

            {/* 9-Point \an Alignment Grid (always LTR so 7=Top-Left, 9=Top-Right) */}
            <div
              dir="ltr"
              role="group"
              aria-label={t('visualAssAlignLabel')}
              title={t('visualAssAlignLabel')}
              className="grid grid-cols-3 gap-0.5 p-0.5 rounded bg-obsidian-hover border border-obsidian-border"
            >
              {AN_GRID_ROWS.flat().map((an) => {
                const isSelected = effectiveAn === an;
                return (
                  <button
                    key={an}
                    type="button"
                    onClick={() => handleAlignmentSelect(an)}
                    aria-pressed={isSelected}
                    title={`\\an${an}`}
                    className={`w-3.5 h-3.5 rounded-[2px] flex items-center justify-center transition-colors ${
                      isSelected
                        ? 'bg-amber-500 text-obsidian-canvas'
                        : 'bg-obsidian-canvas/70 hover:bg-studio-hover text-studio-secondary'
                    }`}
                  >
                    <span className="w-1 h-1 rounded-full bg-current" />
                  </button>
                );
              })}
            </div>

            {/* Quick Sign/Song Template Pills + Reset */}
            <div
              className="flex items-center gap-1"
              role="group"
              aria-label={t('visualAssTemplatesLabel')}
            >
              <button
                type="button"
                onClick={() => handleTemplateApply('sign_top')}
                className="px-2 py-0.5 rounded bg-obsidian-hover hover:bg-studio-hover/80 border border-obsidian-border text-[10px] text-studio-primary transition-colors"
              >
                {t('visualAssTemplateSignTop')}
              </button>
              <button
                type="button"
                onClick={() => handleTemplateApply('sign_center')}
                className="px-2 py-0.5 rounded bg-obsidian-hover hover:bg-studio-hover/80 border border-obsidian-border text-[10px] text-studio-primary transition-colors"
              >
                {t('visualAssTemplateSignCenter')}
              </button>
              <button
                type="button"
                onClick={() => handleTemplateApply('song_fade')}
                className="px-2 py-0.5 rounded bg-obsidian-hover hover:bg-studio-hover/80 border border-obsidian-border text-[10px] text-studio-primary transition-colors"
              >
                {t('visualAssTemplateSongFade')}
              </button>
              <button
                type="button"
                onClick={() => handleTemplateApply('reset')}
                title={t('visualAssTemplateCleanReset')}
                className="flex items-center gap-1 px-1.5 py-0.5 rounded bg-rose-950/60 hover:bg-rose-900/70 border border-rose-500/40 text-[10px] text-status-danger transition-colors"
              >
                <RotateCcw className="w-2.5 h-2.5 shrink-0" />
                <span className="hidden md:inline">{t('visualAssTemplateCleanReset')}</span>
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  );
};
