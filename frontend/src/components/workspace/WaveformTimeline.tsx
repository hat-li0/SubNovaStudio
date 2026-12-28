import React, { useEffect, useRef, useState, useCallback } from 'react';
import { ZoomIn, ZoomOut, Maximize2, Magnet, Loader2, Volume2 } from 'lucide-react';
import { usePlayerStore } from '../../store/playerStore';
import { useProjectStore } from '../../store/projectStore';
import { useHistoryStore } from '../../store/historyStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';
import { api } from '../../services/api';
import { SubtitleCue } from '../../core/types';

const RULER_HEIGHT = 20;
const EDGE_HANDLE_PX = 7;
const MIN_CUE_MS = 50;
const SCENE_SNAP_THRESHOLD_MS = 120;
const MIN_PX_PER_SEC = 16;
const MAX_PX_PER_SEC = 260;
const DEFAULT_PX_PER_SEC = 64;
const VECTOR_OR_SYMBOL_RE = /\{[^}]*(?:\\p[1-9]|\\fn(?:Webdings|Wingdings\s*\d*|Marlett|Symbol)\b)[^}]*\}/i;
const ASS_TAG_STRIP_RE = /\{[^}]*\}/g;

type DragMode = 'scrub' | 'resize-start' | 'resize-end' | 'slide';

interface DragState {
  mode: DragMode;
  pointerId: number;
  cueId: number | null;
  originClientX: number;
  origStartMs: number;
  origEndMs: number;
  previewStartMs: number;
  previewEndMs: number;
  minAllowedStartMs: number;
  maxAllowedEndMs: number;
  moved: boolean;
}

