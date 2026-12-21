import React from 'react';
import { useToastStore } from '../../store/toastStore';
import { CheckCircle2, AlertCircle, AlertTriangle, Info, X } from 'lucide-react';

export const ToastContainer: React.FC = () => {
  const toasts = useToastStore((s) => s.toasts);
  const removeToast = useToastStore((s) => s.removeToast);

  if (toasts.length === 0) return null;

  return (
    <div
      aria-live="polite"
      aria-atomic="false"
      className="fixed bottom-4 end-4 z-[80] flex flex-col gap-2 max-w-sm w-full pointer-events-none"
    >
      {toasts.map((toast) => {
        const styles = {
          success: 'bg-emerald-950/95 border-emerald-700/70 text-emerald-100',
          error: 'bg-rose-950/95 border-rose-700/70 text-rose-100',
          warning: 'bg-amber-950/95 border-amber-700/70 text-amber-100',
          info: 'bg-obsidian-card/95 border-obsidian-subtle text-slate-100',
        }[toast.type];

        const Icon = {
          success: CheckCircle2,
          error: AlertCircle,
          warning: AlertTriangle,
          info: Info,
        }[toast.type];

        const iconColor = {
          success: 'text-emerald-400',
          error: 'text-rose-400',
          warning: 'text-amber-400',
          info: 'text-signal-cyan',
        }[toast.type];

        return (
          <div
            key={toast.id}
            role={toast.type === 'error' ? 'alert' : 'status'}
            className={`pointer-events-auto flex items-start gap-2.5 px-3.5 py-2.5 rounded-lg border shadow-2xl text-xs ${styles}`}
          >
            <Icon className={`w-4 h-4 shrink-0 mt-0.5 ${iconColor}`} />
            <div className="flex-1 leading-relaxed whitespace-pre-line break-words min-w-0">
              {toast.message.split('\n').map((line, idx) => {
                const isPath = /^(?:[A-Za-z]:[\\/]|\/|\\\\)/.test(line.trim()) || (line.includes('\\') && /\.[a-z0-9]{2,5}$/i.test(line.trim()));
                return isPath ? (
                  <div
                    key={idx}
                    dir="ltr"
                    style={{ unicodeBidi: 'isolate' }}
                    className="mt-1 font-mono text-[11px] bg-black/25 px-2 py-1 rounded break-all select-all text-left"
                  >
                    {line}
                  </div>
                ) : (
                  <div key={idx} className="break-words">
                    {line}
                  </div>
                );
              })}
            </div>
            {toast.actionLabel && toast.onAction && (
              <button
                type="button"
                onClick={() => {
                  toast.onAction?.();
                  removeToast(toast.id);
                }}
                className="px-2 py-0.5 rounded bg-white/10 hover:bg-white/20 text-[11px] font-semibold shrink-0 transition-colors"
              >
                {toast.actionLabel}
              </button>
            )}
            <button
              type="button"
              onClick={() => removeToast(toast.id)}
              aria-label="Close notification"
              className="p-0.5 rounded hover:bg-white/10 opacity-75 hover:opacity-100 shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
};
