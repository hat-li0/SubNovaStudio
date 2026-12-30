import React, { Suspense, useState, useEffect, useRef } from 'react';
import { Cpu, BookMarked, BookOpen, ShieldCheck, Sliders, X } from 'lucide-react';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useHistoryStore } from '../../store/historyStore';
import { useBatchStore } from '../../store/batchStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { TopBar } from './TopBar';
import { Sidebar, ActiveTab } from './Sidebar';
import { VideoPlayer } from '../workspace/VideoPlayer';
import { WaveformTimeline } from '../workspace/WaveformTimeline';
import { BilingualSubtitleGrid } from '../workspace/BilingualSubtitleGrid';
import { AIProviderPanel } from '../panels/AIProviderPanel';
import { WorksArchivePanel } from '../panels/WorksArchivePanel';
import { GlossaryManager } from '../panels/GlossaryManager';
import { QAInspector } from '../panels/QAInspector';
import { SyncToolsPanel } from '../panels/SyncToolsPanel';
import ErrorBoundary from '../common/ErrorBoundary';
import { useSupportStore } from '../../store/supportStore';
import { useWorksStore } from '../../store/worksStore';
import { useUpdaterStore } from '../../services/updater';
import { isOnboardingCompleted } from '../../core/onboarding';
import { ToastContainer } from '../common/ToastContainer';
import { ConfirmDialog } from '../common/ConfirmDialog';
import { TokenCounterWidget } from '../local-ai/TokenCounterWidget';
import { TaskProgressCenter } from '../common/TaskProgressCenter';
import { SplitPaneResizer } from '../common/SplitPaneResizer';
import { MediaTrack } from '../../core/types';
import { api, bootstrapTauriSession, getWebSocketUrl } from '../../services/api';
import { useTaskStore } from '../../store/taskStore';
import { ingestFileFlow, isDesktopRuntime, openLocalPathFlow, runBackgroundWaveformExtraction } from '../../services/mediaTasks';

const CommandPalette = React.lazy(() =>
  import('./CommandPalette').then((m) => ({ default: m.CommandPalette }))
);
const ProjectsHub = React.lazy(() =>
  import('./ProjectsHub').then((m) => ({ default: m.ProjectsHub }))
);
const TrackExtractorModal = React.lazy(() =>
  import('../modals/TrackExtractorModal').then((m) => ({ default: m.TrackExtractorModal }))
);
const ExportMuxModal = React.lazy(() =>
  import('../modals/ExportMuxModal').then((m) => ({ default: m.ExportMuxModal }))
);
const ProviderSettingsModal = React.lazy(() =>
  import('../modals/ProviderSettingsModal').then((m) => ({ default: m.ProviderSettingsModal }))
);
const OnboardingWizardModal = React.lazy(() =>
  import('../modals/OnboardingWizardModal').then((m) => ({ default: m.OnboardingWizardModal }))
);
const BatchQueueModal = React.lazy(() =>
  import('../modals/BatchQueueModal').then((m) => ({ default: m.BatchQueueModal }))
);
const SeriesBibleModal = React.lazy(() =>
  import('../modals/SeriesBibleModal').then((m) => ({ default: m.SeriesBibleModal }))
);
const SpeakerReviewModal = React.lazy(() =>
  import('../modals/SpeakerReviewModal').then((m) => ({ default: m.SpeakerReviewModal }))
);
const WorkStudioModal = React.lazy(() =>
  import('../modals/WorkStudioModal').then((m) => ({ default: m.WorkStudioModal }))
);
const DeepResearchModal = React.lazy(() =>
  import('../modals/DeepResearchModal').then((m) => ({ default: m.DeepResearchModal }))
);
const SnapshotDiffModal = React.lazy(() =>
  import('../modals/SnapshotDiffModal').then((m) => ({ default: m.SnapshotDiffModal }))
);
const ReviewDiffModal = React.lazy(() =>
  import('../modals/ReviewDiffModal').then((m) => ({ default: m.ReviewDiffModal }))
);
const WhisperModal = React.lazy(() =>
  import('../modals/WhisperModal').then((m) => ({ default: m.WhisperModal }))
);
const UpdateBannerModal = React.lazy(() =>
  import('../modals/UpdateBannerModal').then((m) => ({ default: m.UpdateBannerModal }))
);
const SupportProjectModal = React.lazy(() =>
  import('../modals/SupportProjectModal').then((m) => ({ default: m.SupportProjectModal }))
);

