import React, { useEffect, useState } from 'react';
import {
  useTaskStore,
  StudioTask,
  TaskKind,
} from '../../store/taskStore';
import { useI18nStore } from '../../store/i18nStore';
import {
  Loader2,
  CheckCircle2,
  AlertCircle,
  XCircle,
  Minimize2,
  Maximize2,
  X,
  Film,
  FileText,
  Music,
  Sparkles,
  Layers,
  ShieldCheck,
  Sliders,
  FolderOpen,
  Save,
  Download,
  Cpu,
} from 'lucide-react';

function getTaskIcon(kind: TaskKind) {
  switch (kind) {
    case 'ingest_file':
    case 'inspect_media':
    case 'mux_video':
      return Film;
    case 'extract_track':
    case 'import_subtitles':
      return FileText;
    case 'extract_waveform':
      return Music;
    case 'recognize_media':
      return Sparkles;
    case 'batch_scan':
      return Layers;
    case 'qa_lint':
    case 'qa_autofix':
      return ShieldCheck;
    case 'sync_operation':
      return Sliders;
    case 'open_project':
      return FolderOpen;
    case 'save_project':
      return Save;
    case 'export_subtitle':
      return Download;
    case 'ai_models':
      return Cpu;
    default:
      return Loader2;
  }
}

function formatElapsed(startedAt: number, finishedAt?: number): string {
  const end = finishedAt || Date.now();
  const secs = Math.max(0, Math.floor((end - startedAt) / 1000));
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
}

