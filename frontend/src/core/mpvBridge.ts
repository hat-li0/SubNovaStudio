/**
 * Typed IPC bridge for the native libmpv video engine (Tauri v2).
 */

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export interface MpvStatusPayload {
  available: boolean;
  dllPath: string | null;
  initialized: boolean;
  installing: boolean;
  installProgress: number;
  error: string | null;
}

export interface MpvStateEvent {
  loaded: boolean;
  playing: boolean;
  positionMs: number;
  durationMs: number;
  playbackRate: number;
  volume: number;
  muted: boolean;
  videoWidth: number;
  videoHeight: number;
  ended: boolean;
  error: string | null;
}

export interface MpvInstallProgressEvent {
  progress: number;
  installing: boolean;
  error: string | null;
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
  );
}

/**
 * Resolve a local filesystem media path for libmpv.
 * Prefers `projectMediaPath` (direct disk path) and falls back to decoding `?path=`
 * from `/media/stream?path=...` so `mpv_load` never receives an HTTP URL.
 */
export function resolveLocalMediaPath(
  projectMediaPath?: string | null,
  videoSrc?: string | null
): string | null {
  const direct = (projectMediaPath ?? '').trim();
  if (
    direct &&
    !/^(?:https?|blob|data):/i.test(direct)
  ) {
    return direct;
  }

  const src = (videoSrc ?? '').trim();
  if (!src) return null;

  try {
    const base = typeof window !== 'undefined' ? window.location.href : 'http://localhost';
    const parsed = new URL(src, base);
    const paramPath = parsed.searchParams.get('path');
    if (paramPath && paramPath.trim()) {
      return paramPath.trim();
    }
  } catch {
    const match = /[?&]path=([^&]+)/.exec(src);
    if (match?.[1]) {
      try {
        const decoded = decodeURIComponent(match[1].replace(/\+/g, ' ')).trim();
        if (decoded) return decoded;
      } catch {
        return match[1].trim() || null;
      }
    }
  }

  return null;
}

export function mpvStatus(): Promise<MpvStatusPayload> {
  return invoke<MpvStatusPayload>('mpv_status');
}

export function mpvInstall(): Promise<MpvStatusPayload> {
  return invoke<MpvStatusPayload>('mpv_install');
}

export function mpvBrowseDll(): Promise<MpvStatusPayload> {
  return invoke<MpvStatusPayload>('mpv_browse_dll');
}

export function mpvLoad(path: string): Promise<void> {
  return invoke<void>('mpv_load', { path });
}

export function mpvSetBounds(
  x: number,
  y: number,
  width: number,
  height: number
): Promise<void> {
  return invoke<void>('mpv_set_bounds', { x, y, width, height });
}

export function mpvSetVisible(visible: boolean): Promise<void> {
  return invoke<void>('mpv_set_visible', { visible });
}

export function mpvCommandPlayPause(playing: boolean): Promise<void> {
  return invoke<void>('mpv_command_play_pause', { playing });
}

export function mpvSeek(positionMs: number): Promise<void> {
  return invoke<void>('mpv_seek', { positionMs: Math.max(0, Math.round(positionMs)) });
}

export function mpvSetRate(rate: number): Promise<void> {
  return invoke<void>('mpv_set_rate', { rate });
}

export function mpvSetVolume(volume: number, muted: boolean): Promise<void> {
  const vol100 =
    !Number.isFinite(volume) || volume <= 0
      ? 0
      : volume <= 1
        ? Math.round(volume * 100)
        : Math.max(0, Math.min(100, Math.round(volume)));
  return invoke<void>('mpv_set_volume', { volume: vol100, muted });
}

export function mpvSyncAss(assContent: string): Promise<void> {
  return invoke<void>('mpv_sync_ass', { assContent });
}

export function mpvUnload(): Promise<void> {
  return invoke<void>('mpv_unload');
}

export function onMpvState(cb: (state: MpvStateEvent) => void): Promise<UnlistenFn> {
  return listen<MpvStateEvent>('mpv://state', (event) => {
    cb(event.payload);
  });
}

export function onMpvInstallProgress(
  cb: (progress: MpvInstallProgressEvent) => void
): Promise<UnlistenFn> {
  return listen<MpvInstallProgressEvent>('mpv://install-progress', (event) => {
    cb(event.payload);
  });
}

export function onMpvVideoClick(cb: () => void): Promise<UnlistenFn> {
  return listen('mpv://video-click', () => {
    cb();
  });
}
