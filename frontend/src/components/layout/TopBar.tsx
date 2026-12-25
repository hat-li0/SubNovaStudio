import React, { useEffect, useState } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { useHistoryStore } from '../../store/historyStore';
import { useBatchStore } from '../../store/batchStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { api } from '../../services/api';
import { SystemHealth } from '../../core/types';
import {
  Clapperboard,
  Undo2,
  Redo2,
  Download,
  Settings,
  Save,
  CheckCircle2,
  AlertCircle,
  Cpu,
  Layers,
  Search,
  Languages,
  Maximize2,
  Minimize2,
  Loader2,
  Eraser,
  History,
  BookOpen,
  Mic,
  Heart,
} from 'lucide-react';
import { formatUserError } from '../../core/errorFormatter';

interface Props {
  onOpenCommandPalette: () => void;
  onOpenExportModal: () => void;
  onOpenSettingsModal: () => void;
  onOpenProjectsHub: () => void;
  onOpenBatchModal: () => void;
  onOpenSeriesBibleModal: () => void;
  onOpenSnapshotsModal: () => void;
  onOpenWhisperModal: () => void;
  onOpenSupportModal: () => void;
  focusMode: boolean;
  onToggleFocusMode: () => void;
}

export const TopBar: React.FC<Props> = ({
  onOpenCommandPalette,
  onOpenExportModal,
  onOpenSettingsModal,
  onOpenProjectsHub,
  onOpenBatchModal,
  onOpenSeriesBibleModal,
  onOpenSnapshotsModal,
  onOpenWhisperModal,
  onOpenSupportModal,
  focusMode,
  onToggleFocusMode,
}) => {
  const currentProjectId = useProjectStore((s) => s.currentProject?.id);
  const currentProjectName = useProjectStore((s) => s.currentProject?.name);
  const currentProjectSeriesBibleId = useProjectStore((s) => s.currentProject?.series_bible_id);
  const activeJob = useProjectStore((s) => s.activeJob);
  const isSaving = useProjectStore((s) => s.isSaving);
  const isDirty = useProjectStore((s) => s.isDirty);
  const saveCurrentProject = useProjectStore((s) => s.saveCurrentProject);
  const cuesCount = useProjectStore((s) => s.cues.length);
  const canUndo = useHistoryStore((s) => s.canUndo);
  const canRedo = useHistoryStore((s) => s.canRedo);
  const undo = useHistoryStore((s) => s.undo);
  const redo = useHistoryStore((s) => s.redo);
  const activeBatch = useBatchStore((s) => s.activeJob);
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);
  const toggleLocale = useI18nStore((s) => s.toggleLocale);
  const addToast = useToastStore((s) => s.addToast);
  const runningTasks = useTaskStore((s) => s.tasks.filter((tk) => tk.status === 'running'));

  const [health, setHealth] = useState<SystemHealth | null>(null);
  const [isClearingCache, setIsClearingCache] = useState(false);

  useEffect(() => {
    const fetchHealth = () => {
      api.getHealth().then(setHealth).catch(() => {});
    };
    let timer: ReturnType<typeof setInterval> | null = null;
    const stopPolling = () => {
      if (timer) {
        clearInterval(timer);
        timer = null;
      }
    };
    const startPolling = () => {
      if (timer || document.hidden) return;
      timer = setInterval(fetchHealth, 30000);
    };
    const handleVisibilityChange = () => {
      if (document.hidden) {
        stopPolling();
      } else {
        fetchHealth();
        startPolling();
      }
    };
    if (!document.hidden) {
      fetchHealth();
      startPolling();
    }
    window.addEventListener('subnova-health-refresh', fetchHealth);
    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => {
      window.removeEventListener('subnova-health-refresh', fetchHealth);
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      stopPolling();
    };
  }, []);

  useEffect(() => {
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      if (isDirty || isSaving) {
        e.preventDefault();
        e.returnValue = '';
      }
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => window.removeEventListener('beforeunload', handleBeforeUnload);
  }, [isDirty, isSaving]);

  const handleUndo = () => {
    const prevCues = undo(useProjectStore.getState().cues);
    if (prevCues) {
      useProjectStore.getState().setCues(prevCues, false);
      useProjectStore.getState().saveCurrentProject().catch(() => {});
    }
  };

  const handleRedo = () => {
    const nextCues = redo(useProjectStore.getState().cues);
    if (nextCues) {
      useProjectStore.getState().setCues(nextCues, false);
      useProjectStore.getState().saveCurrentProject().catch(() => {});
    }
  };

  const handleManualSave = async () => {
    const taskId = createTaskId('save');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'save_project',
      title: t('topBarSavingTitle'),
      stage: t('topBarSavingStage'),
      percent: null,
      mode: 'background',
      cancellable: false,
    });
    try {
      window.dispatchEvent(new CustomEvent('subnova-commit-active-edit'));
      const saved = await saveCurrentProject();
      useTaskStore.getState().completeTask(taskId, t('saved'), 600);
      if (saved) {
        addToast('success', t('saved'));
      }
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e?.message || t('localAiSaveFailed'));
      addToast('error', e?.message || t('localAiSaveFailed'));
    }
  };

  const isLocalAiOnline =
    health?.local_ai?.ollama_running || health?.local_ai?.lmstudio_running;
  const isLmStudioAuthRequired =
    Boolean(health?.local_ai?.lmstudio_running && health?.local_ai?.lmstudio_auth_required && !health?.local_ai?.ollama_running);
  const isBatchActive = activeBatch && (activeBatch.status === 'running' || activeBatch.status === 'paused');
  const isJobRunning = activeJob?.status === 'running';
  const canClearCache = Boolean(currentProjectId) && !isJobRunning && !isClearingCache;

  const handleClearSessionCache = async () => {
    if (!currentProjectId || !canClearCache) return;
    setIsClearingCache(true);
    try {
      const res = await api.clearSessionCache(currentProjectId);
      if (res.entries_removed > 0) {
        addToast('success', `${t('cacheClearedEntries')} (${res.entries_removed} ${t('cacheEntriesUnit')})`);
      } else {
        addToast('info', t('cacheAlreadyEmpty'));
      }
    } catch (e: any) {
      addToast('error', formatUserError(e));
    } finally {
      setIsClearingCache(false);
    }
  };

  return (
    <header className="h-12 bg-obsidian-canvas border-b border-obsidian-border px-3 flex items-center justify-between gap-2 select-none shrink-0">
      {/* Start: Brand, Project Switcher & Telemetry */}
      <div className="flex items-center gap-2.5 min-w-0">
        <button
          type="button"
          onClick={onOpenProjectsHub}
          className="flex items-center gap-2 group shrink-0"
          aria-label={t('openProjectsHub')}
        >
          <div className="w-7 h-7 rounded-lg bg-brand-primary flex items-center justify-center shadow-md shadow-brand-primary/25 text-slate-950">
            <Clapperboard className="w-4 h-4" />
          </div>
          <span className="font-bold text-sm tracking-tight text-white group-hover:text-brand-primary transition-colors hidden sm:inline">
            {t('appTitle')}
          </span>
        </button>

        <div className="h-4 w-px bg-obsidian-border shrink-0" />

        <button
          type="button"
          onClick={onOpenProjectsHub}
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-xs text-slate-200 transition-colors max-w-[150px] lg:max-w-[220px]"
        >
          <span className="font-medium truncate">
            {currentProjectName || t('untitledProject')}
          </span>
          <span className="text-[10px] text-slate-400 font-mono ltr-isolated shrink-0">
            ({cuesCount})
          </span>
        </button>

        {/* System Health Indicators */}
        <div className="hidden lg:flex items-center gap-1.5">
          <div
            className={`flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] border ${
              health?.ffmpeg?.available
                ? 'bg-emerald-950/40 border-emerald-800/40 text-emerald-400'
                : 'bg-rose-950/40 border-rose-800/40 text-rose-400'
            }`}
            title={health?.ffmpeg?.version}
          >
            {health?.ffmpeg?.available ? <CheckCircle2 className="w-2.5 h-2.5" /> : <AlertCircle className="w-2.5 h-2.5" />}
            <span>{health?.ffmpeg?.available ? t('ffmpegReady') : t('ffmpegMissing')}</span>
          </div>

          <button
            type="button"
            onClick={() => { if (isLmStudioAuthRequired) onOpenSettingsModal(); }}
            className={`flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] border ${
              isLmStudioAuthRequired
                ? 'bg-amber-950/40 border-amber-600/50 text-amber-300 hover:bg-amber-900/40 cursor-pointer'
                : isLocalAiOnline
                ? 'bg-cyan-950/40 border-signal-cyan/40 text-signal-cyan'
                : 'bg-obsidian-card border-obsidian-border text-slate-500'
            }`}
            title={isLmStudioAuthRequired ? t('topBarLmStudioAuthTooltip') : undefined}
          >
            <Cpu className="w-2.5 h-2.5" />
            <span>
              {isLmStudioAuthRequired
                ? (locale === 'ar' ? 'LM Studio (مطلوب توثيق)' : 'LM Studio (Auth)')
                : isLocalAiOnline
                ? t('localAiOn')
                : t('localAiOff')}
            </span>
          </button>
        </div>
      </div>

      {/* Center: Command Palette & Live Batch Mini Pill */}
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={onOpenCommandPalette}
          className="hidden md:flex items-center gap-2 px-3 py-1.5 rounded-lg bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-slate-400 text-xs transition-colors"
        >
          <Search className="w-3.5 h-3.5" />
          <span>{t('commandPalette')}</span>
          <kbd className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border text-[10px] font-mono text-slate-300 ltr-isolated">
            Ctrl+K
          </kbd>
        </button>

        {isBatchActive && (
          <button
            type="button"
            onClick={onOpenBatchModal}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-signal-cyan/15 border border-signal-cyan/40 text-signal-cyan text-[11px] font-mono ltr-isolated"
          >
            <Loader2 className="w-3 h-3 animate-spin" />
            <span>
              {activeBatch.completed_episodes}/{activeBatch.total_episodes}
            </span>
          </button>
        )}

        {runningTasks.length > 0 && (
          <button
            type="button"
            onClick={() => useTaskStore.getState().expandTask(runningTasks[0].id)}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-brand-primary/15 border border-brand-primary/40 text-brand-primary text-[11px] font-medium hover:bg-brand-primary/25 transition-colors max-w-[220px]"
            title={t('expandTask')}
          >
            <Loader2 className="w-3 h-3 animate-spin shrink-0" />
            <span className="truncate">
              {runningTasks.length > 1
                ? `${runningTasks.length} ${t('backgroundTasks')}`
                : runningTasks[0].title}
            </span>
            {runningTasks[0].percent !== null && (
              <span className="font-mono text-[10px] shrink-0 ltr-isolated">
                {Math.round(runningTasks[0].percent)}%
              </span>
            )}
          </button>
        )}
      </div>

      {/* End: Studio Controls */}
      <div className="flex items-center gap-1.5 shrink-0">
        {/* Undo / Redo */}
        <div className="flex items-center gap-0.5 bg-obsidian-card p-0.5 rounded-md border border-obsidian-border">
          <button
            type="button"
            onClick={handleUndo}
            disabled={!canUndo}
            aria-label={t('undo')}
            title={`${t('undo')} (Ctrl+Z)`}
            className="p-1.5 rounded hover:bg-obsidian-hover disabled:opacity-30 text-slate-300 transition-colors"
          >
            <Undo2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={handleRedo}
            disabled={!canRedo}
            aria-label={t('redo')}
            title={`${t('redo')} (Ctrl+Y)`}
            className="p-1.5 rounded hover:bg-obsidian-hover disabled:opacity-30 text-slate-300 transition-colors"
          >
            <Redo2 className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Save Status Telemetry */}
        <button
          type="button"
          onClick={handleManualSave}
          disabled={isSaving}
          title={`${t('save')} (Ctrl+S)`}
          className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border text-xs transition-colors ${
            isDirty
              ? 'bg-amber-950/40 border-brand-primary/60 text-brand-primary'
              : 'bg-obsidian-card hover:bg-obsidian-hover border-obsidian-border text-slate-200'
          }`}
        >
          <Save className="w-3.5 h-3.5" />
          <span className="hidden sm:inline">
            {isSaving ? t('saving') : isDirty ? t('unsaved') : t('saved')}
          </span>
        </button>

        {/* Clear Current Session Cache */}
        <button
          type="button"
          onClick={handleClearSessionCache}
          disabled={!canClearCache}
          aria-label={t('clearSessionCache')}
          title={t('clearSessionCacheTooltip')}
          className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-obsidian-card hover:bg-obsidian-hover disabled:opacity-40 disabled:cursor-not-allowed border border-obsidian-border text-slate-200 text-xs transition-colors"
        >
          {isClearingCache ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-400" />
          ) : (
            <Eraser className="w-3.5 h-3.5 text-amber-400" />
          )}
          <span className="hidden xl:inline">{t('clearSessionCache')}</span>
        </button>

        {/* Snapshots & Diff */}
        <button
          type="button"
          onClick={onOpenSnapshotsModal}
          disabled={!currentProjectId}
          aria-label={t('topBarSnapshotsAria')}
          title={t('topBarSnapshotsTitle')}
          className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-obsidian-card hover:bg-obsidian-hover disabled:opacity-40 disabled:cursor-not-allowed border border-obsidian-border text-slate-200 text-xs transition-colors"
        >
          <History className="w-3.5 h-3.5 text-cyan-400" />
          <span className="hidden xl:inline">{t('topBarSnapshotsLabel')}</span>
        </button>

        {/* Speech to Subtitles (Whisper.cpp) */}
        <button
          type="button"
          onClick={onOpenWhisperModal}
          className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border hover:border-indigo-500/50 text-slate-200 font-medium text-xs transition-colors"
          title={t('whisperTitle')}
        >
          <Mic className="w-3.5 h-3.5 text-emerald-400" />
          <span className="hidden xl:inline">{t('whisperOpenBtn')}</span>
        </button>

        {/* Series Bible */}
        <button
          type="button"
          onClick={onOpenSeriesBibleModal}
          className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border hover:border-indigo-500/50 text-slate-200 font-medium text-xs transition-colors"
          title={t('seriesBibleTitle')}
        >
          <BookOpen className="w-3.5 h-3.5 text-indigo-400" />
          <span className="hidden xl:inline">{t('seriesBibleBtn')}</span>
          {currentProjectSeriesBibleId && (
            <span className="px-1.5 py-0.2 rounded-full bg-emerald-500/15 border border-emerald-500/40 text-emerald-300 text-[10px] font-semibold">
              {t('seriesBibleBoundBadge')}
            </span>
          )}
        </button>

        {/* Batch Queue */}
        <button
          type="button"
          onClick={onOpenBatchModal}
          className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-md bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border hover:border-brand-primary/50 text-slate-200 font-medium text-xs transition-colors"
        >
          <Layers className="w-3.5 h-3.5 text-brand-primary" />
          <span className="hidden xl:inline">{t('batchQueue')}</span>
        </button>

        {/* Export / Mux Primary CTA */}
        <button
          type="button"
          onClick={onOpenExportModal}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-brand-primary hover:bg-brand-hover text-slate-950 font-bold text-xs shadow-md shadow-brand-primary/20 transition-colors"
        >
          <Download className="w-3.5 h-3.5" />
          <span>{t('exportMux')}</span>
        </button>

        {/* Focus Mode Toggle */}
        <button
          type="button"
          onClick={onToggleFocusMode}
          aria-label={focusMode ? t('exitFocusMode') : t('focusMode')}
          title={focusMode ? t('exitFocusMode') : t('focusMode')}
          className={`p-1.5 rounded-md border transition-colors ${
            focusMode
              ? 'bg-brand-primary/20 border-brand-primary text-brand-primary'
              : 'border-transparent hover:bg-obsidian-hover text-slate-400 hover:text-white'
          }`}
        >
          {focusMode ? <Minimize2 className="w-4 h-4" /> : <Maximize2 className="w-4 h-4" />}
        </button>

        {/* Language Toggle (AR <-> EN) */}
        <button
          type="button"
          onClick={toggleLocale}
          aria-label={t('switchLang')}
          title={t('switchLang')}
          className="flex items-center gap-1 px-2 py-1.5 rounded-md bg-obsidian-card hover:bg-obsidian-hover border border-obsidian-border text-[11px] font-semibold text-slate-300 transition-colors"
        >
          <Languages className="w-3.5 h-3.5 text-signal-cyan" />
          <span>{t('switchLang')}</span>
        </button>

        {/* Support Open-Source Project */}
        <button
          type="button"
          onClick={onOpenSupportModal}
          aria-label={t('supportTopBarTooltip')}
          title={t('supportTopBarTooltip')}
          className="p-1.5 rounded-md hover:bg-obsidian-hover text-rose-400/80 hover:text-rose-300 transition-colors"
        >
          <Heart className="w-4 h-4" />
        </button>

        {/* Settings */}
        <button
          type="button"
          onClick={onOpenSettingsModal}
          aria-label={t('settings')}
          title={t('settings')}
          className="p-1.5 rounded-md hover:bg-obsidian-hover text-slate-400 hover:text-white transition-colors"
        >
          <Settings className="w-4 h-4" />
        </button>
      </div>
    </header>
  );
};