function formatRulerTime(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
  }
  return `${String(m).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
}

function cleanCueLabel(cue: SubtitleCue): string {
  const raw = cue.translated_text.trim() || cue.text.trim();
  return raw.replace(ASS_TAG_STRIP_RE, '').replace(/\\N/g, ' ').trim();
}

export const WaveformTimeline: React.FC = () => {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const currentProjectId = useProjectStore((s) => s.currentProject?.id ?? null);
  const mediaPath = useProjectStore((s) => s.currentProject?.media_path ?? null);

  const [isLoadingPeaks, setIsLoadingPeaks] = useState(false);
  const [loadPercent, setLoadPercent] = useState(0);
  const [snapPreventOverlap, setSnapPreventOverlap] = useState(true);
  const [zoomDisplay, setZoomDisplay] = useState(DEFAULT_PX_PER_SEC);
  const [cursorStyle, setCursorStyle] = useState<string>('pointer');

  // Refs driving the 60 FPS canvas loop without React re-render storms
  const peaksRef = useRef<Uint8Array>(new Uint8Array(0));
  const peaksDurationMsRef = useRef<number>(0);
  const durationMsRef = useRef<number>(usePlayerStore.getState().durationMs);
  const playheadMsRef = useRef<number>(usePlayerStore.getState().currentTimeMs);
  const isPlayingRef = useRef<boolean>(usePlayerStore.getState().isPlaying);
  const cuesRef = useRef<SubtitleCue[]>(useProjectStore.getState().cues);
  const activeCueIdRef = useRef<number | null>(useProjectStore.getState().activeCueId);
  const sceneCutsMsRef = useRef<number[]>(usePlayerStore.getState().sceneCutsMs);
  const pxPerSecRef = useRef<number>(DEFAULT_PX_PER_SEC);
  const scrollLeftPxRef = useRef<number>(0);
  const snapRef = useRef<boolean>(snapPreventOverlap);
  const dragRef = useRef<DragState | null>(null);
  const hoverCueIdRef = useRef<number | null>(null);
  const viewportRef = useRef<{ width: number; height: number; dpr: number }>({
    width: 600,
    height: 92,
    dpr: 1,
  });
  const needsDrawRef = useRef<boolean>(true);

  useEffect(() => {
    snapRef.current = snapPreventOverlap;
  }, [snapPreventOverlap]);

  const getEffectiveDurationMs = useCallback((): number => {
    let dur = Math.max(durationMsRef.current, peaksDurationMsRef.current);
    const cues = cuesRef.current;
    for (let i = 0; i < cues.length; i++) {
      if (cues[i].end_ms > dur) dur = cues[i].end_ms;
    }
    return Math.max(dur, 30_000);
  }, []);

  const clampScroll = useCallback(
    (nextScroll: number): number => {
      const totalWidth = (getEffectiveDurationMs() / 1000) * pxPerSecRef.current;
      const maxScroll = Math.max(0, totalWidth - viewportRef.current.width);
      return Math.max(0, Math.min(maxScroll, nextScroll));
    },
    [getEffectiveDurationMs]
  );

  // Subscribe to playerStore and projectStore imperatively so playback/edits trigger canvas redraws, not React renders
  useEffect(() => {
    const unsubPlayer = usePlayerStore.subscribe((state) => {
      const changed =
        state.currentTimeMs !== playheadMsRef.current ||
        state.durationMs !== durationMsRef.current ||
        state.isPlaying !== isPlayingRef.current ||
        state.sceneCutsMs !== sceneCutsMsRef.current;
      playheadMsRef.current = state.currentTimeMs;
      durationMsRef.current = state.durationMs;
      isPlayingRef.current = state.isPlaying;
      sceneCutsMsRef.current = state.sceneCutsMs;
      if (changed) {
        if (state.isPlaying && !dragRef.current) {
          const playX = (state.currentTimeMs / 1000) * pxPerSecRef.current;
          const viewW = viewportRef.current.width;
          const margin = viewW * 0.15;
          if (playX < scrollLeftPxRef.current + margin || playX > scrollLeftPxRef.current + viewW - margin) {
            scrollLeftPxRef.current = clampScroll(playX - viewW * 0.25);
          }
        }
        needsDrawRef.current = true;
      }
    });

    const unsubProject = useProjectStore.subscribe((state) => {
      if (state.cues !== cuesRef.current || state.activeCueId !== activeCueIdRef.current) {
        cuesRef.current = state.cues;
        activeCueIdRef.current = state.activeCueId;
        needsDrawRef.current = true;
      }
    });

    return () => {
      unsubPlayer();
      unsubProject();
    };
  }, [clampScroll]);

  // Fetch cached/extracted audio peaks from backend when project media changes
  useEffect(() => {
    if (!mediaPath) {
      peaksRef.current = new Uint8Array(0);
      peaksDurationMsRef.current = 0;
      setIsLoadingPeaks(false);
      setLoadPercent(0);
      needsDrawRef.current = true;
      return;
    }

    let cancelled = false;
    const taskId = `wf_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    setIsLoadingPeaks(true);
    setLoadPercent(0);

    const onProgress = (e: Event) => {
      const detail = (e as CustomEvent).detail;
      if (detail && detail.task_id === taskId && typeof detail.percent === 'number') {
        setLoadPercent(detail.percent);
      }
    };
    window.addEventListener('subnova-waveform-peaks-progress', onProgress);

    api
      .getWaveformPeaks(mediaPath, 20, taskId)
      .then((res) => {
        if (cancelled) return;
        peaksRef.current = Uint8Array.from(res.peaks || []);
        peaksDurationMsRef.current = res.duration_ms || 0;
        needsDrawRef.current = true;
      })
      .catch(() => {
        if (cancelled) return;
        peaksRef.current = new Uint8Array(0);
        needsDrawRef.current = true;
      })
      .finally(() => {
        if (!cancelled) {
          setIsLoadingPeaks(false);
        }
      });

    return () => {
      cancelled = true;
      window.removeEventListener('subnova-waveform-peaks-progress', onProgress);
      api.cancelWhisperTask(taskId).catch(() => {});
    };
  }, [mediaPath]);

  // High-DPI ResizeObserver (exact backing buffer at 100%, 125%, 150% Windows DPI)
  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;

    const syncCanvasSize = () => {
      const rect = container.getBoundingClientRect();
      const dpr = Math.max(1, Math.min(3, window.devicePixelRatio || 1));
      const cssW = Math.max(100, Math.floor(rect.width));
      const cssH = Math.max(76, Math.floor(rect.height));
      viewportRef.current = { width: cssW, height: cssH, dpr };
      const targetW = Math.round(cssW * dpr);
      const targetH = Math.round(cssH * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      scrollLeftPxRef.current = clampScroll(scrollLeftPxRef.current);
      needsDrawRef.current = true;
    };

    syncCanvasSize();
    const ro = new ResizeObserver(syncCanvasSize);
    ro.observe(container);
    window.addEventListener('resize', syncCanvasSize);

    return () => {
      ro.disconnect();
      window.removeEventListener('resize', syncCanvasSize);
    };
  }, [clampScroll]);

  // Single 60 FPS requestAnimationFrame renderer
  useEffect(() => {
    let rafId = 0;

    const renderFrame = () => {
      if (needsDrawRef.current) {
        needsDrawRef.current = false;
        const canvas = canvasRef.current;
        if (canvas) {
          const ctx = canvas.getContext('2d');
          if (ctx) {
            const { width, height, dpr } = viewportRef.current;
            ctx.save();
            ctx.scale(dpr, dpr);

            // Background
            ctx.fillStyle = '#0B1120';
            ctx.fillRect(0, 0, width, height);

            // Ruler strip
            ctx.fillStyle = '#0F172A';
            ctx.fillRect(0, 0, width, RULER_HEIGHT);
            ctx.strokeStyle = '#1E293B';
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.moveTo(0, RULER_HEIGHT + 0.5);
            ctx.lineTo(width, RULER_HEIGHT + 0.5);
            ctx.stroke();

            const pxPerSec = pxPerSecRef.current;
            const scrollLeft = scrollLeftPxRef.current;
            const totalDurationMs = getEffectiveDurationMs();
            const visStartSec = scrollLeft / pxPerSec;
            const visEndSec = (scrollLeft + width) / pxPerSec;

            // Adaptive ruler tick interval
            const targetTickSec = pxPerSec >= 120 ? 1 : pxPerSec >= 55 ? 2 : pxPerSec >= 28 ? 5 : 10;
            const firstTick = Math.floor(visStartSec / targetTickSec) * targetTickSec;
            ctx.fillStyle = '#64748B';
            ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace';
            ctx.textBaseline = 'middle';
            for (let sec = firstTick; sec <= visEndSec + targetTickSec; sec += targetTickSec) {
              if (sec < 0) continue;
              const x = sec * pxPerSec - scrollLeft;
              if (x < -30 || x > width + 30) continue;
              ctx.strokeStyle = '#334155';
              ctx.beginPath();
              ctx.moveTo(Math.round(x) + 0.5, RULER_HEIGHT - 6);
              ctx.lineTo(Math.round(x) + 0.5, RULER_HEIGHT);
              ctx.stroke();
              ctx.fillText(formatRulerTime(sec), x + 4, RULER_HEIGHT * 0.5);
            }

            // Center line & Audio waveform peaks
            const waveTop = RULER_HEIGHT + 4;
            const waveHeight = Math.max(24, height - waveTop - 4);
            const midY = waveTop + waveHeight / 2;
            const maxBarHalfH = (waveHeight / 2) * 0.88;

            ctx.strokeStyle = 'rgba(51, 65, 85, 0.45)';
            ctx.beginPath();
            ctx.moveTo(0, midY);
            ctx.lineTo(width, midY);
            ctx.stroke();

            const peaks = peaksRef.current;
            if (peaks.length > 0 && totalDurationMs > 0) {
              const peaksPerMs = peaks.length / totalDurationMs;
              const playheadX = (playheadMsRef.current / 1000) * pxPerSec - scrollLeft;
              const barStep = 2;

              for (let x = 0; x < width; x += barStep) {
                const msStart = ((scrollLeft + x) / pxPerSec) * 1000;
                const msEnd = ((scrollLeft + x + barStep) / pxPerSec) * 1000;
                const idxStart = Math.max(0, Math.floor(msStart * peaksPerMs));
                const idxEnd = Math.min(peaks.length - 1, Math.max(idxStart, Math.floor(msEnd * peaksPerMs)));
                let peakVal = 0;
                for (let k = idxStart; k <= idxEnd; k++) {
                  if (peaks[k] > peakVal) peakVal = peaks[k];
                }
                if (peakVal === 0) continue;
                const barH = Math.max(2, (peakVal / 255) * maxBarHalfH);
                ctx.fillStyle = x <= playheadX ? 'rgba(99, 102, 241, 0.88)' : 'rgba(56, 189, 248, 0.48)';
                ctx.fillRect(x, midY - barH, 1.5, barH * 2);
              }
            }

            // Overlaid Cue Blocks (with live drag preview override)
            const cues = cuesRef.current;
            const activeId = activeCueIdRef.current;
            const hoverId = hoverCueIdRef.current;
            const drag = dragRef.current;
            const blockTop = RULER_HEIGHT + 5;
            const blockHeight = Math.max(22, height - blockTop - 5);

            for (let i = 0; i < cues.length; i++) {
              const cue = cues[i];
              if (VECTOR_OR_SYMBOL_RE.test(cue.text || '')) continue;

              const isDragged = drag && drag.cueId === cue.id;
              const startMs = isDragged ? drag.previewStartMs : cue.start_ms;
              const endMs = isDragged ? drag.previewEndMs : cue.end_ms;
              const x1 = (startMs / 1000) * pxPerSec - scrollLeft;
              const x2 = (endMs / 1000) * pxPerSec - scrollLeft;
              if (x2 < -4 || x1 > width + 4) continue;

              const drawX = Math.max(-2, x1);
              const drawW = Math.max(4, Math.min(width + 4, x2) - drawX);
              const isActive = cue.id === activeId;
              const isHover = cue.id === hoverId;

              ctx.fillStyle = isDragged
                ? 'rgba(245, 158, 11, 0.36)'
                : isActive
                  ? 'rgba(99, 102, 241, 0.34)'
                  : isHover
                    ? 'rgba(148, 163, 184, 0.24)'
                    : 'rgba(99, 102, 241, 0.16)';
              ctx.fillRect(drawX, blockTop, drawW, blockHeight);

              ctx.strokeStyle = isDragged
                ? '#F59E0B'
                : isActive
                  ? '#818CF8'
                  : 'rgba(129, 140, 248, 0.45)';
              ctx.lineWidth = isActive || isDragged ? 1.5 : 1;
              ctx.strokeRect(drawX + 0.5, blockTop + 0.5, Math.max(2, drawW - 1), blockHeight - 1);

              // Edge resize handles on active/hovered/dragged cue
              if ((isActive || isHover || isDragged) && drawW >= 14) {
                ctx.fillStyle = isDragged ? '#FBBF24' : '#A5B4FC';
                ctx.fillRect(drawX, blockTop, 3, blockHeight);
                ctx.fillRect(drawX + drawW - 3, blockTop, 3, blockHeight);
              }

              // Cue text preview if wide enough
              if (drawW >= 42) {
                const label = cleanCueLabel(cue);
                if (label) {
                  ctx.save();
                  ctx.beginPath();
                  ctx.rect(drawX + 5, blockTop + 2, drawW - 10, blockHeight - 4);
                  ctx.clip();
                  ctx.fillStyle = isActive ? '#F8FAFC' : '#CBD5E1';
                  ctx.font = '11px Cairo, system-ui, sans-serif';
                  ctx.textBaseline = 'top';
                  ctx.fillText(label, drawX + 6, blockTop + 4);
                  ctx.restore();
                }
              }
            }

            // Scene-cut vertical amber dashed lines & top ruler diamond ticks
            const sceneCuts = sceneCutsMsRef.current;
            if (sceneCuts.length > 0) {
              ctx.save();
              for (let i = 0; i < sceneCuts.length; i++) {
                const cutX = (sceneCuts[i] / 1000) * pxPerSec - scrollLeft;
                if (cutX < -6 || cutX > width + 6) continue;
                const alignedX = Math.round(cutX) + 0.5;

                // Dashed vertical amber line across waveform area
                ctx.strokeStyle = 'rgba(245, 158, 11, 0.72)';
                ctx.lineWidth = 1;
                ctx.setLineDash([3, 3]);
                ctx.beginPath();
                ctx.moveTo(alignedX, RULER_HEIGHT);
                ctx.lineTo(alignedX, height);
                ctx.stroke();

                // Small amber diamond tick in the top ruler
                ctx.setLineDash([]);
                ctx.fillStyle = '#F59E0B';
                ctx.beginPath();
                ctx.moveTo(cutX, RULER_HEIGHT - 9);
                ctx.lineTo(cutX + 3.5, RULER_HEIGHT - 5.5);
                ctx.lineTo(cutX, RULER_HEIGHT - 2);
                ctx.lineTo(cutX - 3.5, RULER_HEIGHT - 5.5);
                ctx.closePath();
                ctx.fill();
              }
              ctx.restore();
            }

            // Playhead line + triangular cap
            const playX = (playheadMsRef.current / 1000) * pxPerSec - scrollLeft;
            if (playX >= -2 && playX <= width + 2) {
              ctx.strokeStyle = '#F43F5E';
              ctx.lineWidth = 2;
              ctx.beginPath();
              ctx.moveTo(playX, 0);
              ctx.lineTo(playX, height);
              ctx.stroke();

              ctx.fillStyle = '#F43F5E';
              ctx.beginPath();
              ctx.moveTo(playX - 5, 0);
              ctx.lineTo(playX + 5, 0);
              ctx.lineTo(playX, 7);
              ctx.closePath();
              ctx.fill();
            }

            ctx.restore();
          }
        }
      }
      rafId = window.requestAnimationFrame(renderFrame);
    };

    rafId = window.requestAnimationFrame(renderFrame);
    return () => window.cancelAnimationFrame(rafId);
  }, [getEffectiveDurationMs]);

  const hitTestCue = useCallback((localX: number, localY: number): { cue: SubtitleCue; mode: DragMode } | null => {
    if (localY < RULER_HEIGHT) return null;
    const pxPerSec = pxPerSecRef.current;
    const scrollLeft = scrollLeftPxRef.current;
    const cues = cuesRef.current;

    for (let i = cues.length - 1; i >= 0; i--) {
      const cue = cues[i];
      if (VECTOR_OR_SYMBOL_RE.test(cue.text || '')) continue;
      const x1 = (cue.start_ms / 1000) * pxPerSec - scrollLeft;
      const x2 = (cue.end_ms / 1000) * pxPerSec - scrollLeft;
      if (localX >= x1 - 2 && localX <= x2 + 2) {
        if (Math.abs(localX - x1) <= EDGE_HANDLE_PX) {
          return { cue, mode: 'resize-start' };
        }
        if (Math.abs(localX - x2) <= EDGE_HANDLE_PX) {
          return { cue, mode: 'resize-end' };
        }
        return { cue, mode: 'slide' };
      }
    }
    return null;
  }, []);

  const computeNeighborBounds = useCallback((cue: SubtitleCue): { minStart: number; maxEnd: number } => {
    if (!snapRef.current) {
      return { minStart: 0, maxEnd: Number.MAX_SAFE_INTEGER };
    }
    let prevEnd = 0;
    let nextStart = Number.MAX_SAFE_INTEGER;
    const cues = cuesRef.current;
    for (let i = 0; i < cues.length; i++) {
      const other = cues[i];
      if (other.id === cue.id) continue;
      if (other.start_ms < cue.start_ms || (other.start_ms === cue.start_ms && other.id < cue.id)) {
        if (other.end_ms > prevEnd) prevEnd = other.end_ms;
      } else if (other.start_ms > cue.start_ms || (other.start_ms === cue.start_ms && other.id > cue.id)) {
        if (other.start_ms < nextStart) nextStart = other.start_ms;
      }
    }
    return { minStart: Math.max(0, prevEnd), maxEnd: nextStart };
  }, []);

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const localX = e.clientX - rect.left;
    const localY = e.clientY - rect.top;

    canvas.setPointerCapture(e.pointerId);

    const hit = hitTestCue(localX, localY);
    if (hit) {
      const { cue, mode } = hit;
      useProjectStore.getState().setActiveCueId(cue.id);
      const { minStart, maxEnd } = computeNeighborBounds(cue);
      dragRef.current = {
        mode,
        pointerId: e.pointerId,
        cueId: cue.id,
        originClientX: e.clientX,
        origStartMs: cue.start_ms,
        origEndMs: cue.end_ms,
        previewStartMs: cue.start_ms,
        previewEndMs: cue.end_ms,
        minAllowedStartMs: minStart,
        maxAllowedEndMs: maxEnd,
        moved: false,
      };
      needsDrawRef.current = true;
      return;
    }

    // Scrub playhead directly
    const targetMs = Math.max(0, Math.round(((scrollLeftPxRef.current + localX) / pxPerSecRef.current) * 1000));
    usePlayerStore.getState().seekTo(targetMs);
    dragRef.current = {
      mode: 'scrub',
      pointerId: e.pointerId,
      cueId: null,
      originClientX: e.clientX,
      origStartMs: targetMs,
      origEndMs: targetMs,
      previewStartMs: targetMs,
      previewEndMs: targetMs,
      minAllowedStartMs: 0,
      maxAllowedEndMs: Number.MAX_SAFE_INTEGER,
      moved: false,
    };
    needsDrawRef.current = true;
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const localX = e.clientX - rect.left;
    const localY = e.clientY - rect.top;
    const drag = dragRef.current;

    if (!drag) {
      const hit = hitTestCue(localX, localY);
      const nextHoverId = hit ? hit.cue.id : null;
      if (nextHoverId !== hoverCueIdRef.current) {
        hoverCueIdRef.current = nextHoverId;
        needsDrawRef.current = true;
      }
      const nextCursor = !hit
        ? 'pointer'
        : hit.mode === 'slide'
          ? 'grab'
          : 'ew-resize';
      if (nextCursor !== cursorStyle) {
        setCursorStyle(nextCursor);
      }
      return;
    }

    if (drag.mode === 'scrub') {
      const targetMs = Math.max(0, Math.round(((scrollLeftPxRef.current + localX) / pxPerSecRef.current) * 1000));
      usePlayerStore.getState().seekTo(targetMs);
      drag.moved = true;
      needsDrawRef.current = true;
      return;
    }

    const deltaPx = e.clientX - drag.originClientX;
    if (Math.abs(deltaPx) > 2) drag.moved = true;
    const deltaMs = Math.round((deltaPx / pxPerSecRef.current) * 1000);

    const findNearestSceneCut = (targetMs: number, minMs: number, maxMs: number): number | null => {
      const cuts = sceneCutsMsRef.current;
      if (!snapRef.current || cuts.length === 0) return null;
      let best: number | null = null;
      let bestDist = SCENE_SNAP_THRESHOLD_MS + 1;
      for (let i = 0; i < cuts.length; i++) {
        const cut = cuts[i];
        if (cut < minMs || cut > maxMs) continue;
        const dist = Math.abs(cut - targetMs);
        if (dist <= SCENE_SNAP_THRESHOLD_MS && dist < bestDist) {
          bestDist = dist;
          best = cut;
        }
      }
      return best;
    };

    if (drag.mode === 'resize-start') {
      const maxStart = drag.origEndMs - MIN_CUE_MS;
      let nextStart = Math.max(drag.minAllowedStartMs, Math.min(maxStart, drag.origStartMs + deltaMs));
      const snapped = findNearestSceneCut(nextStart, drag.minAllowedStartMs, maxStart);
      if (snapped !== null) nextStart = snapped;
      drag.previewStartMs = nextStart;
    } else if (drag.mode === 'resize-end') {
      const minEnd = drag.origStartMs + MIN_CUE_MS;
      const clampedMax =
        drag.maxAllowedEndMs >= minEnd ? drag.maxAllowedEndMs : Number.MAX_SAFE_INTEGER;
      let nextEnd = Math.max(minEnd, Math.min(clampedMax, drag.origEndMs + deltaMs));
      const snapped = findNearestSceneCut(nextEnd, minEnd, clampedMax);
      if (snapped !== null) nextEnd = snapped;
      drag.previewEndMs = nextEnd;
    } else if (drag.mode === 'slide') {
      const dur = Math.max(MIN_CUE_MS, drag.origEndMs - drag.origStartMs);
      if (
        snapRef.current &&
        drag.maxAllowedEndMs < Number.MAX_SAFE_INTEGER &&
        drag.maxAllowedEndMs - drag.minAllowedStartMs < dur
      ) {
        drag.previewStartMs = drag.origStartMs;
        drag.previewEndMs = drag.origEndMs;
        needsDrawRef.current = true;
        return;
      }
      const maxStartBound =
        drag.maxAllowedEndMs < Number.MAX_SAFE_INTEGER
          ? drag.maxAllowedEndMs - dur
          : Number.MAX_SAFE_INTEGER;
      let nextStart = Math.max(drag.minAllowedStartMs, Math.min(maxStartBound, drag.origStartMs + deltaMs));
      if (snapRef.current && sceneCutsMsRef.current.length > 0) {
        const snapStart = findNearestSceneCut(nextStart, drag.minAllowedStartMs, maxStartBound);
        const rawEnd = nextStart + dur;
        const snapEnd = findNearestSceneCut(
          rawEnd,
          drag.minAllowedStartMs + dur,
          drag.maxAllowedEndMs
        );
        const startDist = snapStart !== null ? Math.abs(snapStart - nextStart) : Infinity;
        const endDist = snapEnd !== null ? Math.abs(snapEnd - rawEnd) : Infinity;
        if (startDist <= endDist && snapStart !== null) {
          nextStart = snapStart;
        } else if (snapEnd !== null) {
          nextStart = snapEnd - dur;
        }
        nextStart = Math.max(drag.minAllowedStartMs, Math.min(maxStartBound, nextStart));
      }
      drag.previewStartMs = nextStart;
      drag.previewEndMs = nextStart + dur;
    }
    needsDrawRef.current = true;
  };

  const finishDrag = (e: React.PointerEvent<HTMLCanvasElement>, commit: boolean) => {
    const canvas = canvasRef.current;
    const drag = dragRef.current;
    if (!drag) return;
    dragRef.current = null;
    if (canvas && canvas.hasPointerCapture(drag.pointerId)) {
      canvas.releasePointerCapture(drag.pointerId);
    }

    if (!commit || drag.mode === 'scrub' || drag.cueId === null) {
      needsDrawRef.current = true;
      return;
    }

    if (!drag.moved) {
      usePlayerStore.getState().seekTo(drag.origStartMs);
      needsDrawRef.current = true;
      return;
    }

    const changed =
      drag.previewStartMs !== drag.origStartMs || drag.previewEndMs !== drag.origEndMs;
    if (!changed) {
      needsDrawRef.current = true;
      return;
    }

    const cueId = drag.cueId;
    const nextStart = drag.previewStartMs;
    const nextEnd = drag.previewEndMs;
    const projectState = useProjectStore.getState();
    const wasDirty = projectState.isDirty;

    // Push Undo snapshot and update store immediately for zero-lag UI feedback
    useHistoryStore.getState().pushState(projectState.cues);
    const updatedCues = projectState.cues.map((c) =>
      c.id === cueId ? { ...c, start_ms: nextStart, end_ms: nextEnd } : c
    );
    useProjectStore.setState({ cues: updatedCues });
    needsDrawRef.current = true;

    if (currentProjectId) {
      void (async () => {
        try {
          if (wasDirty || useProjectStore.getState().isDirty) {
            await useProjectStore.getState().flushPendingSave();
          }
          const res = await api.updateCueTiming(currentProjectId, cueId, {
            start_ms: nextStart,
            end_ms: nextEnd,
            prevent_overlap: snapRef.current,
          });
          if (res?.cue) {
            const latest = useProjectStore.getState().cues.map((c) =>
              c.id === cueId ? { ...c, start_ms: res.cue.start_ms, end_ms: res.cue.end_ms } : c
            );
            useProjectStore.setState({ cues: latest });
            needsDrawRef.current = true;
          }
          useToastStore.getState().addToast('success', t('waveformTimingSaved'), { durationMs: 1800 });
        } catch (err: any) {
          if (err?.status === 404) {
            useProjectStore.getState().updateCue(cueId, { start_ms: nextStart, end_ms: nextEnd });
            needsDrawRef.current = true;
            useToastStore.getState().addToast('success', t('waveformTimingSaved'), { durationMs: 1800 });
          } else {
            // Revert on server rejection
            useProjectStore.setState({ cues: projectState.cues });
            needsDrawRef.current = true;
          }
        }
      })();
    }
    void e;
  };

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const factor = e.deltaY < 0 ? 1.18 : 0.85;
      const next = Math.max(MIN_PX_PER_SEC, Math.min(MAX_PX_PER_SEC, Math.round(pxPerSecRef.current * factor)));
      pxPerSecRef.current = next;
      setZoomDisplay(next);
      scrollLeftPxRef.current = clampScroll(scrollLeftPxRef.current);
      needsDrawRef.current = true;
    } else {
      const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
      scrollLeftPxRef.current = clampScroll(scrollLeftPxRef.current + delta);
      needsDrawRef.current = true;
    }
  };

  const handleZoomStep = (delta: number) => {
    const next = Math.max(MIN_PX_PER_SEC, Math.min(MAX_PX_PER_SEC, pxPerSecRef.current + delta));
    pxPerSecRef.current = next;
    setZoomDisplay(next);
    scrollLeftPxRef.current = clampScroll(scrollLeftPxRef.current);
    needsDrawRef.current = true;
  };

  const handleFitDuration = () => {
    const durSec = Math.max(10, getEffectiveDurationMs() / 1000);
    const fit = Math.max(MIN_PX_PER_SEC, Math.min(MAX_PX_PER_SEC, Math.floor(viewportRef.current.width / durSec)));
    pxPerSecRef.current = fit;
    setZoomDisplay(fit);
    scrollLeftPxRef.current = 0;
    needsDrawRef.current = true;
  };

  return (
    <div dir={dir} className="flex flex-col h-full bg-studio-surface border border-studio-border-subtle rounded-panel overflow-hidden select-none">
      {/* Compact Studio Timeline Toolbar */}
      <div className="flex items-center justify-between px-3 py-1 bg-studio-canvas/80 border-b border-studio-border-subtle text-[11px] text-studio-secondary">
        <div className="flex items-center gap-2 min-w-0">
          <Volume2 className="w-3.5 h-3.5 text-accent-primary shrink-0" />
          <span className="truncate text-studio-primary font-medium">{t('waveformDragTooltip')}</span>
          {isLoadingPeaks && (
            <span dir="ltr" className="inline-flex items-center gap-1 text-accent-primary shrink-0 tabular-nums ltr-isolated">
              <Loader2 className="w-3 h-3 animate-spin" />
              {t('waveformLoadingPeaks')} {loadPercent > 0 ? `${loadPercent}%` : ''}
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => setSnapPreventOverlap((v) => !v)}
            aria-pressed={snapPreventOverlap}
            title={t('waveformSnapToggle')}
            className={`flex items-center gap-1 px-2 py-0.5 rounded-control border text-[10px] transition-colors ${
              snapPreventOverlap
                ? 'bg-accent-soft border-accent-primary/40 text-accent-primary'
                : 'bg-studio-elevated border-studio-border text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
            }`}
          >
            <Magnet className="w-3 h-3" />
            <span className="hidden md:inline">{t('waveformSnapToggle')}</span>
          </button>

          <div className="flex items-center gap-0.5 bg-studio-elevated px-1 py-0.5 rounded-control border border-studio-border">
            <button
              type="button"
              onClick={() => handleZoomStep(-20)}
              title={t('waveformZoomOut')}
              className="p-0.5 text-studio-secondary hover:text-studio-primary transition-colors"
            >
              <ZoomOut className="w-3.5 h-3.5" />
            </button>
            <span dir="ltr" className="px-1 text-[10px] text-studio-secondary tabular-nums ltr-isolated">
              {zoomDisplay}px/s
            </span>
            <button
              type="button"
              onClick={() => handleZoomStep(20)}
              title={t('waveformZoomIn')}
              className="p-0.5 text-studio-secondary hover:text-studio-primary transition-colors"
            >
              <ZoomIn className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={handleFitDuration}
              title={t('waveformFit')}
              className="p-0.5 text-studio-secondary hover:text-studio-primary transition-colors ms-0.5"
            >
              <Maximize2 className="w-3 h-3" />
            </button>
          </div>
        </div>
      </div>

      {/* High-DPI 60 FPS Interactive Canvas Stage */}
      <div ref={containerRef} className="relative flex-1 w-full min-h-[96px] overflow-hidden bg-studio-canvas">
        <canvas
          ref={canvasRef}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={(e) => finishDrag(e, true)}
          onPointerCancel={(e) => finishDrag(e, false)}
          onWheel={handleWheel}
          style={{ width: '100%', height: '100%', display: 'block', cursor: cursorStyle, touchAction: 'none' }}
        />
        {!mediaPath && cuesRef.current.length === 0 && (
          <div className="absolute inset-0 pointer-events-none flex items-center justify-center text-xs text-studio-muted">
            {t('waveformNoMedia')}
          </div>
        )}
      </div>
    </div>
  );
};
