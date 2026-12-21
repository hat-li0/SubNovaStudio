import { create } from 'zustand';
import { api } from '../services/api';
import { translate } from './i18nStore';

export type TaskKind =
  | 'ingest_file'
  | 'inspect_media'
  | 'extract_track'
  | 'extract_waveform'
  | 'import_subtitles'
  | 'recognize_media'
  | 'work_research'
  | 'mux_video'
  | 'export_subtitle'
  | 'batch_scan'
  | 'qa_lint'
  | 'qa_autofix'
  | 'sync_operation'
  | 'open_project'
  | 'save_project'
  | 'ai_models';

export type TaskStatus = 'running' | 'completed' | 'failed' | 'cancelled';
export type TaskDisplayMode = 'modal' | 'background';

export interface TaskStep {
  id: string;
  label: string;
  status: 'pending' | 'running' | 'done' | 'error';
}

export interface StudioTask {
  id: string;
  kind: TaskKind;
  title: string;
  stage: string;
  filename?: string;
  percent: number | null;
  status: TaskStatus;
  mode: TaskDisplayMode;
  cancellable: boolean;
  isCancelling?: boolean;
  error?: string;
  steps?: TaskStep[];
  startedAt: number;
  finishedAt?: number;
  onCancel?: () => void;
}

export interface WsTaskProgressPayload {
  task_id: string;
  kind?: TaskKind;
  status?: TaskStatus;
  stage?: string;
  percent?: number;
  detail?: string;
  project_id?: string;
  cancellable?: boolean;
}

