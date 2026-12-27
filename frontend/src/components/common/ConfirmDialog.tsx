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
      className="fixed inset-0 z-[90] bg-black/75 flex items-center justify-center p-4"
      onClick={closeConfirm}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="confirm-dialog-title"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md bg-studio-elevated border border-studio-border rounded-panel overflow-hidden"
      >
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-studio-border-subtle bg-studio-surface">
          <div className="flex items-center gap-2 text-[15px] font-semibold tracking-tight text-studio-primary">
            <AlertTriangle className={`w-4 h-4 ${dialog.destructive ? 'text-status-danger' : 'text-status-warning'}`} />
            <h3 id="confirm-dialog-title">{dialog.title}</h3>
          </div>
          <button
            type="button"
            onClick={closeConfirm}
            aria-label={t('confirmCancel')}
            className="p-1.5 rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="px-5 py-4 text-sm text-studio-secondary leading-relaxed">{dialog.message}</div>
        <div className="px-5 py-3 bg-studio-surface border-t border-studio-border-subtle flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={closeConfirm}
            className="px-3.5 py-2 sm:py-1.5 rounded-control bg-studio-hover hover:bg-studio-elevated border border-studio-border text-studio-primary text-xs font-medium transition-colors"
          >
            {dialog.cancelLabel || t('confirmCancel')}
          </button>
          <button
            ref={confirmBtnRef}
            type="button"
            onClick={handleConfirm}
            className={`px-4 py-2 sm:py-1.5 rounded-control text-xs font-semibold transition-colors ${
              dialog.destructive
                ? 'bg-status-danger hover:bg-status-danger/90 text-white'
                : 'bg-accent-primary hover:bg-accent-hover text-accent-ink'
            }`}
          >
            {dialog.confirmLabel || t('confirmProceed')}
          </button>
        </div>
      </div>
    </div>
  );
};