export const TaskProgressCenter: React.FC = () => {
  const tasks = useTaskStore((s) => s.tasks);
  const minimizeTask = useTaskStore((s) => s.minimizeTask);
  const expandTask = useTaskStore((s) => s.expandTask);
  const cancelTask = useTaskStore((s) => s.cancelTask);
  const dismissTask = useTaskStore((s) => s.dismissTask);
  const t = useI18nStore((s) => s.t);

  const [, setTick] = useState(0);
  const hasRunning = tasks.some((tk) => tk.status === 'running');

  useEffect(() => {
    if (!hasRunning) return;
    const timer = setInterval(() => setTick((v) => v + 1), 1000);
    return () => clearInterval(timer);
  }, [hasRunning]);

  const modalTask: StudioTask | undefined =
    tasks.find((tk) => tk.mode === 'modal' && tk.status === 'running') ||
    tasks.find((tk) => tk.mode === 'modal');

  const backgroundTasks = tasks.filter((tk) => tk.mode === 'background');

  return (
    <>
      {/* Centered Modal Progress Window */}
      {modalTask && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby="task-progress-modal-title"
          className="fixed inset-0 z-[70] bg-black/75 flex items-center justify-center p-4"
        >
          <div className="bg-studio-elevated border border-studio-border rounded-panel w-full max-w-md overflow-hidden flex flex-col">
            {/* Header */}
            <div className="flex items-center justify-between px-5 py-3.5 border-b border-studio-border-subtle bg-studio-surface">
              <div className="flex items-center gap-2.5 min-w-0">
                {(() => {
                  const Icon = getTaskIcon(modalTask.kind);
                  return (
                    <div className="w-8 h-8 rounded-control bg-accent-soft border border-accent-primary/30 flex items-center justify-center text-accent-primary shrink-0">
                      {modalTask.status === 'running' ? (
                        <Loader2 className="w-4 h-4 animate-spin" />
                      ) : modalTask.status === 'completed' ? (
                        <CheckCircle2 className="w-4 h-4 text-status-success" />
                      ) : modalTask.status === 'failed' ? (
                        <AlertCircle className="w-4 h-4 text-status-danger" />
                      ) : (
                        <Icon className="w-4 h-4" />
                      )}
                    </div>
                  );
                })()}
                <div className="flex flex-col min-w-0">
                  <h3 id="task-progress-modal-title" className="text-[15px] font-semibold tracking-tight text-studio-primary truncate">
                    {modalTask.title}
                  </h3>
                  <span className="text-xs text-studio-secondary font-mono tabular-nums ltr-isolated" dir="ltr">
                    {t('elapsedTime')}: {formatElapsed(modalTask.startedAt, modalTask.finishedAt)}
                  </span>
                </div>
              </div>
              {modalTask.status !== 'running' && (
                <button
                  type="button"
                  onClick={() => dismissTask(modalTask.id)}
                  className="p-1.5 rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
                  aria-label={t('closeBtn')}
                >
                  <X className="w-4 h-4" />
                </button>
              )}
            </div>

            {/* Body */}
            <div className="p-5 flex flex-col gap-3.5 text-xs">
              {modalTask.filename && (
                <div
                  dir="ltr"
                  className="px-2.5 py-1.5 rounded-control bg-studio-canvas border border-studio-border-subtle font-mono text-xs text-studio-secondary truncate ltr-isolated text-start"
                >
                  {modalTask.filename}
                </div>
              )}

              {/* Stage + Percent */}
              <div className="flex items-center justify-between gap-2">
                <span className="text-studio-primary font-medium truncate">{modalTask.stage}</span>
                <span dir="ltr" className="font-mono text-xs text-accent-primary font-semibold shrink-0 ltr-isolated tabular-nums">
                  {modalTask.percent !== null ? `${Math.round(modalTask.percent)}%` : t('inProgress')}
                </span>
              </div>

              {/* Progress Bar */}
              <div className="w-full h-2 rounded-full bg-studio-hover overflow-hidden border border-studio-border-subtle">
                {modalTask.percent !== null ? (
                  <div
                    style={{ width: `${Math.min(100, Math.max(0, modalTask.percent))}%` }}
                    className={`h-full transition-[width] duration-200 rounded-full ${
                      modalTask.status === 'failed'
                        ? 'bg-status-danger'
                        : modalTask.status === 'completed'
                        ? 'bg-status-success'
                        : 'bg-accent-primary'
                    }`}
                  />
                ) : (
                  <div className="h-full rounded-full bg-accent-primary subnova-indeterminate-bar" />
                )}
              </div>

              {/* Multi-step checklist */}
              {modalTask.steps && modalTask.steps.length > 0 && (
                <div className="flex flex-col gap-1.5 pt-1 border-t border-obsidian-border/60">
                  {modalTask.steps.map((st) => (
                    <div key={st.id} className="flex items-center gap-2 text-[11px]">
                      {st.status === 'done' ? (
                        <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                      ) : st.status === 'running' ? (
                        <Loader2 className="w-3.5 h-3.5 text-brand-primary animate-spin shrink-0" />
                      ) : st.status === 'error' ? (
                        <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                      ) : (
                        <span className="w-3.5 h-3.5 flex items-center justify-center shrink-0">
                          <span className="w-1.5 h-1.5 rounded-full bg-slate-600" />
                        </span>
                      )}
                      <span
                        className={
                          st.status === 'done'
                            ? 'text-studio-secondary'
                            : st.status === 'running'
                            ? 'text-studio-primary font-semibold'
                            : st.status === 'error'
                            ? 'text-rose-300'
                            : 'text-studio-muted'
                        }
                      >
                        {st.label}
                      </span>
                    </div>
                  ))}
                </div>
              )}

              {/* Error banner */}
              {modalTask.status === 'failed' && modalTask.error && (
                <div className="p-2.5 rounded-lg bg-rose-950/70 border border-rose-800/60 text-status-danger text-[11px] flex items-start gap-2">
                  <AlertCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
                  <span className="break-words">{modalTask.error}</span>
                </div>
              )}
            </div>

            {/* Footer */}
            <div className="px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30 flex items-center justify-end gap-2">
              {modalTask.status === 'running' ? (
                <>
                  <button
                    type="button"
                    onClick={() => minimizeTask(modalTask.id)}
                    className="px-3 py-1.5 rounded-lg bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary text-xs font-medium flex items-center gap-1.5 transition-colors"
                  >
                    <Minimize2 className="w-3.5 h-3.5 text-signal-cyan" />
                    <span>{t('runInBackground')}</span>
                  </button>
                  {modalTask.cancellable && (
                    <button
                      type="button"
                      onClick={() => cancelTask(modalTask.id)}
                      disabled={modalTask.isCancelling}
                      className="px-3 py-1.5 rounded-lg bg-rose-950/70 hover:bg-rose-900/80 disabled:opacity-50 border border-rose-800/50 text-status-danger text-xs font-medium flex items-center gap-1.5 transition-colors"
                    >
                      <XCircle className="w-3.5 h-3.5" />
                      <span>{modalTask.isCancelling ? t('cancellingTask') : t('cancelTask')}</span>
                    </button>
                  )}
                </>
              ) : (
                <button
                  type="button"
                  onClick={() => dismissTask(modalTask.id)}
                  className="px-4 py-1.5 rounded-control bg-accent-primary hover:bg-accent-hover text-accent-ink font-semibold text-xs transition-colors"
                >
                  {t('closeBtn')}
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Background Tasks Floating Dock (bottom-start, opposite ToastContainer at bottom-end) */}
      {backgroundTasks.length > 0 && (
        <div
          aria-live="polite"
          className="fixed bottom-4 start-4 z-[65] max-w-xs w-full pointer-events-none flex flex-col gap-2"
        >
          {backgroundTasks.map((task) => {
            const Icon = getTaskIcon(task.kind);
            return (
              <div
                key={task.id}
                className="pointer-events-auto bg-studio-elevated border border-studio-border rounded-panel p-3 flex flex-col gap-2 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 min-w-0">
                    {task.status === 'running' ? (
                      <Loader2 className="w-3.5 h-3.5 text-brand-primary animate-spin shrink-0" />
                    ) : task.status === 'completed' ? (
                      <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                    ) : task.status === 'failed' ? (
                      <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                    ) : (
                      <Icon className="w-3.5 h-3.5 text-studio-secondary shrink-0" />
                    )}
                    <span className="font-semibold text-studio-primary truncate">{task.title}</span>
                  </div>

                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      onClick={() => expandTask(task.id)}
                      title={t('expandTask')}
                      className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary transition-colors"
                    >
                      <Maximize2 className="w-3 h-3" />
                    </button>
                    {task.status === 'running' && task.cancellable ? (
                      <button
                        type="button"
                        onClick={() => cancelTask(task.id)}
                        disabled={task.isCancelling}
                        title={t('cancelTask')}
                        className="p-1 rounded hover:bg-rose-950/60 text-studio-secondary hover:text-rose-300 transition-colors"
                      >
                        <XCircle className="w-3 h-3" />
                      </button>
                    ) : task.status !== 'running' ? (
                      <button
                        type="button"
                        onClick={() => dismissTask(task.id)}
                        title={t('closeBtn')}
                        className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary transition-colors"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    ) : null}
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 text-[11px] text-studio-secondary">
                  <span className="truncate">{task.error || task.stage}</span>
                  {task.percent !== null && (
                    <span className="font-mono text-[10px] text-brand-primary shrink-0 ltr-isolated">
                      {Math.round(task.percent)}%
                    </span>
                  )}
                </div>

                <div className="w-full h-1.5 rounded-full bg-studio-hover overflow-hidden">
                  {task.percent !== null ? (
                    <div
                      style={{ width: `${Math.min(100, Math.max(0, task.percent))}%` }}
                      className={`h-full transition-[width] duration-200 rounded-full ${
                        task.status === 'failed'
                          ? 'bg-status-danger'
                          : task.status === 'completed'
                          ? 'bg-status-success'
                          : 'bg-accent-primary'
                      }`}
                    />
                  ) : (
                    <div className="h-full rounded-full bg-accent-primary subnova-indeterminate-bar" />
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </>
  );
};
