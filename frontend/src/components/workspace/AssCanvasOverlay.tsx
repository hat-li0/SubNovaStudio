import React, { useEffect, useMemo, useRef } from 'react';
import JASSUB from 'jassub';
import { api } from '../../services/api';
import { SubtitleCue } from '../../core/types';
import { SubtitleOverlayMode } from '../../store/playerStore';
import { isSourceDefaultFont } from '../../core/arabicFonts';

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
}

const DEBOUNCE_MS = 180;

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
}) => {
  const instanceRef = useRef<JASSUB | null>(null);
  const lastAssRef = useRef<string>('');
  const readyRef = useRef<boolean>(false);

  // Compact content signature so setTrack only runs when cue text/timing/style actually change
  const cuesSignature = useMemo(() => {
    let h = cues.length;
    for (let i = 0; i < cues.length; i++) {
      const c = cues[i];
      h = ((h << 5) - h + c.id + c.start_ms + c.end_ms + c.text.length + c.translated_text.length) | 0;
    }
    return `${cues.length}:${h}`;
  }, [cues]);

  const effectiveFont = isSourceDefaultFont(arabicFont) ? 'Cairo' : arabicFont;
  const apiMode = toApiPreviewMode(overlayMode);

  // Lifecycle: create JASSUB worker once per (video element, projectId, enabled) and destroy cleanly on exit
  useEffect(() => {
    const videoEl = videoRef.current;
    if (!enabled || !projectId || overlayMode === 'off' || !videoEl) {
      readyRef.current = false;
      onReadyChange(false);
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
          await inst.destroy().catch(() => {});
          return;
        }

        instanceRef.current = inst;
        readyRef.current = true;
        onReadyChange(true);
        await inst.resize(true).catch(() => {});
      } catch (err) {
        if (cancelled) return;
        readyRef.current = false;
        onReadyChange(false);
        const msg = err instanceof Error ? err.message : String(err);
        onFallback(msg);
      }
    };

    initWorker();

    return () => {
      cancelled = true;
      readyRef.current = false;
      onReadyChange(false);
      const toDestroy = instanceRef.current || created;
      instanceRef.current = null;
      lastAssRef.current = '';
      if (toDestroy) {
        toDestroy.destroy().catch(() => {});
      }
    };
    // Re-instantiate ONLY when videoRef, projectId, or enabled changes (not on cue edits!)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, projectId, videoRef]);

  // Debounced live subtitle track update via setTrack() on existing worker instance
  useEffect(() => {
    if (!enabled || !projectId || overlayMode === 'off') return;
    if (!instanceRef.current || !readyRef.current) return;

    let aborted = false;
    const timer = window.setTimeout(async () => {
      const inst = instanceRef.current;
      if (!inst || !readyRef.current || aborted) return;
      try {
        const preview = await api.getLiveAssPreview(projectId, apiMode, effectiveFont, exportFontSize);
        if (aborted || !instanceRef.current) return;
        if (preview.ass_content === lastAssRef.current) return;
        lastAssRef.current = preview.ass_content;
        await inst.renderer.setTrack(preview.ass_content);
        await inst.resize(true).catch(() => {});
      } catch {
        // Non-fatal transient preview fetch error; keep last good frame rendered
      }
    }, DEBOUNCE_MS);

    return () => {
      aborted = true;
      window.clearTimeout(timer);
    };
  }, [enabled, projectId, apiMode, effectiveFont, exportFontSize, cuesSignature, overlayMode]);

  return null;
};
