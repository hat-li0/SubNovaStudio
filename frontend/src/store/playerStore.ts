import { create } from 'zustand';
import { resolveMediaStreamUrl } from '../services/api';
import { DEFAULT_SUBTITLE_EXPORT_FONT_SIZE, normalizeStoredArabicFont } from '../core/arabicFonts';

export type SubtitleOverlayMode = 'arabic' | 'source' | 'bilingual' | 'off';

export interface SubtitleSandboxStyle {
  exportFontSize: number;
  outlineWidth: number;
  outlineColor: string;
  shadowDepth: number;
  marginV: number;
  opaqueBox: boolean;
}

export const DEFAULT_SUBTITLE_SANDBOX_STYLE: SubtitleSandboxStyle = {
  exportFontSize: DEFAULT_SUBTITLE_EXPORT_FONT_SIZE,
  outlineWidth: 2.5,
  outlineColor: '#000000',
  shadowDepth: 2,
  marginV: 44,
  opaqueBox: false,
};

export function isSandboxStyleCustomized(style: SubtitleSandboxStyle): boolean {
  return (
    style.exportFontSize !== DEFAULT_SUBTITLE_SANDBOX_STYLE.exportFontSize ||
    style.outlineWidth !== DEFAULT_SUBTITLE_SANDBOX_STYLE.outlineWidth ||
    style.outlineColor.toLowerCase() !== DEFAULT_SUBTITLE_SANDBOX_STYLE.outlineColor.toLowerCase() ||
    style.shadowDepth !== DEFAULT_SUBTITLE_SANDBOX_STYLE.shadowDepth ||
    style.marginV !== DEFAULT_SUBTITLE_SANDBOX_STYLE.marginV ||
    style.opaqueBox !== DEFAULT_SUBTITLE_SANDBOX_STYLE.opaqueBox
  );
}

function clampNumber(value: unknown, fallback: number, min: number, max: number): number {
  if (typeof value !== 'number' || isNaN(value) || !isFinite(value)) return fallback;
  return Math.max(min, Math.min(max, value));
}

function normalizeHexColor(value: unknown, fallback: string): string {
  if (typeof value !== 'string') return fallback;
  const trimmed = value.trim();
  return /^#[0-9a-fA-F]{6}$/.test(trimmed) ? trimmed : fallback;
}

function normalizeOverlayMode(
  rawMode: unknown,
  legacyVisible: unknown
): SubtitleOverlayMode {
  if (rawMode === 'arabic' || rawMode === 'source' || rawMode === 'bilingual' || rawMode === 'off') {
    return rawMode;
  }
  return legacyVisible === false ? 'off' : 'arabic';
}

function normalizeSandboxStyle(
  raw: Partial<SubtitleSandboxStyle> | undefined,
  legacyExportFontSize?: unknown
): SubtitleSandboxStyle {
  const baseFontSize =
    typeof raw?.exportFontSize === 'number'
      ? raw.exportFontSize
      : typeof legacyExportFontSize === 'number'
        ? legacyExportFontSize
        : DEFAULT_SUBTITLE_SANDBOX_STYLE.exportFontSize;

  return {
    exportFontSize: Math.round(clampNumber(baseFontSize, DEFAULT_SUBTITLE_SANDBOX_STYLE.exportFontSize, 24, 96)),
    outlineWidth: Math.round(clampNumber(raw?.outlineWidth, DEFAULT_SUBTITLE_SANDBOX_STYLE.outlineWidth, 0, 8) * 2) / 2,
    outlineColor: normalizeHexColor(raw?.outlineColor, DEFAULT_SUBTITLE_SANDBOX_STYLE.outlineColor),
    shadowDepth: Math.round(clampNumber(raw?.shadowDepth, DEFAULT_SUBTITLE_SANDBOX_STYLE.shadowDepth, 0, 8) * 2) / 2,
    marginV: Math.round(clampNumber(raw?.marginV, DEFAULT_SUBTITLE_SANDBOX_STYLE.marginV, 0, 160)),
    opaqueBox: typeof raw?.opaqueBox === 'boolean' ? raw.opaqueBox : DEFAULT_SUBTITLE_SANDBOX_STYLE.opaqueBox,
  };
}

