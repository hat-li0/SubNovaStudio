import { create } from 'zustand';

export type SupportTriggerReason = 'manual' | 'exports' | 'translation';

const STORAGE_KEY = 'subnova_support_state_v1';
const SNOOZE_DURATION_MS = 14 * 24 * 60 * 60 * 1000;
const SNOOZE_EXPORT_DELTA = 10;
const MIN_EXPORTS_FOR_PROMPT = 3;
const MIN_TRANSLATIONS_FOR_PROMPT = 1;

interface PersistedSupportState {
  exportCount: number;
  completedTranslationCount: number;
  dismissedForever: boolean;
  supported: boolean;
  snoozedUntilMs: number;
  snoozedUntilExportCount: number;
}

const DEFAULT_PERSISTED: PersistedSupportState = {
  exportCount: 0,
  completedTranslationCount: 0,
  dismissedForever: false,
  supported: false,
  snoozedUntilMs: 0,
  snoozedUntilExportCount: 0,
};

function loadPersistedState(): PersistedSupportState {
  if (typeof window === 'undefined') return { ...DEFAULT_PERSISTED };
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return { ...DEFAULT_PERSISTED };
    const parsed = JSON.parse(raw) as Partial<PersistedSupportState>;
    return {
      exportCount: typeof parsed.exportCount === 'number' && Number.isFinite(parsed.exportCount) ? Math.max(0, Math.floor(parsed.exportCount)) : 0,
      completedTranslationCount:
        typeof parsed.completedTranslationCount === 'number' && Number.isFinite(parsed.completedTranslationCount)
          ? Math.max(0, Math.floor(parsed.completedTranslationCount))
          : 0,
      dismissedForever: Boolean(parsed.dismissedForever),
      supported: Boolean(parsed.supported),
      snoozedUntilMs: typeof parsed.snoozedUntilMs === 'number' && Number.isFinite(parsed.snoozedUntilMs) ? parsed.snoozedUntilMs : 0,
      snoozedUntilExportCount:
        typeof parsed.snoozedUntilExportCount === 'number' && Number.isFinite(parsed.snoozedUntilExportCount)
          ? parsed.snoozedUntilExportCount
          : 0,
    };
  } catch {
    return { ...DEFAULT_PERSISTED };
  }
}

function savePersistedState(state: PersistedSupportState): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        exportCount: state.exportCount,
        completedTranslationCount: state.completedTranslationCount,
        dismissedForever: state.dismissedForever,
        supported: state.supported,
        snoozedUntilMs: state.snoozedUntilMs,
        snoozedUntilExportCount: state.snoozedUntilExportCount,
      })
    );
  } catch {
    // Ignore storage quota or private browsing errors
  }
}

interface SupportState extends PersistedSupportState {
  isModalOpen: boolean;
  triggerReason: SupportTriggerReason;
  openModal: (reason?: SupportTriggerReason) => void;
  closeModal: () => void;
  recordExportSuccess: () => void;
  recordTranslationSuccess: () => void;
  remindLater: () => void;
  dontShowAgain: () => void;
  markSupported: () => void;
  canAutoPrompt: () => boolean;
}

const initialPersisted = loadPersistedState();

export const useSupportStore = create<SupportState>((set, get) => ({
  ...initialPersisted,
  isModalOpen: false,
  triggerReason: 'manual',

  openModal: (reason = 'manual') => {
    set({ isModalOpen: true, triggerReason: reason });
  },

  closeModal: () => {
    set({ isModalOpen: false });
  },

  recordExportSuccess: () => {
    const next: PersistedSupportState = {
      exportCount: get().exportCount + 1,
      completedTranslationCount: get().completedTranslationCount,
      dismissedForever: get().dismissedForever,
      supported: get().supported,
      snoozedUntilMs: get().snoozedUntilMs,
      snoozedUntilExportCount: get().snoozedUntilExportCount,
    };
    savePersistedState(next);
    set({ exportCount: next.exportCount });
  },

  recordTranslationSuccess: () => {
    const next: PersistedSupportState = {
      exportCount: get().exportCount,
      completedTranslationCount: get().completedTranslationCount + 1,
      dismissedForever: get().dismissedForever,
      supported: get().supported,
      snoozedUntilMs: get().snoozedUntilMs,
      snoozedUntilExportCount: get().snoozedUntilExportCount,
    };
    savePersistedState(next);
    set({ completedTranslationCount: next.completedTranslationCount });
  },

  remindLater: () => {
    const s = get();
    const next: PersistedSupportState = {
      exportCount: s.exportCount,
      completedTranslationCount: s.completedTranslationCount,
      dismissedForever: s.dismissedForever,
      supported: s.supported,
      snoozedUntilMs: Date.now() + SNOOZE_DURATION_MS,
      snoozedUntilExportCount: s.exportCount + SNOOZE_EXPORT_DELTA,
    };
    savePersistedState(next);
    set({
      snoozedUntilMs: next.snoozedUntilMs,
      snoozedUntilExportCount: next.snoozedUntilExportCount,
      isModalOpen: false,
    });
  },

  dontShowAgain: () => {
    const s = get();
    const next: PersistedSupportState = {
      exportCount: s.exportCount,
      completedTranslationCount: s.completedTranslationCount,
      dismissedForever: true,
      supported: s.supported,
      snoozedUntilMs: s.snoozedUntilMs,
      snoozedUntilExportCount: s.snoozedUntilExportCount,
    };
    savePersistedState(next);
    set({ dismissedForever: true, isModalOpen: false });
  },

  markSupported: () => {
    const s = get();
    const next: PersistedSupportState = {
      exportCount: s.exportCount,
      completedTranslationCount: s.completedTranslationCount,
      dismissedForever: s.dismissedForever,
      supported: true,
      snoozedUntilMs: s.snoozedUntilMs,
      snoozedUntilExportCount: s.snoozedUntilExportCount,
    };
    savePersistedState(next);
    set({ supported: true, isModalOpen: false });
  },

  canAutoPrompt: () => {
    const s = get();
    if (s.dismissedForever || s.supported || s.isModalOpen) return false;
    if (Date.now() < s.snoozedUntilMs && s.exportCount < s.snoozedUntilExportCount) {
      return false;
    }
    return s.exportCount >= MIN_EXPORTS_FOR_PROMPT || s.completedTranslationCount >= MIN_TRANSLATIONS_FOR_PROMPT;
  },
}));