export const AppShell: React.FC = () => {
  const setProject = useProjectStore((s) => s.setProject);
  const qaErrorCount = useProjectStore((s) => s.qaWarnings.filter((w) => w.severity === 'error').length);
  const applyBatchCompleted = useProjectStore((s) => s.applyBatchCompleted);
  const setActiveJob = useProjectStore((s) => s.setActiveJob);
  const setTranslatingCueIds = useProjectStore((s) => s.setTranslatingCueIds);
  const isReviewDiffModalOpen = useProjectStore((s) => s.isReviewDiffModalOpen);
  const setReviewDiffModalOpen = useProjectStore((s) => s.setReviewDiffModalOpen);
  const setLastReviewSummary = useProjectStore((s) => s.setLastReviewSummary);
  const setLastPrepassSummary = useProjectStore((s) => s.setLastPrepassSummary);
  const setVideoSrc = usePlayerStore((s) => s.setVideoSrc);
  const reducedVisualEffects = useSettingsStore((s) => s.reducedVisualEffects);
  const dir = useI18nStore((s) => s.dir);
  const t = useI18nStore((s) => s.t);
  const currentProjectWorkId = useProjectStore((s) => s.currentProject?.work_id);
  const currentProjectId = useProjectStore((s) => s.currentProject?.id);
  const isSpeakerReviewModalOpen = useProjectStore((s) => s.isSpeakerReviewModalOpen);
  const closeSpeakerReviewModal = useProjectStore((s) => s.closeSpeakerReviewModal);
  const isResearchOpen = useWorksStore((s) => s.isResearchOpen);
  const isWorkStudioOpen = useWorksStore((s) => s.isStudioOpen);
  const researchInitialWorkId = useWorksStore((s) => s.researchInitialWorkId);
  const closeResearch = useWorksStore((s) => s.closeResearch);
  const isBatchModalOpen = useBatchStore((s) => s.isModalOpen);
  const activeBatchStatus = useBatchStore((s) => s.activeJob?.status);
  const activeJobStatus = useProjectStore((s) => s.activeJob?.status);
  const supportExportCount = useSupportStore((s) => s.exportCount);
  const supportTranslationCount = useSupportStore((s) => s.completedTranslationCount);
  const supportDismissedForever = useSupportStore((s) => s.dismissedForever);
  const supportSupported = useSupportStore((s) => s.supported);
  const isSupportModalOpen = useSupportStore((s) => s.isModalOpen);
  const isUpdateModalOpen = useUpdaterStore((s) => s.isModalOpen && Boolean(s.availableVersion));

  useEffect(() => {
    const timer = window.setTimeout(() => {
      import('../../services/updater')
        .then(({ checkForAppUpdate }) => checkForAppUpdate(true))
        .catch(() => {});
    }, 4000);
    return () => window.clearTimeout(timer);
  }, []);

  useEffect(() => {
    useWorksStore.getState().syncLinkedWorkForProject(currentProjectWorkId);
  }, [currentProjectId, currentProjectWorkId]);

  const [activeTab, setActiveTabState] = useState<ActiveTab>(() => {
    try {
      return (localStorage.getItem('subnova_active_tab') as ActiveTab) || 'ai_engine';
    } catch {
      return 'ai_engine';
    }
  });

  const setActiveTab = (tab: ActiveTab) => {
    setActiveTabState(tab);
    try {
      localStorage.setItem('subnova_active_tab', tab);
    } catch {}
  };

  const [isSidebarCollapsed, setIsSidebarCollapsedState] = useState<boolean>(() => {
    try {
      return localStorage.getItem('subnova_sidebar_collapsed') === 'true';
    } catch {
      return false;
    }
  });

  const setIsSidebarCollapsed = (collapsed: boolean) => {
    setIsSidebarCollapsedState(collapsed);
    try {
      localStorage.setItem('subnova_sidebar_collapsed', String(collapsed));
    } catch {}
  };

  // Resizable studio layout state
  const [sidebarWidth, setSidebarWidth] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem('subnova_sidebar_width'));
      return Number.isFinite(saved) && saved >= 240 && saved <= 560 ? saved : 330;
    } catch {
      return 330;
    }
  });
  const [topPaneHeightPct, setTopPaneHeightPct] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem('subnova_top_pane_pct'));
      return Number.isFinite(saved) && saved >= 20 && saved <= 75 ? saved : 44;
    } catch {
      return 44;
    }
  });

  useEffect(() => {
    try {
      localStorage.setItem('subnova_sidebar_width', String(sidebarWidth));
    } catch {}
  }, [sidebarWidth]);

  useEffect(() => {
    try {
      localStorage.setItem('subnova_top_pane_pct', String(topPaneHeightPct));
    } catch {}
  }, [topPaneHeightPct]);
  const [focusMode, setFocusMode] = useState<boolean>(false);
  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== 'undefined' ? window.matchMedia('(max-width: 639px)').matches : false
  );

  useEffect(() => {
    const mq = window.matchMedia('(max-width: 639px)');
    const onChange = (e: MediaQueryListEvent) => setIsCompactViewport(e.matches);
    setIsCompactViewport(mq.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  // Modals state
  const [isCommandPaletteOpen, setIsCommandPaletteOpen] = useState(false);
  const [isExportModalOpen, setIsExportModalOpen] = useState(false);
  const [isOnboardingOpen, setIsOnboardingOpen] = useState<boolean>(() => !isOnboardingCompleted());
  const [isSettingsModalOpen, setIsSettingsModalOpen] = useState(false);
  const [isSnapshotsModalOpen, setIsSnapshotsModalOpen] = useState(false);
  const [isSeriesBibleModalOpen, setIsSeriesBibleModalOpen] = useState(false);
  const [isWhisperModalOpen, setIsWhisperModalOpen] = useState(false);
  const [isProjectsHubOpen, setIsProjectsHubOpen] = useState(false);
  const [pendingDrop, setPendingDrop] = useState<{ filePath: string; filename: string; parentDir?: string } | null>(null);
  const globalDragCounterRef = useRef(0);
  const resyncInFlightRef = useRef(false);
  const pendingResyncRef = useRef(false);
  const completedTranslationJobIdsRef = useRef<Set<string>>(new Set());
  const notifiedClassifyTasksRef = useRef<Set<string>>(new Set());
  const pendingOpenCheckedRef = useRef(false);
  const [isGlobalDragOver, setIsGlobalDragOver] = useState(false);

  // Track successful subtitle exports for gentle support reminder
  useEffect(() => {
    const onSubtitleExported = () => {
      useSupportStore.getState().recordExportSuccess();
    };
    window.addEventListener('subnova:subtitle-exported', onSubtitleExported);
    return () => window.removeEventListener('subnova:subtitle-exported', onSubtitleExported);
  }, []);

  // Open pending file passed via OS file association on startup
  useEffect(() => {
    if (pendingOpenCheckedRef.current) return;
    pendingOpenCheckedRef.current = true;
    api
      .takePendingOpenFile()
      .then((pending) => {
        if (!pending?.file_path) return;
        useToastStore.getState().addToast(
          'info',
          useI18nStore.getState().t('fileAssociationOpeningToast', { filename: pending.filename })
        );
        ingestFileFlow({
          filePath: pending.file_path,
          filename: pending.filename,
          parentDir: pending.parent_dir,
          ingestMode: 'native_drop',
          onOpenExtractor: (mediaPath, tracks) => {
            setExtractorState({ isOpen: true, mediaPath, tracks });
          },
        });
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    const onFocusQaPanel = () => {
      setActiveTab('qa_linter');
      setIsSidebarCollapsed(false);
    };
    window.addEventListener('subnova-focus-qa-panel', onFocusQaPanel);
    return () => window.removeEventListener('subnova-focus-qa-panel', onFocusQaPanel);
  }, []);

  useEffect(() => {
    if (isProjectsHubOpen) {
      globalDragCounterRef.current = 0;
      setIsGlobalDragOver(false);
      return;
    }
    const onGlobalNativeDrop = (ev: Event) => {
      globalDragCounterRef.current = 0;
      setIsGlobalDragOver(false);
      const detail = (
        ev as CustomEvent<{
          paths?: string[];
          filePath?: string;
          filename?: string;
          parentDir?: string;
          droppedAtMs?: number;
        }>
      ).detail;
      const targetPath = detail?.paths?.[0] || detail?.filePath;
      if (!targetPath) return;
      openLocalPathFlow({
        filePath: targetPath,
        filename: detail?.filename,
        parentDir: detail?.parentDir,
        droppedAtMs: detail?.droppedAtMs,
        ingestMode: 'native_drop',
        onOpenExtractor: (mediaPath, tracks) => {
          setExtractorState({ isOpen: true, mediaPath, tracks });
        },
      });
    };
    window.addEventListener('subnova:native-drop', onGlobalNativeDrop);
    let settingsTabTimer: number | null = null;
    const onOpenProviderSettings = (ev: Event) => {
      setIsSettingsModalOpen(true);
      const tab = (ev as CustomEvent<{ tab?: string }>).detail?.tab;
      if (tab) {
        if (settingsTabTimer !== null) {
          window.clearTimeout(settingsTabTimer);
        }
        settingsTabTimer = window.setTimeout(() => {
          settingsTabTimer = null;
          window.dispatchEvent(new CustomEvent('subnova:open-settings-tab', { detail: tab }));
        }, 50);
      }
    };
    window.addEventListener('subnova:open-provider-settings', onOpenProviderSettings);
    return () => {
      if (settingsTabTimer !== null) {
        window.clearTimeout(settingsTabTimer);
      }
      window.removeEventListener('subnova:native-drop', onGlobalNativeDrop);
      window.removeEventListener('subnova:open-provider-settings', onOpenProviderSettings);
    };
  }, [isProjectsHubOpen]);

  const handleGlobalDragEnter = (e: React.DragEvent) => {
    if (isProjectsHubOpen) return;
    if (!e.dataTransfer?.types?.includes('Files')) return;
    e.preventDefault();
    globalDragCounterRef.current += 1;
    if (globalDragCounterRef.current === 1) {
      setIsGlobalDragOver(true);
    }
  };

  const handleGlobalDragOver = (e: React.DragEvent) => {
    if (isProjectsHubOpen) return;
    e.preventDefault();
  };

  const handleGlobalDragLeave = (e: React.DragEvent) => {
    if (isProjectsHubOpen) return;
    e.preventDefault();
    globalDragCounterRef.current = Math.max(0, globalDragCounterRef.current - 1);
    if (globalDragCounterRef.current === 0) {
      setIsGlobalDragOver(false);
    }
  };

  const handleGlobalDrop = (e: React.DragEvent) => {
    if (isProjectsHubOpen) return;
    e.preventDefault();
    globalDragCounterRef.current = 0;
    setIsGlobalDragOver(false);

    if (isDesktopRuntime()) {
      // Let drop bubble to document so pywebview's native drop handler dispatches subnova-native-drop
      return;
    }
    if (!e.dataTransfer.files || e.dataTransfer.files.length === 0) return;
    const file = e.dataTransfer.files[0];
    const nativePath = ((file as any).path as string | undefined) || '';
    const parentDir =
      nativePath && (nativePath.includes('\\') || nativePath.includes('/'))
        ? nativePath.split(/[\\/]/).slice(0, -1).join('\\')
        : undefined;
    ingestFileFlow({
      filePath: nativePath,
      filename: file.name,
      parentDir,
      fileBlob: file,
      onOpenExtractor: (mediaPath, tracks) => {
        setExtractorState({ isOpen: true, mediaPath, tracks });
      },
    });
  };

  const [extractorState, setExtractorState] = useState<{
    isOpen: boolean;
    mediaPath: string;
    tracks: MediaTrack[];
  }>({
    isOpen: false,
    mediaPath: '',
    tracks: [],
  });

  // Respectful auto-prompt guard: only open when completely idle
  const isAnyOtherModalOpen =
    isOnboardingOpen ||
    isCommandPaletteOpen ||
    isExportModalOpen ||
    isSettingsModalOpen ||
    isSnapshotsModalOpen ||
    isSeriesBibleModalOpen ||
    isSpeakerReviewModalOpen ||
    isWhisperModalOpen ||
    isProjectsHubOpen ||
    extractorState.isOpen ||
    isResearchOpen ||
    isBatchModalOpen ||
    isWorkStudioOpen;
  const isJobBusy =
    activeJobStatus === 'running' ||
    activeBatchStatus === 'running' ||
    activeBatchStatus === 'paused';

  useEffect(() => {
    if (isAnyOtherModalOpen || isJobBusy || isSupportModalOpen) return;
    if (!useSupportStore.getState().canAutoPrompt()) return;

    const timer = setTimeout(() => {
      const store = useSupportStore.getState();
      const jobNow = useProjectStore.getState().activeJob?.status;
      const batchNow = useBatchStore.getState().activeJob?.status;
      if (jobNow === 'running' || batchNow === 'running' || batchNow === 'paused') return;
      if (!store.canAutoPrompt()) return;
      store.openModal(store.exportCount >= 3 ? 'exports' : 'translation');
    }, 1500);

    return () => clearTimeout(timer);
  }, [
    isAnyOtherModalOpen,
    isJobBusy,
    isSupportModalOpen,
    supportExportCount,
    supportTranslationCount,
    supportDismissedForever,
    supportSupported,
  ]);

  // Global Studio Keyboard Shortcuts
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inputType = target?.tagName === 'INPUT' ? (target as HTMLInputElement).type.toLowerCase() : '';
      const isNonTextInput =
        target?.tagName === 'INPUT' &&
        ['checkbox', 'radio', 'button', 'submit', 'reset'].includes(inputType);
      const isInputFocused =
        target &&
        ((target.tagName === 'INPUT' && !isNonTextInput) ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable);
      const isInteractiveControl = isNonTextInput || target?.tagName === 'BUTTON';

      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (mod && key === 'k') {
        e.preventDefault();
        setIsCommandPaletteOpen((prev) => !prev);
        return;
      }
      if (mod && key === 's') {
        e.preventDefault();
        window.dispatchEvent(new CustomEvent('subnova-commit-active-edit'));
        useProjectStore
          .getState()
          .saveCurrentProject()
          .then((saved) => {
            if (saved) {
              useToastStore.getState().addToast('success', useI18nStore.getState().t('saved'));
            }
          })
          .catch((err: any) => {
            useToastStore.getState().addToast('error', err?.message || useI18nStore.getState().t('localAiSaveFailed'));
          });
        return;
      }
      if (mod && key === 'e') {
        e.preventDefault();
        setIsExportModalOpen(true);
        return;
      }
      if (mod && e.shiftKey && key === 'b') {
        e.preventDefault();
        useBatchStore.getState().openModal();
        return;
      }

      if (isInputFocused) return;

      if (e.code === 'Space' && !isInteractiveControl) {
        e.preventDefault();
        const ps = usePlayerStore.getState();
        ps.setIsPlaying(!ps.isPlaying);
      } else if (mod && key === 'z') {
        e.preventDefault();
        const prev = useHistoryStore.getState().undo(useProjectStore.getState().cues);
        if (prev) useProjectStore.getState().setCues(prev, false);
      } else if (mod && key === 'y') {
        e.preventDefault();
        const next = useHistoryStore.getState().redo(useProjectStore.getState().cues);
        if (next) useProjectStore.getState().setCues(next, false);
      } else if (mod && key === 'n') {
        e.preventDefault();
        const ps = useProjectStore.getState();
        ps.addCue(ps.activeCueId ?? undefined);
      } else if (mod && key === 'm') {
        e.preventDefault();
        useProjectStore.getState().mergeAdjacentCues();
      } else if (mod && e.key === '\\') {
        e.preventDefault();
        const ps = useProjectStore.getState();
        if (ps.activeCueId !== null) {
          ps.splitCueAtTime(ps.activeCueId, usePlayerStore.getState().currentTimeMs);
        }
      } else if (e.key === 'Delete') {
        const ps = useProjectStore.getState();
        if (ps.selectedCueIds.length > 0) {
          e.preventDefault();
          ps.deleteSelectedCues();
        }
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, []);

  // Load initial project & restore media/waveform on startup
  useEffect(() => {
    api
      .getProjects()
      .then(async (projects) => {
        if (projects.length > 0) {
          const full = await api.getProject(projects[0].id);
          setProject(full);
          if (full.media_path) {
            setVideoSrc(`/media/stream?path=${encodeURIComponent(full.media_path)}`);
            runBackgroundWaveformExtraction(full.id, full.media_path, full.original_filename || full.name).catch(() => {});
          }
        } else {
          setIsProjectsHubOpen(true);
        }
      })
      .catch(() => {
        setIsProjectsHubOpen(true);
      });
  }, []);

  // WebSocket Live Updates Connection with ping/pong, system_log -> Toast, and exponential backoff
  useEffect(() => {
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
    let ws: WebSocket | null = null;
    let isDisposed = false;
    let attempt = 0;

    const triggerProjectResync = (projectId: string) => {
      if (resyncInFlightRef.current) {
        pendingResyncRef.current = true;
        return;
      }
      resyncInFlightRef.current = true;
      api
        .getProject(projectId)
        .then((proj) => {
          if (useProjectStore.getState().currentProject?.id === proj.id) {
            useProjectStore.getState().syncProjectFromServer(proj);
          }
        })
        .catch(() => {})
        .finally(() => {
          resyncInFlightRef.current = false;
          if (pendingResyncRef.current) {
            pendingResyncRef.current = false;
            const latestProject = useProjectStore.getState().currentProject;
            if (latestProject?.id) {
              triggerProjectResync(latestProject.id);
            }
          }
        });
    };

    async function connectWs() {
      if (isDisposed) return;
      await bootstrapTauriSession();
      if (isDisposed) return;
      const wsUrl = getWebSocketUrl();
      try {
        ws = new WebSocket(wsUrl);

        ws.onopen = () => {
          attempt = 0;
        };

        ws.onmessage = (event) => {
          if (event.data === 'ping') {
            try {
              ws?.send('pong');
            } catch {}
            return;
          }
          try {
            const msg = JSON.parse(event.data);
            const activeProject = useProjectStore.getState().currentProject;

            if (msg.event === 'system_log' && msg.data?.message) {
              const lvl = String(msg.data.level || 'info').toLowerCase();
              if (lvl === 'error' || lvl === 'warning') {
                useToastStore.getState().addToast(lvl === 'error' ? 'error' : 'warning', msg.data.message);
              }
            } else if (msg.event === 'batch_translating') {
              if (activeProject && msg.data?.project_id && msg.data.project_id !== activeProject.id) return;
              if (msg.data?.cue_ids) setTranslatingCueIds(msg.data.cue_ids, 'add');
            } else if (msg.event === 'batch_completed') {
              if (activeProject && msg.data?.project_id && msg.data.project_id !== activeProject.id) return;
              if (msg.data?.results) applyBatchCompleted(msg.data.results);
            } else if (msg.event === 'cue_delta' && msg.data) {
              const result = useProjectStore.getState().applyCueDelta(msg.data);
              if (result === 'gap' && activeProject) {
                triggerProjectResync(activeProject.id);
              }
            } else if (msg.event === 'speaker_classify_progress' && msg.data) {
              if (activeProject && msg.data.project_id && msg.data.project_id !== activeProject.id) return;
              useProjectStore.getState().setSpeakerClassifyProgress(msg.data);
              const st = String(msg.data.status || '');
              const tid = String(msg.data.task_id || '');
              const dedupeKey = `${tid}:${st}`;
              if (
                (st === 'completed' || st === 'failed' || st === 'cancelled') &&
                (!tid || !notifiedClassifyTasksRef.current.has(dedupeKey))
              ) {
                if (tid) notifiedClassifyTasksRef.current.add(dedupeKey);
                const tr = useI18nStore.getState().t;
                if (st === 'completed') {
                  useToastStore
                    .getState()
                    .addToast('success', tr('speakerToastCompleted', { count: msg.data.classified_cues ?? 0 }));
                } else if (st === 'failed') {
                  useToastStore
                    .getState()
                    .addToast('error', tr('speakerToastFailed', { error: msg.data.error || tr('unknownError') }));
                } else if (st === 'cancelled') {
                  useToastStore.getState().addToast('info', tr('speakerToastCancelled'));
                }
              }
            } else if (msg.event === 'batch_done') {
              if (activeProject && msg.data?.project_id && msg.data.project_id !== activeProject.id) return;
              if (msg.data?.cue_ids) setTranslatingCueIds(msg.data.cue_ids, 'remove');
            } else if (msg.event === 'season_queue_progress' && msg.data) {
              useBatchStore.getState().applySeasonQueueProgress(msg.data);
            } else if (msg.event === 'mux_progress' && msg.data) {
              window.dispatchEvent(new CustomEvent('subnova-mux-progress', { detail: msg.data }));
            } else if (msg.event === 'whisper_download_progress' && msg.data) {
              window.dispatchEvent(new CustomEvent('subnova-whisper-download-progress', { detail: msg.data }));
            } else if (msg.event === 'whisper_transcribe_progress' && msg.data) {
              window.dispatchEvent(new CustomEvent('subnova-whisper-transcribe-progress', { detail: msg.data }));
            } else if (msg.event === 'waveform_peaks_progress' && msg.data) {
              window.dispatchEvent(new CustomEvent('subnova-waveform-peaks-progress', { detail: msg.data }));
            } else if (msg.event === 'project_updated' && msg.data?.project_id) {
              if (activeProject && msg.data.project_id === activeProject.id) {
                triggerProjectResync(activeProject.id);
              }
            } else if (msg.event === 'task_progress' && msg.data) {
              useTaskStore.getState().applyWsTaskProgress(msg.data);
            } else if (msg.event === 'translation_progress') {
              if (activeProject && msg.data?.project_id && msg.data.project_id !== activeProject.id) return;
              const prev = useProjectStore.getState().activeJob;
              const sameJob = prev && prev.id === msg.data.job_id ? prev : null;
              const isTerminalFailureOrCancel =
                msg.data.status === 'failed' || msg.data.status === 'cancelled';
              const totalCues = msg.data.total ?? sameJob?.total_cues ?? 0;
              const rawCompleted = msg.data.completed ?? sameJob?.completed_cues ?? 0;
              const rawSkipped = msg.data.skipped_cues ?? sameJob?.skipped_cues ?? 0;
              const rawTranslated =
                msg.data.translated_cues ??
                (msg.data.status === 'running'
                  ? Math.max(0, rawCompleted - rawSkipped)
                  : sameJob?.translated_cues ?? 0);
              const completedCues = isTerminalFailureOrCancel
                ? Math.max(rawCompleted, sameJob?.completed_cues ?? 0)
                : rawCompleted;
              const skippedCues = isTerminalFailureOrCancel
                ? Math.max(rawSkipped, sameJob?.skipped_cues ?? 0)
                : rawSkipped;
              const translatedCues = isTerminalFailureOrCancel
                ? Math.max(rawTranslated, sameJob?.translated_cues ?? 0)
                : rawTranslated;
              const currentBatch = isTerminalFailureOrCancel
                ? Math.max(msg.data.current_batch ?? sameJob?.current_batch ?? 0, sameJob?.current_batch ?? 0)
                : (msg.data.current_batch ?? sameJob?.current_batch ?? 0);
              const computedUntranslated = Math.max(0, totalCues - translatedCues - skippedCues);
              const rawUntranslated = isTerminalFailureOrCancel
                ? (msg.data.untranslated_cues ?? msg.data.failed_cues ?? computedUntranslated)
                : (msg.data.untranslated_cues ??
                  msg.data.failed_cues ??
                  sameJob?.untranslated_cues ??
                  0);
              const remainingUntranslated = isTerminalFailureOrCancel
                ? Math.max(0, Math.min(computedUntranslated, rawUntranslated > 0 ? rawUntranslated : computedUntranslated))
                : rawUntranslated;
              const hasFailed = remainingUntranslated > 0;
              setActiveJob({
                id: msg.data.job_id,
                project_id: msg.data.project_id,
                status: msg.data.status,
                total_cues: totalCues,
                completed_cues: completedCues,
                failed_cues: isTerminalFailureOrCancel
                  ? remainingUntranslated
                  : (msg.data.failed_cues ?? sameJob?.failed_cues ?? remainingUntranslated),
                translated_cues: translatedCues,
                skipped_cues: skippedCues,
                untranslated_cues: isTerminalFailureOrCancel
                  ? remainingUntranslated
                  : (msg.data.untranslated_cues ?? sameJob?.untranslated_cues ?? remainingUntranslated),
                untranslated_cue_ids: msg.data.untranslated_cue_ids ?? sameJob?.untranslated_cue_ids,
                current_batch: currentBatch,
                total_batches: msg.data.total_batches ?? sameJob?.total_batches ?? 0,
                error_message:
                  msg.data.status === 'failed' || (msg.data.status === 'completed' && hasFailed)
                    ? (msg.data.message || null)
                    : null,
                review_summary: msg.data.review_summary ?? sameJob?.review_summary ?? null,
                prepass_summary: msg.data.prepass_summary ?? sameJob?.prepass_summary ?? null,
              });
              if (msg.data.prepass_summary) {
                setLastPrepassSummary(msg.data.prepass_summary);
                if (
                  activeProject &&
                  (msg.data.phase === 'prepass_review_required' ||
                    (msg.data.phase === 'translating' && (msg.data.prepass_summary.classified_cues ?? 0) > 0))
                ) {
                  api.getProject(activeProject.id)
                    .then((proj) => useProjectStore.getState().syncProjectFromServer(proj))
                    .catch(() => {});
                }
                if (msg.data.phase === 'prepass_review_required' && msg.data.status === 'paused') {
                  useToastStore.getState().addToast(
                    'warning',
                    useI18nStore.getState().t('prepassPausedToast', { count: msg.data.prepass_summary.low_confidence_cues }),
                    {
                      actionLabel: useI18nStore.getState().t('prepassReviewLowConfidenceBtn', { count: msg.data.prepass_summary.low_confidence_cues }),
                      onAction: () => useProjectStore.getState().openSpeakerReviewModal('unknown'),
                      durationMs: 12000,
                    }
                  );
                  useProjectStore.getState().openSpeakerReviewModal('unknown');
                }
                if (msg.data.status === 'completed' && (msg.data.prepass_summary.low_confidence_cues ?? 0) > 0) {
                  useToastStore.getState().addToast(
                    'warning',
                    useI18nStore.getState().t('prepassLowConfDoneToast', { count: msg.data.prepass_summary.low_confidence_cues }),
                    {
                      actionLabel: useI18nStore.getState().t('prepassReviewLowConfidenceBtn', { count: msg.data.prepass_summary.low_confidence_cues }),
                      onAction: () => useProjectStore.getState().openSpeakerReviewModal('unknown'),
                      durationMs: 9000,
                    }
                  );
                }
              }
              if (msg.data.status === 'completed' && msg.data.review_summary) {
                setLastReviewSummary(msg.data.review_summary);
                if ((msg.data.review_summary.patched_cues ?? 0) > 0) {
                  useToastStore.getState().addToast(
                    'info',
                    useI18nStore.getState().t('reviewPassToastComplete', { count: msg.data.review_summary.patched_cues }),
                    {
                      actionLabel: useI18nStore.getState().t('reviewPassToastViewDiff'),
                      onAction: () => useProjectStore.getState().setReviewDiffModalOpen(true),
                      durationMs: 9000,
                    }
                  );
                }
              }
              if (msg.data.status === 'completed' && !hasFailed) {
                const completedJobId = typeof msg.data.job_id === 'string' ? msg.data.job_id : '';
                if (completedJobId && !completedTranslationJobIdsRef.current.has(completedJobId)) {
                  completedTranslationJobIdsRef.current.add(completedJobId);
                  useSupportStore.getState().recordTranslationSuccess();
                }
              }
              if (msg.data.status === 'completed' && msg.data.auto_saved_path) {
                const savedPath = String(msg.data.auto_saved_path);
                useToastStore.getState().addToast(
                  hasFailed ? 'warning' : 'success',
                  hasFailed
                    ? useI18nStore.getState().t('shellPartialCompleteSaved', { count: remainingUntranslated, path: savedPath })
                    : useI18nStore.getState().t('shellAutoSavedSameFolder', { path: savedPath }),
                  {
                    actionLabel: useI18nStore.getState().t('shellOpenFolder'),
                    onAction: () => {
                      api.openInExplorer(savedPath).catch(() => {});
                    },
                    durationMs: 7000,
                  }
                );
              }
              if (['completed', 'cancelled', 'paused', 'failed'].includes(msg.data.status)) {
                if (msg.data.status !== 'paused') {
                  setTranslatingCueIds([], 'clear');
                }
              }
            }
          } catch {}
        };

        ws.onclose = () => {
          if (!isDisposed) {
            const delay = Math.min(15000, 1500 * Math.pow(1.6, attempt));
            attempt += 1;
            reconnectTimer = setTimeout(connectWs, delay);
          }
        };

        ws.onerror = () => {
          try {
            ws?.close();
          } catch {}
        };
      } catch {
        if (!isDisposed) {
          const delay = Math.min(15000, 1500 * Math.pow(1.6, attempt));
          attempt += 1;
          reconnectTimer = setTimeout(connectWs, delay);
        }
      }
    }

    connectWs();
    return () => {
      isDisposed = true;
      if (reconnectTimer) clearTimeout(reconnectTimer);
      if (ws) ws.close();
    };
  }, []);

  const mobileTabs: Array<{ id: ActiveTab; label: string; icon: React.ComponentType<{ className?: string }>; badge?: number }> = [
    { id: 'ai_engine', label: t('tabAiEngine'), icon: Cpu },
    { id: 'works_archive', label: t('tabWorksArchive'), icon: BookMarked },
    { id: 'glossary', label: t('tabGlossary'), icon: BookOpen },
    { id: 'qa_linter', label: t('tabQaLinter'), icon: ShieldCheck, badge: qaErrorCount > 0 ? qaErrorCount : undefined },
    { id: 'sync_tools', label: t('tabSyncTools'), icon: Sliders },
  ];

  const activeTabLabel = mobileTabs.find((tab) => tab.id === activeTab)?.label ?? '';

  const renderInspectorPanel = () => (
    <>
      {activeTab === 'ai_engine' && <AIProviderPanel />}
      {activeTab === 'works_archive' && <WorksArchivePanel />}
      {activeTab === 'glossary' && <GlossaryManager />}
      {activeTab === 'qa_linter' && <QAInspector />}
      {activeTab === 'sync_tools' && <SyncToolsPanel />}
    </>
  );

  return (
    <div
      dir={dir}
      onDragEnter={handleGlobalDragEnter}
      onDragOver={handleGlobalDragOver}
      onDragLeave={handleGlobalDragLeave}
      onDrop={handleGlobalDrop}
      className={`relative flex flex-col h-screen w-screen bg-studio-canvas text-studio-primary overflow-hidden overflow-x-hidden font-sans ${
        reducedVisualEffects ? 'subnova-reduced-fx' : ''
      }`}
    >
      {isGlobalDragOver && !isProjectsHubOpen && (
        <div className="fixed inset-0 z-40 pointer-events-none bg-studio-canvas/85 border-4 border-dashed border-accent-primary flex items-center justify-center">
          <div className="px-6 py-4 rounded-panel bg-studio-elevated border border-accent-primary/60 text-center">
            <p className="text-sm font-semibold text-accent-primary">{t('shellDropToOpen')}</p>
            <p className="text-xs text-studio-secondary mt-1">MKV, MP4, WEBM, SRT, ASS, VTT</p>
          </div>
        </div>
      )}
      <TopBar
        onOpenCommandPalette={() => setIsCommandPaletteOpen(true)}
        onOpenExportModal={() => setIsExportModalOpen(true)}
        onOpenSettingsModal={() => setIsSettingsModalOpen(true)}
        onOpenProjectsHub={() => setIsProjectsHubOpen(true)}
        onOpenBatchModal={() => useBatchStore.getState().openModal()}
        onOpenSeriesBibleModal={() => setIsSeriesBibleModalOpen(true)}
        onOpenSnapshotsModal={() => setIsSnapshotsModalOpen(true)}
        onOpenWhisperModal={() => setIsWhisperModalOpen(true)}
        onOpenSupportModal={() => useSupportStore.getState().openModal('manual')}
        focusMode={focusMode}
        onToggleFocusMode={() => setFocusMode((f) => !f)}
      />

      <div className="flex flex-1 overflow-hidden min-w-0">
        {!focusMode && (
          <Sidebar
            activeTab={activeTab}
            setActiveTab={setActiveTab}
            isCollapsed={isSidebarCollapsed}
            setIsCollapsed={setIsSidebarCollapsed}
            qaCount={qaErrorCount}
          />
        )}

        {!focusMode && !isSidebarCollapsed && !isCompactViewport && (
          <>
            <aside
              style={{ width: `${sidebarWidth}px` }}
              className="hidden sm:flex min-w-[260px] max-w-[480px] h-full bg-studio-surface border-e border-studio-border-subtle flex-col overflow-hidden shrink-0"
            >
              {renderInspectorPanel()}
            </aside>
            <div className="hidden sm:flex shrink-0">
              <SplitPaneResizer
                orientation="vertical"
                ariaLabel={t('shellResizeInspectorAria')}
                onResize={(delta) => setSidebarWidth((w) => Math.max(260, Math.min(480, w + delta)))}
              />
            </div>
          </>
        )}

        <main className="flex-1 flex flex-col p-2 gap-1.5 overflow-hidden overflow-x-hidden bg-studio-canvas min-w-0">
          {!focusMode && (
            <>
              <div
                style={isCompactViewport ? undefined : { height: `${topPaneHeightPct}%` }}
                className="h-[220px] sm:h-auto sm:min-h-[180px] min-w-0 grid grid-cols-1 xl:grid-cols-[1.15fr_1fr] gap-2 shrink-0"
              >
                <div className="h-full overflow-hidden min-w-0 min-h-0">
                  <VideoPlayer />
                </div>
                <div className="h-full overflow-hidden hidden xl:block min-w-0 min-h-0">
                  <WaveformTimeline />
                </div>
              </div>
              <div className="hidden sm:block shrink-0">
                <SplitPaneResizer
                  orientation="horizontal"
                  ariaLabel={t('shellResizeVideoSplitAria')}
                  onResize={(delta) =>
                    setTopPaneHeightPct((pct) => {
                      const next = pct + (delta / Math.max(400, window.innerHeight)) * 100;
                      return Math.max(22, Math.min(68, next));
                    })
                  }
                />
              </div>
            </>
          )}

          <div className="flex-1 overflow-hidden min-h-[180px] min-w-0">
            <BilingualSubtitleGrid onOpenProjectsHub={() => setIsProjectsHubOpen(true)} />
          </div>
        </main>
      </div>

      {/* Mobile Inspector Bottom Sheet */}
      {!focusMode && !isSidebarCollapsed && isCompactViewport && (
        <div className="sm:hidden fixed inset-0 z-30 flex flex-col justify-end bg-black/50">
          <div
            className="flex-1"
            onClick={() => setIsSidebarCollapsed(true)}
            aria-hidden="true"
          />
          <section
            aria-label={activeTabLabel}
            className="w-full max-h-[70vh] rounded-t-panel bg-studio-surface border-t border-studio-border flex flex-col overflow-hidden"
          >
            <div className="flex items-center justify-between px-3 py-1 border-b border-studio-border-subtle shrink-0">
              <span className="text-xs font-semibold text-studio-primary truncate">
                {activeTabLabel}
              </span>
              <button
                type="button"
                onClick={() => setIsSidebarCollapsed(true)}
                aria-label={t('collapsePanel')}
                className="min-h-[44px] min-w-[44px] flex items-center justify-center rounded-control text-studio-secondary hover:text-studio-primary hover:bg-studio-hover transition-colors"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="flex-1 overflow-y-auto min-h-0">
              {renderInspectorPanel()}
            </div>
          </section>
        </div>
      )}

      {/* Mobile Bottom Action Bar */}
      {!focusMode && (
        <nav
          aria-label={t('shellStudioToolsAria')}
          className="sm:hidden flex items-center justify-around bg-studio-surface border-t border-studio-border shrink-0 px-1 py-0.5 select-none"
        >
          {mobileTabs.map((tab) => {
            const Icon = tab.icon;
            const isActive = activeTab === tab.id && !isSidebarCollapsed;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => {
                  if (activeTab === tab.id && !isSidebarCollapsed) {
                    setIsSidebarCollapsed(true);
                  } else {
                    setActiveTab(tab.id);
                    setIsSidebarCollapsed(false);
                  }
                }}
                aria-label={tab.label}
                aria-pressed={isActive}
                className={`relative flex-1 min-h-[44px] flex flex-col items-center justify-center gap-0.5 rounded-control text-[10px] font-medium transition-colors ${
                  isActive
                    ? 'bg-accent-soft text-accent-primary'
                    : 'text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
                }`}
              >
                <Icon className="w-4 h-4 shrink-0" />
                <span className="truncate max-w-[64px]">{tab.label}</span>
                {tab.badge !== undefined && (
                  <span
                    dir="ltr"
                    className="absolute top-1 end-2 px-1 py-0.5 rounded-badge text-[10px] leading-none font-mono font-semibold bg-status-danger text-white tabular-nums ltr-isolated"
                  >
                    {tab.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      )}

      {/* Modals & Overlays */}
      {isCommandPaletteOpen && (
        <Suspense fallback={null}>
          <CommandPalette
            isOpen={isCommandPaletteOpen}
            onClose={() => setIsCommandPaletteOpen(false)}
            onOpenExportModal={() => setIsExportModalOpen(true)}
          />
        </Suspense>
      )}

      {isProjectsHubOpen && (
        <Suspense fallback={null}>
          <ProjectsHub
            isOpen={isProjectsHubOpen}
            onClose={() => setIsProjectsHubOpen(false)}
            onOpenExtractor={(mediaPath, tracks) => {
              setExtractorState({ isOpen: true, mediaPath, tracks });
            }}
            pendingDrop={pendingDrop}
            onConsumePendingDrop={() => setPendingDrop(null)}
          />
        </Suspense>
      )}

      {extractorState.isOpen && (
        <Suspense fallback={null}>
          <TrackExtractorModal
            isOpen={extractorState.isOpen}
            onClose={() => setExtractorState({ isOpen: false, mediaPath: '', tracks: [] })}
            mediaPath={extractorState.mediaPath}
            tracks={extractorState.tracks}
          />
        </Suspense>
      )}

      {isExportModalOpen && (
        <Suspense fallback={null}>
          <ExportMuxModal isOpen={isExportModalOpen} onClose={() => setIsExportModalOpen(false)} />
        </Suspense>
      )}

      {isSettingsModalOpen && (
        <Suspense fallback={null}>
          <ProviderSettingsModal
            isOpen={isSettingsModalOpen}
            onClose={() => setIsSettingsModalOpen(false)}
            onOpenOnboarding={() => setIsOnboardingOpen(true)}
            onOpenSupportModal={() => useSupportStore.getState().openModal('manual')}
          />
        </Suspense>
      )}

      {isSupportModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <SupportProjectModal />
          </Suspense>
        </ErrorBoundary>
      )}

      {isOnboardingOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <OnboardingWizardModal
              isOpen={isOnboardingOpen}
              onClose={() => setIsOnboardingOpen(false)}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {isSeriesBibleModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <SeriesBibleModal
              isOpen={isSeriesBibleModalOpen}
              onClose={() => setIsSeriesBibleModalOpen(false)}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {isSpeakerReviewModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <SpeakerReviewModal
              isOpen={isSpeakerReviewModalOpen}
              onClose={closeSpeakerReviewModal}
              onProceedToTranslation={() => {
                const curJob = useProjectStore.getState().activeJob;
                if (curJob && curJob.status === 'paused' && curJob.prepass_summary?.paused_for_review) {
                  api.resumeTranslation(curJob.id).catch(() => {});
                  closeSpeakerReviewModal();
                  return;
                }
                setActiveTab('ai_engine');
                setIsSidebarCollapsed(false);
              }}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {isWhisperModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <WhisperModal
              isOpen={isWhisperModalOpen}
              onClose={() => setIsWhisperModalOpen(false)}
            />
          </Suspense>
        </ErrorBoundary>
      )}

      {isUpdateModalOpen && (
        <ErrorBoundary>
          <Suspense fallback={null}>
            <UpdateBannerModal />
          </Suspense>
        </ErrorBoundary>
      )}

      {isSnapshotsModalOpen && (
        <Suspense fallback={null}>
          <SnapshotDiffModal isOpen={isSnapshotsModalOpen} onClose={() => setIsSnapshotsModalOpen(false)} />
        </Suspense>
      )}

      {isReviewDiffModalOpen && (
        <Suspense fallback={null}>
          <ReviewDiffModal
            isOpen={isReviewDiffModalOpen}
            onClose={() => setReviewDiffModalOpen(false)}
            onOpenSnapshots={() => setIsSnapshotsModalOpen(true)}
          />
        </Suspense>
      )}

      {isBatchModalOpen && (
        <Suspense fallback={null}>
          <BatchQueueModal />
        </Suspense>
      )}

      {isWorkStudioOpen && (
        <Suspense fallback={null}>
          <WorkStudioModal />
        </Suspense>
      )}

      {isResearchOpen && (
        <Suspense fallback={null}>
          <DeepResearchModal
            isOpen={isResearchOpen}
            onClose={closeResearch}
            targetWorkId={researchInitialWorkId}
          />
        </Suspense>
      )}
      <TokenCounterWidget />
      <TaskProgressCenter />
      <ToastContainer />
      <ConfirmDialog />
    </div>
  );
};