interface PlayerState {
  currentTimeMs: number;
  durationMs: number;
  isPlaying: boolean;
  videoSrc: string | null;
  audioSrc: string | null;
  volume: number;
  playbackRate: number;
  subtitleVisible: boolean;
  overlayMode: SubtitleOverlayMode;
  lastActiveOverlayMode: Exclude<SubtitleOverlayMode, 'off'>;
  arabicFont: string;
  fontSize: number;
  sandboxStyle: SubtitleSandboxStyle;
  sceneCutsMs: number[];
  sceneCutsMediaPath: string | null;
  visualAssEditMode: boolean;

  setCurrentTimeMs: (ms: number) => void;
  setDurationMs: (ms: number) => void;
  setIsPlaying: (playing: boolean) => void;
  setVideoSrc: (src: string | null) => void;
  setAudioSrc: (src: string | null) => void;
  setVolume: (vol: number) => void;
  setPlaybackRate: (rate: number) => void;
  setOverlayMode: (mode: SubtitleOverlayMode) => void;
  toggleSubtitleVisible: () => void;
  setArabicFont: (font: string) => void;
  setFontSize: (size: number) => void;
  updateSandboxStyle: (patch: Partial<SubtitleSandboxStyle>) => void;
  resetSandboxStyle: () => void;
  seekTo: (ms: number) => void;
  setSceneCuts: (mediaPath: string | null, cutsMs: number[]) => void;
  clearSceneCuts: () => void;
  setVisualAssEditMode: (enabled: boolean) => void;
  toggleVisualAssEditMode: () => void;
}

const PLAYER_PREFS_KEY = 'subnova_player_prefs_v1';
const EXPORT_PREFS_KEY = 'subnova_export_prefs_v2';

interface PlayerPrefs {
  volume: number;
  playbackRate: number;
  subtitleVisible: boolean;
  overlayMode?: SubtitleOverlayMode;
  lastActiveOverlayMode?: Exclude<SubtitleOverlayMode, 'off'>;
  arabicFont: string;
  fontSize: number;
  sandboxStyle?: Partial<SubtitleSandboxStyle>;
}

function loadPlayerPrefs(): Partial<PlayerPrefs> {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = localStorage.getItem(PLAYER_PREFS_KEY);
    const parsed = raw ? JSON.parse(raw) : null;
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function loadLegacyExportFontSize(): number | undefined {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return undefined;
    const raw = localStorage.getItem(EXPORT_PREFS_KEY);
    const parsed = raw ? JSON.parse(raw) : null;
    const val = parsed?.fontSize;
    if (typeof val === 'number' && !isNaN(val) && val >= 24 && val <= 96) {
      return val;
    }
    return undefined;
  } catch {
    return undefined;
  }
}

function savePlayerPrefs(prefs: PlayerPrefs) {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      localStorage.setItem(PLAYER_PREFS_KEY, JSON.stringify(prefs));
    }
  } catch {}
}

function persistState(s: PlayerState) {
  savePlayerPrefs({
    volume: s.volume,
    playbackRate: s.playbackRate,
    subtitleVisible: s.subtitleVisible,
    overlayMode: s.overlayMode,
    lastActiveOverlayMode: s.lastActiveOverlayMode,
    arabicFont: s.arabicFont,
    fontSize: s.fontSize,
    sandboxStyle: s.sandboxStyle,
  });
}

const initialPrefs = loadPlayerPrefs();
const initialOverlayMode = normalizeOverlayMode(initialPrefs.overlayMode, initialPrefs.subtitleVisible);
const initialLastActiveOverlayMode: Exclude<SubtitleOverlayMode, 'off'> =
  initialOverlayMode !== 'off'
    ? initialOverlayMode
    : initialPrefs.lastActiveOverlayMode === 'source' ||
        initialPrefs.lastActiveOverlayMode === 'bilingual' ||
        initialPrefs.lastActiveOverlayMode === 'arabic'
      ? initialPrefs.lastActiveOverlayMode
      : 'arabic';
const initialSandboxStyle = normalizeSandboxStyle(
  initialPrefs.sandboxStyle,
  loadLegacyExportFontSize()
);

