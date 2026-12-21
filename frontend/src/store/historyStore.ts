import { create } from 'zustand';
import { SubtitleCue } from '../core/types';

interface HistoryState {
  past: SubtitleCue[][];
  future: SubtitleCue[][];
  pushState: (cues: SubtitleCue[]) => void;
  pushStateDebounced: (cues: SubtitleCue[], delayMs?: number) => void;
  undo: (currentCues: SubtitleCue[]) => SubtitleCue[] | null;
  redo: (currentCues: SubtitleCue[]) => SubtitleCue[] | null;
  canUndo: boolean;
  canRedo: boolean;
  clear: () => void;
}

const MAX_HISTORY = 40;

function shallowCloneCues(cues: SubtitleCue[]): SubtitleCue[] {
  return cues.map((c) => ({ ...c }));
}

let debounceTimer: ReturnType<typeof setTimeout> | null = null;
let initialDebounceSnapshot: SubtitleCue[] | null = null;

export const useHistoryStore = create<HistoryState>((set, get) => ({
  past: [],
  future: [],
  canUndo: false,
  canRedo: false,

  pushState: (cues: SubtitleCue[]) => {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    initialDebounceSnapshot = null;
    const snapshot = shallowCloneCues(cues);
    set((state) => {
      const newPast = [...state.past, snapshot].slice(-MAX_HISTORY);
      return {
        past: newPast,
        future: [],
        canUndo: newPast.length > 0,
        canRedo: false,
      };
    });
  },

  pushStateDebounced: (cues: SubtitleCue[], delayMs = 400) => {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
    }
    // Only capture the snapshot at the start of a typing sequence
    if (!initialDebounceSnapshot) {
      initialDebounceSnapshot = shallowCloneCues(cues);
    }
    debounceTimer = setTimeout(() => {
      if (initialDebounceSnapshot) {
        const snap = initialDebounceSnapshot;
        set((state) => {
          const newPast = [...state.past, snap].slice(-MAX_HISTORY);
          return {
            past: newPast,
            future: [],
            canUndo: newPast.length > 0,
            canRedo: false,
          };
        });
      }
      debounceTimer = null;
      initialDebounceSnapshot = null;
    }, delayMs);
  },

  undo: (currentCues: SubtitleCue[]) => {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    initialDebounceSnapshot = null;
    const { past, future } = get();
    if (past.length === 0) return null;

    const previous = past[past.length - 1];
    const newPast = past.slice(0, past.length - 1);
    const newFuture = [shallowCloneCues(currentCues), ...future];

    set({
      past: newPast,
      future: newFuture,
      canUndo: newPast.length > 0,
      canRedo: true,
    });

    return previous;
  },

  redo: (currentCues: SubtitleCue[]) => {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    initialDebounceSnapshot = null;
    const { past, future } = get();
    if (future.length === 0) return null;

    const next = future[0];
    const newFuture = future.slice(1);
    const newPast = [...past, shallowCloneCues(currentCues)];

    set({
      past: newPast,
      future: newFuture,
      canUndo: true,
      canRedo: newFuture.length > 0,
    });

    return next;
  },

  clear: () => {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    initialDebounceSnapshot = null;
    set({ past: [], future: [], canUndo: false, canRedo: false });
  },
}));
