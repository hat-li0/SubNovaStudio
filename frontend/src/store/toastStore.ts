import { create } from 'zustand';

export type ToastType = 'info' | 'success' | 'warning' | 'error';

export interface ToastItem {
  id: string;
  type: ToastType;
  message: string;
  actionLabel?: string;
  onAction?: () => void;
}

interface ConfirmOptions {
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
  onConfirm: () => void | Promise<void>;
}

interface UIFeedbackState {
  toasts: ToastItem[];
  confirmDialog: ConfirmOptions | null;
  addToast: (type: ToastType, message: string, options?: { actionLabel?: string; onAction?: () => void; durationMs?: number }) => void;
  removeToast: (id: string) => void;
  requestConfirm: (options: ConfirmOptions) => void;
  closeConfirm: () => void;
}

export const useToastStore = create<UIFeedbackState>((set, get) => ({
  toasts: [],
  confirmDialog: null,

  addToast: (type, message, options) => {
    const id = `${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    set((s) => ({
      toasts: [...s.toasts.slice(-4), { id, type, message, actionLabel: options?.actionLabel, onAction: options?.onAction }],
    }));
    const ttl = options?.durationMs ?? (type === 'error' ? 6500 : 4000);
    if (ttl > 0) {
      setTimeout(() => {
        get().removeToast(id);
      }, ttl);
    }
  },

  removeToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  requestConfirm: (options) => set({ confirmDialog: options }),
  closeConfirm: () => set({ confirmDialog: null }),
}));