export function createTaskId(prefix = 'task'): string {
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

const autoDismissTimers = new Map<string, ReturnType<typeof setTimeout>>();

function clearDismissTimer(id: string) {
  const existing = autoDismissTimers.get(id);
  if (existing) {
    clearTimeout(existing);
    autoDismissTimers.delete(id);
  }
}

interface StartTaskInit {
  id?: string;
  kind: TaskKind;
  title: string;
  stage: string;
  filename?: string;
  percent?: number | null;
  mode?: TaskDisplayMode;
  cancellable?: boolean;
  steps?: TaskStep[];
  onCancel?: () => void;
}

interface TaskState {
  tasks: StudioTask[];
  startTask: (init: StartTaskInit) => string;
  updateTask: (id: string, patch: Partial<StudioTask>) => void;
  setStepStatus: (id: string, stepId: string, status: TaskStep['status']) => void;
  completeTask: (id: string, finalStage?: string, autoRemoveMs?: number) => void;
  failTask: (id: string, errorMessage: string) => void;
  markCancelled: (id: string, stage?: string) => void;
  cancelTask: (id: string) => void;
  minimizeTask: (id: string) => void;
  expandTask: (id: string) => void;
  dismissTask: (id: string) => void;
  applyWsTaskProgress: (payload: WsTaskProgressPayload) => void;
}

export const useTaskStore = create<TaskState>((set, get) => ({
  tasks: [],

  startTask: (init) => {
    const id = init.id || createTaskId(init.kind);
    clearDismissTimer(id);
    const task: StudioTask = {
      id,
      kind: init.kind,
      title: init.title,
      stage: init.stage,
      filename: init.filename,
      percent: init.percent !== undefined ? init.percent : null,
      status: 'running',
      mode: init.mode || 'modal',
      cancellable: Boolean(init.cancellable),
      isCancelling: false,
      steps: init.steps,
      startedAt: Date.now(),
      onCancel: init.onCancel,
    };
    set((s) => ({
      tasks: [...s.tasks.filter((t) => t.id !== id), task],
    }));
    return id;
  },

  updateTask: (id, patch) => {
    set((s) => ({
      tasks: s.tasks.map((t) => (t.id === id ? { ...t, ...patch } : t)),
    }));
  },

  setStepStatus: (id, stepId, status) => {
    set((s) => ({
      tasks: s.tasks.map((t) => {
        if (t.id !== id || !t.steps) return t;
        return {
          ...t,
          steps: t.steps.map((st) => (st.id === stepId ? { ...st, status } : st)),
        };
      }),
    }));
  },

  completeTask: (id, finalStage, autoRemoveMs = 1200) => {
    clearDismissTimer(id);
    if (autoRemoveMs === 0) {
      set((s) => ({ tasks: s.tasks.filter((t) => t.id !== id) }));
      return;
    }
    set((s) => ({
      tasks: s.tasks.map((t) =>
        t.id === id
          ? {
              ...t,
              status: 'completed',
              percent: 100,
              stage: finalStage || t.stage,
              cancellable: false,
              isCancelling: false,
              finishedAt: Date.now(),
              steps: t.steps?.map((st) => (st.status === 'running' || st.status === 'pending' ? { ...st, status: 'done' } : st)),
            }
          : t
      ),
    }));
    if (autoRemoveMs > 0) {
      const timer = setTimeout(() => {
        autoDismissTimers.delete(id);
        get().dismissTask(id);
      }, autoRemoveMs);
      autoDismissTimers.set(id, timer);
    }
  },

  failTask: (id, errorMessage) => {
    clearDismissTimer(id);
    set((s) => ({
      tasks: s.tasks.map((t) =>
        t.id === id
          ? {
              ...t,
              status: 'failed',
              error: errorMessage,
              cancellable: false,
              isCancelling: false,
              finishedAt: Date.now(),
              steps: t.steps?.map((st) => (st.status === 'running' ? { ...st, status: 'error' } : st)),
            }
          : t
      ),
    }));
  },

  markCancelled: (id, stage) => {
    const resolvedStage = stage ?? translate('taskCancelledDefault');
    clearDismissTimer(id);
    set((s) => ({
      tasks: s.tasks.map((t) =>
        t.id === id
          ? {
              ...t,
              status: 'cancelled',
              stage: resolvedStage,
              cancellable: false,
              isCancelling: false,
              finishedAt: Date.now(),
            }
          : t
      ),
    }));
    const timer = setTimeout(() => {
      autoDismissTimers.delete(id);
      get().dismissTask(id);
    }, 1800);
    autoDismissTimers.set(id, timer);
  },

  cancelTask: (id) => {
    const target = get().tasks.find((t) => t.id === id);
    if (!target || target.status !== 'running' || target.isCancelling) return;
    set((s) => ({
      tasks: s.tasks.map((t) => (t.id === id ? { ...t, isCancelling: true, stage: translate('taskCancellingStage') } : t)),
    }));
    try {
      target.onCancel?.();
    } catch {}
    if (target.cancellable) {
      api.cancelTask(id).catch(() => {});
    }
  },

  minimizeTask: (id) => {
    set((s) => ({
      tasks: s.tasks.map((t) => (t.id === id ? { ...t, mode: 'background' } : t)),
    }));
  },

  expandTask: (id) => {
    set((s) => ({
      tasks: s.tasks.map((t) => (t.id === id ? { ...t, mode: 'modal' } : t)),
    }));
  },

  dismissTask: (id) => {
    clearDismissTimer(id);
    set((s) => ({
      tasks: s.tasks.filter((t) => t.id !== id),
    }));
  },

  applyWsTaskProgress: (payload) => {
    if (!payload?.task_id) return;
    const existing = get().tasks.find((t) => t.id === payload.task_id);
    if (!existing) return;
    if (existing.status === 'completed' || existing.status === 'failed' || existing.status === 'cancelled') {
      return;
    }

    if (payload.status === 'cancelled') {
      get().markCancelled(payload.task_id, payload.stage || translate('taskCancelledDefault'));
      return;
    }

    set((s) => ({
      tasks: s.tasks.map((t) => {
        if (t.id !== payload.task_id) return t;
        return {
          ...t,
          stage: payload.stage ?? t.stage,
          percent: typeof payload.percent === 'number' ? payload.percent : t.percent,
          cancellable: payload.cancellable !== undefined ? payload.cancellable : t.cancellable,
        };
      }),
    }));
  },
}));
