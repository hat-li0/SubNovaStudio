import React, { useEffect, useRef } from 'react';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { AlertTriangle, X } from 'lucide-react';

export const ConfirmDialog: React.FC = () => {
  const dialog = useToastStore((s) => s.confirmDialog);
  const closeConfirm = useToastStore((s) => s.closeConfirm);
  const t = useI18nStore((s) => s.t);
  const confirmBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!dialog) return;
    confirmBtnRef.current?.focus();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeConfirm();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [dialog, closeConfirm]);

  if (!dialog) return null;

  const handleConfirm = async () => {
    const fn = dialog.onConfirm;
    closeConfirm();
    await fn();
  };

  return (
    <div
      className="fixed inset-0 z-[90] bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={closeConfirm}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="confirm-dialog-title"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl overflow-hidden"
      >
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-hover/60">
          <div className="flex items-center gap-2 text-sm font-bold text-slate-100">
            <AlertTriangle className={`w-4 h-4 ${dialog.destructive ? 'text-rose-400' : 'text-amber-400'}`} />
            <h3 id="confirm-dialog-title">{dialog.title}</h3>
          </div>
          <button
            type="button"
            onClick={closeConfirm}
            aria-label={t('confirmCancel')}
            className="p-1 rounded text-slate-400 hover:text-white hover:bg-obsidian-hover"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="px-5 py-4 text-xs text-slate-300 leading-relaxed">{dialog.message}</div>
        <div className="px-5 py-3 bg-obsidian-canvas/60 border-t border-obsidian-border flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={closeConfirm}
            className="px-3.5 py-1.5 rounded-lg bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-slate-200 text-xs font-medium transition-colors"
          >
            {dialog.cancelLabel || t('confirmCancel')}
          </button>
          <button
            ref={confirmBtnRef}
            type="button"
            onClick={handleConfirm}
            className={`px-4 py-1.5 rounded-lg text-xs font-semibold transition-colors ${
              dialog.destructive
                ? 'bg-rose-600 hover:bg-rose-500 text-white'
                : 'bg-brand-primary hover:bg-brand-hover text-slate-950'
            }`}
          >
            {dialog.confirmLabel || t('confirmProceed')}
          </button>
        </div>
      </div>
    </div>
  );
};