export const usePlayerStore = create<PlayerState>((set, get) => ({
  currentTimeMs: 0,
  durationMs: 0,
  isPlaying: false,
  videoSrc: null,
  audioSrc: null,
  volume: clampNumber(initialPrefs.volume, 1.0, 0, 1.0),
  playbackRate: clampNumber(initialPrefs.playbackRate, 1.0, 0.25, 4.0),
  subtitleVisible: initialOverlayMode !== 'off',
  overlayMode: initialOverlayMode,
  lastActiveOverlayMode: initialLastActiveOverlayMode,
  arabicFont: normalizeStoredArabicFont(typeof initialPrefs.arabicFont === 'string' ? initialPrefs.arabicFont : undefined),
  fontSize: initialSandboxStyle.exportFontSize,
  sandboxStyle: initialSandboxStyle,
  sceneCutsMs: [],
  sceneCutsMediaPath: null,
  visualAssEditMode: false,

  setCurrentTimeMs: (ms: number) =>
    set((state) => {
      if (isNaN(ms)) return { currentTimeMs: 0 };
      const maxMs = state.durationMs > 0 ? state.durationMs : Infinity;
      return { currentTimeMs: Math.max(0, Math.min(maxMs, Math.round(ms))) };
    }),
  setDurationMs: (ms: number) =>
    set((state) => {
      const durationMs = isNaN(ms) ? 0 : Math.max(0, Math.round(ms));
      const currentTimeMs = durationMs > 0 ? Math.min(state.currentTimeMs, durationMs) : state.currentTimeMs;
      return { durationMs, currentTimeMs };
    }),
  setIsPlaying: (isPlaying: boolean) => set({ isPlaying }),
  setVideoSrc: (videoSrc: string | null) => set({ videoSrc: resolveMediaStreamUrl(videoSrc) }),
  setAudioSrc: (audioSrc: string | null) => set({ audioSrc: resolveMediaStreamUrl(audioSrc) }),
  setVolume: (volume: number) => {
    const safe = isNaN(volume) ? 1.0 : Math.max(0, Math.min(1.0, volume));
    set({ volume: safe });
    persistState(get());
  },
  setPlaybackRate: (playbackRate: number) => {
    const safe = isNaN(playbackRate) ? 1.0 : Math.max(0.25, Math.min(4.0, playbackRate));
    set({ playbackRate: safe });
    persistState(get());
  },
  setOverlayMode: (overlayMode: SubtitleOverlayMode) => {
    set((state) => ({
      overlayMode,
      subtitleVisible: overlayMode !== 'off',
      lastActiveOverlayMode: overlayMode !== 'off' ? overlayMode : state.lastActiveOverlayMode,
    }));
    persistState(get());
  },
  toggleSubtitleVisible: () => {
    set((state) => {
      if (state.overlayMode === 'off') {
        const nextMode = state.lastActiveOverlayMode || 'arabic';
        return { overlayMode: nextMode, subtitleVisible: true };
      }
      return {
        overlayMode: 'off',
        subtitleVisible: false,
        lastActiveOverlayMode: state.overlayMode,
      };
    });
    persistState(get());
  },
  setArabicFont: (arabicFont: string) => {
    set({ arabicFont });
    persistState(get());
  },
  setFontSize: (fontSize: number) => {
    const clamped = Math.round(clampNumber(fontSize, DEFAULT_SUBTITLE_EXPORT_FONT_SIZE, 24, 96));
    set((state) => ({
      fontSize: clamped,
      sandboxStyle: { ...state.sandboxStyle, exportFontSize: clamped },
    }));
    persistState(get());
  },
  updateSandboxStyle: (patch: Partial<SubtitleSandboxStyle>) => {
    set((state) => {
      const next = normalizeSandboxStyle({ ...state.sandboxStyle, ...patch });
      return {
        sandboxStyle: next,
        fontSize: next.exportFontSize,
      };
    });
    persistState(get());
  },
  resetSandboxStyle: () => {
    set({
      sandboxStyle: { ...DEFAULT_SUBTITLE_SANDBOX_STYLE },
      fontSize: DEFAULT_SUBTITLE_SANDBOX_STYLE.exportFontSize,
    });
    persistState(get());
  },
  seekTo: (ms: number) =>
    set((state) => {
      if (isNaN(ms)) return { currentTimeMs: 0 };
      const maxMs = state.durationMs > 0 ? state.durationMs : Infinity;
      return { currentTimeMs: Math.max(0, Math.min(maxMs, Math.round(ms))) };
    }),
  setSceneCuts: (mediaPath: string | null, cutsMs: number[]) =>
    set({ sceneCutsMediaPath: mediaPath, sceneCutsMs: cutsMs }),
  clearSceneCuts: () => set({ sceneCutsMediaPath: null, sceneCutsMs: [] }),
  setVisualAssEditMode: (visualAssEditMode: boolean) => set({ visualAssEditMode }),
  toggleVisualAssEditMode: () => set((state) => ({ visualAssEditMode: !state.visualAssEditMode })),
}));
