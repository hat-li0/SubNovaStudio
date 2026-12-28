import React, { useEffect, useRef, useState } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { useHistoryStore } from '../../store/historyStore';
import { useBatchStore } from '../../store/batchStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useSettingsStore } from '../../store/settingsStore';
import { APP_THEMES } from '../../core/themes';
import { api } from '../../services/api';
import { SystemHealth } from '../../core/types';
import {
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
  Palette,
  Check,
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
  const provider = useSettingsStore((s) => s.config.provider);
  const theme = useSettingsStore((s) => s.theme);
  const setTheme = useSettingsStore((s) => s.setTheme);

  const [health, setHealth] = useState<SystemHealth | null>(null);
  const [isClearingCache, setIsClearingCache] = useState(false);
  const [isThemeMenuOpen, setIsThemeMenuOpen] = useState(false);
  const [themeMenuPos, setThemeMenuPos] = useState<{ top: number; left: number } | null>(null);
  const themeMenuRef = useRef<HTMLDivElement | null>(null);
  const themeButtonRef = useRef<HTMLButtonElement | null>(null);
  const themeItemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const toggleThemeMenu = () => setIsThemeMenuOpen((prev) => !prev);

  useEffect(() => {
    if (!isThemeMenuOpen) return;

    const updatePosition = () => {
      if (!themeButtonRef.current) return;
      const rect = themeButtonRef.current.getBoundingClientRect();
      const menuWidth = 224;
      const isRtl = document.documentElement.dir === 'rtl' || locale === 'ar';
      const rawLeft = isRtl ? rect.left : rect.right - menuWidth;
      const clampedLeft = Math.max(8, Math.min(window.innerWidth - menuWidth - 8, rawLeft));
      setThemeMenuPos({ top: rect.bottom + 6, left: clampedLeft });
    };

    updatePosition();

    const rafId = requestAnimationFrame(() => {
      const activeIdx = APP_THEMES.findIndex((item) => item.id === theme);
      const targetIdx = activeIdx >= 0 ? activeIdx : 0;
      themeItemRefs.current[targetIdx]?.focus();
    });

    const onPointerDown = (e: MouseEvent) => {
      if (themeMenuRef.current && !themeMenuRef.current.contains(e.target as Node)) {
        setIsThemeMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setIsThemeMenuOpen(false);
        themeButtonRef.current?.focus();
        return;
      }
      if (
        e.key === 'ArrowDown' ||
        e.key === 'ArrowUp' ||
        e.key === 'Home' ||
        e.key === 'End'
      ) {
        e.preventDefault();
        const items = themeItemRefs.current;
        const count = APP_THEMES.length;
        if (count === 0) return;
        const currentIdx = items.findIndex((el) => el === document.activeElement);
        let nextIdx = 0;
        if (e.key === 'ArrowDown') {
          nextIdx = currentIdx >= 0 ? (currentIdx + 1) % count : 0;
        } else if (e.key === 'ArrowUp') {
          nextIdx = currentIdx >= 0 ? (currentIdx - 1 + count) % count : count - 1;
        } else if (e.key === 'Home') {
          nextIdx = 0;
        } else if (e.key === 'End') {
          nextIdx = count - 1;
        }
        items[nextIdx]?.focus();
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    window.addEventListener('resize', updatePosition);
    window.addEventListener('scroll', updatePosition, true);
    return () => {
      cancelAnimationFrame(rafId);
      document.removeEventListener('mousedown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('resize', updatePosition);
      window.removeEventListener('scroll', updatePosition, true);
    };
  }, [isThemeMenuOpen, locale, theme]);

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

  const isEmbeddedProvider = provider === 'embedded';
  const isLocalAiOnline = isEmbeddedProvider
    ? Boolean(health?.local_ai?.embedded_running)
    : Boolean(health?.local_ai?.ollama_running || health?.local_ai?.lmstudio_running);
  const isLmStudioAuthRequired = isEmbeddedProvider
    ? false
    : Boolean(health?.local_ai?.lmstudio_running && health?.local_ai?.lmstudio_auth_required && !health?.local_ai?.ollama_running);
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
    <header className="min-h-[44px] sm:min-h-0 sm:h-10 bg-studio-surface border-b border-studio-border-subtle px-2 sm:px-3 flex items-center justify-between gap-1.5 sm:gap-2 select-none shrink-0 overflow-x-hidden">
      {/* Start: Brand, Project Switcher & Telemetry */}
      <div className="flex items-center gap-2 min-w-0 shrink">
        <button
          type="button"
          onClick={onOpenProjectsHub}
          className="flex items-center gap-2 group shrink-0 min-h-[40px] sm:min-h-0"
          aria-label={t('openProjectsHub')}
        >
          <img
            src="/app-icon.png"
            alt={t('appTitle')}
            className="w-7 h-7 rounded-control object-contain shrink-0"
          />
          <span className="font-semibold text-sm tracking-tight text-studio-primary group-hover:text-accent-primary transition-colors hidden sm:inline whitespace-nowrap">
            {t('appTitle')}
          </span>
        </button>

        <div className="h-4 w-px bg-studio-border shrink-0" />

        <button
          type="button"
          onClick={onOpenProjectsHub}
          title={currentProjectName || t('untitledProject')}
          className="flex items-center gap-1.5 px-2 sm:px-2.5 py-1 min-h-[40px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-xs text-studio-primary transition-colors min-w-[116px] sm:min-w-[140px] max-w-[155px] sm:max-w-[185px] lg:max-w-[210px] shrink-0 overflow-hidden whitespace-nowrap"
        >
          <span className="font-medium truncate min-w-0">
            {currentProjectName || t('untitledProject')}
          </span>
          <span
            dir="ltr"
            className="text-[10px] text-studio-secondary font-mono tabular-nums ltr-isolated shrink-0"
          >
            ({cuesCount})
          </span>
        </button>

        {/* System Health Indicators */}
        <div className="hidden 2xl:flex items-center gap-1.5 shrink-0">
          <div
            className={`flex items-center gap-1 px-2 py-0.5 rounded-badge text-[11px] border whitespace-nowrap shrink-0 ${
              health?.ffmpeg?.available
                ? 'bg-status-success/10 border-status-success/35 text-status-success'
                : 'bg-status-danger/10 border-status-danger/35 text-status-danger'
            }`}
            title={health?.ffmpeg?.version}
          >
            {health?.ffmpeg?.available ? <CheckCircle2 className="w-2.5 h-2.5 shrink-0" /> : <AlertCircle className="w-2.5 h-2.5 shrink-0" />}
            <span>{health?.ffmpeg?.available ? t('ffmpegReady') : t('ffmpegMissing')}</span>
          </div>

          <button
            type="button"
            onClick={() => { if (isLmStudioAuthRequired) onOpenSettingsModal(); }}
            className={`flex items-center gap-1 px-2 py-0.5 rounded-badge text-[11px] border transition-colors whitespace-nowrap shrink-0 ${
              isLmStudioAuthRequired
                ? 'bg-status-warning/15 border-status-warning/45 text-status-warning hover:bg-status-warning/20 cursor-pointer'
                : isLocalAiOnline
                ? 'bg-accent-soft border-accent-primary/35 text-accent-primary'
                : 'bg-studio-elevated border-studio-border text-studio-secondary'
            }`}
            title={isLmStudioAuthRequired ? t('topBarLmStudioAuthTooltip') : undefined}
          >
            <Cpu className="w-2.5 h-2.5 shrink-0" />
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

      {/* Center: Command Palette & Live Batch Mini Badge */}
      <div className="hidden sm:flex items-center gap-2 min-w-0 shrink-0">
        <button
          type="button"
          onClick={onOpenCommandPalette}
          aria-label={t('commandPalette')}
          title={t('commandPalette')}
          className="hidden md:flex items-center gap-1.5 px-2.5 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-secondary text-xs transition-colors whitespace-nowrap shrink-0"
        >
          <Search className="w-3.5 h-3.5 shrink-0" />
          <span className="hidden 2xl:inline">{t('commandPalette')}</span>
          <kbd
            dir="ltr"
            className="px-1.5 py-0.5 rounded-badge bg-studio-hover border border-studio-border text-[10px] font-mono text-studio-primary tabular-nums ltr-isolated shrink-0"
          >
            Ctrl+K
          </kbd>
        </button>

        {isBatchActive && (
          <button
            type="button"
            onClick={onOpenBatchModal}
            dir="ltr"
            className="flex items-center gap-1.5 px-2 py-0.5 rounded-badge bg-accent-soft border border-accent-primary/40 text-accent-primary text-[11px] font-mono tabular-nums ltr-isolated"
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
            className="flex items-center gap-1.5 px-2 py-0.5 rounded-badge bg-accent-soft border border-accent-primary/40 text-accent-primary text-[11px] font-medium hover:bg-accent-primary/20 transition-colors max-w-[200px]"
            title={t('expandTask')}
          >
            <Loader2 className="w-3 h-3 animate-spin shrink-0" />
            <span className="truncate">
              {runningTasks.length > 1
                ? `${runningTasks.length} ${t('backgroundTasks')}`
                : runningTasks[0].title}
            </span>
            {runningTasks[0].percent !== null && (
              <span
                dir="ltr"
                className="font-mono text-[10px] shrink-0 tabular-nums ltr-isolated"
              >
                {Math.round(runningTasks[0].percent)}%
              </span>
            )}
          </button>
        )}
      </div>

      {/* End: Studio Controls */}
      <div className="flex items-center gap-1 sm:gap-1.5 shrink-0">
        {/* Undo / Redo */}
        <div className="hidden sm:flex items-center gap-0.5 bg-studio-elevated p-0.5 rounded-control border border-studio-border">
          <button
            type="button"
            onClick={handleUndo}
            disabled={!canUndo}
            aria-label={t('undo')}
            title={`${t('undo')} (Ctrl+Z)`}
            className="p-1 rounded-control hover:bg-studio-hover disabled:opacity-30 text-studio-primary transition-colors"
          >
            <Undo2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={handleRedo}
            disabled={!canRedo}
            aria-label={t('redo')}
            title={`${t('redo')} (Ctrl+Y)`}
            className="p-1 rounded-control hover:bg-studio-hover disabled:opacity-30 text-studio-primary transition-colors"
          >
            <Redo2 className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Save Status Telemetry */}
        <button
          type="button"
          onClick={handleManualSave}
          disabled={isSaving}
          aria-label={t('save')}
          title={`${t('save')} (Ctrl+S)`}
          className={`flex items-center justify-center gap-1.5 px-2 sm:px-2.5 py-1 min-h-[40px] min-w-[40px] sm:min-h-0 sm:min-w-0 rounded-control border text-xs transition-colors ${
            isDirty
              ? 'bg-status-warning/15 border-status-warning/50 text-status-warning'
              : 'bg-studio-elevated hover:bg-studio-hover border-studio-border text-studio-primary'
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
          className="hidden md:flex items-center gap-1.5 px-2 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover disabled:opacity-40 disabled:cursor-not-allowed border border-studio-border text-studio-primary text-xs transition-colors whitespace-nowrap"
        >
          {isClearingCache ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-status-warning" />
          ) : (
            <Eraser className="w-3.5 h-3.5 text-status-warning" />
          )}
          <span className="hidden 2xl:inline">{t('clearSessionCache')}</span>
        </button>

        {/* Snapshots & Diff */}
        <button
          type="button"
          onClick={onOpenSnapshotsModal}
          disabled={!currentProjectId}
          aria-label={t('topBarSnapshotsAria')}
          title={t('topBarSnapshotsTitle')}
          className="hidden md:flex items-center gap-1.5 px-2 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover disabled:opacity-40 disabled:cursor-not-allowed border border-studio-border text-studio-primary text-xs transition-colors whitespace-nowrap"
        >
          <History className="w-3.5 h-3.5 text-accent-primary" />
          <span className="hidden 2xl:inline">{t('topBarSnapshotsLabel')}</span>
        </button>

        {/* Speech to Subtitles (Whisper.cpp) */}
        <button
          type="button"
          onClick={onOpenWhisperModal}
          aria-label={t('whisperTitle')}
          className="hidden md:flex items-center gap-1.5 px-2 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border hover:border-accent-primary/50 text-studio-primary font-medium text-xs transition-colors whitespace-nowrap"
          title={t('whisperTitle')}
        >
          <Mic className="w-3.5 h-3.5 text-accent-indigo" />
          <span className="hidden 2xl:inline">{t('whisperOpenBtn')}</span>
        </button>

        {/* Series Bible */}
        <button
          type="button"
          onClick={onOpenSeriesBibleModal}
          aria-label={t('seriesBibleTitle')}
          className="hidden md:flex items-center gap-1.5 px-2 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border hover:border-accent-primary/50 text-studio-primary font-medium text-xs transition-colors whitespace-nowrap"
          title={t('seriesBibleTitle')}
        >
          <BookOpen className="w-3.5 h-3.5 text-accent-primary" />
          <span className="hidden 2xl:inline">{t('seriesBibleBtn')}</span>
          {currentProjectSeriesBibleId && (
            <span className="px-1.5 py-0.5 rounded-badge bg-status-success/15 border border-status-success/40 text-status-success text-[10px] font-semibold">
              {t('seriesBibleBoundBadge')}
            </span>
          )}
        </button>

        {/* Batch Queue */}
        <button
          type="button"
          onClick={onOpenBatchModal}
          aria-label={t('batchQueue')}
          className="hidden md:flex items-center gap-1.5 px-2 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border hover:border-accent-primary/50 text-studio-primary font-medium text-xs transition-colors whitespace-nowrap"
        >
          <Layers className="w-3.5 h-3.5 text-accent-primary" />
          <span className="hidden 2xl:inline">{t('batchQueue')}</span>
        </button>

        {/* Export / Mux Primary CTA */}
        <button
          type="button"
          onClick={onOpenExportModal}
          aria-label={t('exportMux')}
          title={t('exportMux')}
          className="flex items-center justify-center gap-1.5 px-2.5 py-1 min-h-[40px] sm:min-h-0 rounded-control bg-accent-primary hover:bg-accent-hover text-accent-ink font-semibold text-xs transition-colors"
        >
          <Download className="w-3.5 h-3.5 shrink-0" />
          <span className="hidden sm:inline">{t('exportMux')}</span>
        </button>

        {/* Focus Mode Toggle */}
        <button
          type="button"
          onClick={onToggleFocusMode}
          aria-label={focusMode ? t('exitFocusMode') : t('focusMode')}
          title={focusMode ? t('exitFocusMode') : t('focusMode')}
          className={`hidden md:inline-flex items-center justify-center p-1.5 rounded-control border transition-colors ${
            focusMode
              ? 'bg-accent-soft border-accent-primary text-accent-primary'
              : 'border-transparent hover:bg-studio-hover text-studio-secondary hover:text-studio-primary'
          }`}
        >
          {focusMode ? <Minimize2 className="w-4 h-4" /> : <Maximize2 className="w-4 h-4" />}
        </button>

        {/* Theme Switcher */}
        <div className="relative" ref={themeMenuRef}>
          <button
            ref={themeButtonRef}
            type="button"
            onClick={toggleThemeMenu}
            aria-label={locale === 'ar' ? 'تغيير المظهر' : 'Switch theme'}
            aria-haspopup="menu"
            aria-expanded={isThemeMenuOpen}
            title={locale === 'ar' ? 'تغيير المظهر' : 'Switch theme'}
            className={`flex items-center justify-center p-1.5 min-h-[40px] min-w-[40px] sm:min-h-0 sm:min-w-0 rounded-control border transition-colors ${
              isThemeMenuOpen
                ? 'bg-accent-soft border-accent-primary/50 text-accent-primary'
                : 'bg-studio-elevated hover:bg-studio-hover border-studio-border text-accent-primary'
            }`}
          >
            <Palette className="w-4 h-4" />
          </button>

          {isThemeMenuOpen && themeMenuPos && (
            <div
              role="menu"
              aria-label={locale === 'ar' ? 'اختيار المظهر' : 'Select theme'}
              style={{ top: `${themeMenuPos.top}px`, left: `${themeMenuPos.left}px` }}
              className="fixed z-50 w-56 rounded-panel bg-studio-elevated border border-studio-border shadow-2xl p-1.5"
            >
              <div className="px-2 py-1 text-[10px] font-semibold text-studio-muted uppercase tracking-wide">
                {locale === 'ar' ? 'المظهر' : 'Theme'}
              </div>
              {APP_THEMES.map((item, idx) => {
                const active = theme === item.id;
                return (
                  <button
                    key={item.id}
                    ref={(el) => {
                      themeItemRefs.current[idx] = el;
                    }}
                    type="button"
                    role="menuitemradio"
                    aria-checked={active}
                    onClick={() => {
                      setTheme(item.id);
                      setIsThemeMenuOpen(false);
                      themeButtonRef.current?.focus();
                    }}
                    className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-control text-xs transition-colors ${
                      active
                        ? 'bg-accent-soft text-accent-primary font-semibold'
                        : 'text-studio-primary hover:bg-studio-hover'
                    }`}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <span className="inline-flex items-center -space-x-1 rtl:space-x-reverse shrink-0">
                        <span
                          className="w-3.5 h-3.5 rounded-full border border-studio-border-strong"
                          style={{ backgroundColor: item.canvasSwatch }}
                          aria-hidden="true"
                        />
                        <span
                          className="w-2.5 h-2.5 rounded-full border border-studio-surface"
                          style={{ backgroundColor: item.accentSwatch }}
                          aria-hidden="true"
                        />
                      </span>
                      <span className="truncate">
                        {locale === 'ar' ? item.labelAr : item.labelEn}
                      </span>
                    </span>
                    {active && <Check className="w-3.5 h-3.5 text-accent-primary shrink-0" />}
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Language Toggle (AR <-> EN) */}
        <button
          type="button"
          onClick={toggleLocale}
          aria-label={t('switchLang')}
          title={t('switchLang')}
          className="flex items-center justify-center gap-1 px-2 py-1 min-h-[40px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-[11px] font-semibold text-studio-primary transition-colors"
        >
          <Languages className="w-3.5 h-3.5 text-accent-primary" />
          <span>{t('switchLang')}</span>
        </button>

        {/* Support Open-Source Project */}
        <button
          type="button"
          onClick={onOpenSupportModal}
          aria-label={t('supportTopBarTooltip')}
          title={t('supportTopBarTooltip')}
          className="hidden md:inline-flex items-center justify-center p-1.5 rounded-control hover:bg-studio-hover text-status-danger/80 hover:text-status-danger transition-colors"
        >
          <Heart className="w-4 h-4" />
        </button>

        {/* Settings */}
        <button
          type="button"
          onClick={onOpenSettingsModal}
          aria-label={t('settings')}
          title={t('settings')}
          className="flex items-center justify-center p-1.5 min-h-[40px] min-w-[40px] sm:min-h-0 sm:min-w-0 rounded-control hover:bg-studio-hover text-studio-secondary hover:text-studio-primary transition-colors"
        >
          <Settings className="w-4 h-4" />
        </button>
      </div>
    </header>
  );
};
