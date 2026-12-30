import React, { useEffect, useState } from 'react';
import { useBatchStore } from '../../store/batchStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useWorksStore } from '../../store/worksStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { SeriesBible, SubtitleFetchSearchResponse } from '../../core/types';
import { ScannedFileItem } from '../../core/batchTypes';
import { formatUserError } from '../../core/errorFormatter';
import { openLocalPathFlow } from '../../services/mediaTasks';
import { BatchEpisodeRow } from './BatchEpisodeRow';
import { BatchOptionsCard } from './BatchOptionsCard';
import {
  FolderOpen,
  Play,
  Pause,
  X,
  Loader2,
  AlertCircle,
  Layers,
  FolderCheck,
  Plus,
  RotateCcw,
  History,
  Trash2,
  ExternalLink,
  Download,
  Subtitles,
  Hash,
} from 'lucide-react';

export const BatchQueueModal: React.FC = () => {
  const settingsConfig = useSettingsStore((s) => s.config);
  const currentProject = useProjectStore((s) => s.currentProject);
  const addToast = useToastStore((s) => s.addToast);
  const requestConfirm = useToastStore((s) => s.requestConfirm);
  const t = useI18nStore((s) => s.t);

  const {
    isModalOpen,
    closeModal,
    folderPath,
    setFolderPath,
    outputDir,
    setOutputDir,
    outputSuffix,
    setOutputSuffix,
    glossaryProjectId,
    setGlossaryProjectId,
    workId,
    setWorkId,
    seriesBibleId,
    setSeriesBibleId,
    seasonProgress,
    preserveSourceStyle,
    setPreserveSourceStyle,
    bidiRlmAnchor,
    setBidiRlmAnchor,
    runQaGate,
    setRunQaGate,
    autoFixBeforeExport,
    setAutoFixBeforeExport,
    pauseExportOnErrors,
    setPauseExportOnErrors,
    overrides,
    setOverride,
    syncOverridesFromConfig,
    isScanning,
    queueItems,
    scanFolder,
    addManualFile,
    removeQueueItem,
    moveQueueItem,
    selectedFilenames,
    selectedTracks,
    toggleSelectFile,
    selectAllFiles,
    deselectAllFiles,
    setTrackForFile,
    outputMode,
    setOutputMode,
    subFormat,
    setSubFormat,
    continueOnError,
    setContinueOnError,
    activeJob,
    batchHistory,
    isLoadingHistory,
    isProcessing,
    errorMessage,
    clearError,
    startBatch,
    applyLiveConfig,
    retryFailedBatch,
    retrySingleEpisode,
    pauseBatch,
    resumeBatch,
    cancelBatch,
    refreshJobStatus,
    loadBatchHistory,
    selectHistoryJob,
    deleteHistoryJob,
  } = useBatchStore();

  const [activeTab, setActiveTab] = useState<'queue' | 'history'>('queue');
  const [projects, setProjects] = useState<{ id: string; name: string }[]>([]);
  const [seriesBibles, setSeriesBibles] = useState<SeriesBible[]>([]);
  const [subFetchTarget, setSubFetchTarget] = useState<ScannedFileItem | null>(null);
  const [subFetchResult, setSubFetchResult] = useState<SubtitleFetchSearchResponse | null>(null);
  const [isSearchingSubs, setIsSearchingSubs] = useState(false);
  const [subFetchError, setSubFetchError] = useState<string | null>(null);
  const [downloadingFileId, setDownloadingFileId] = useState<string | null>(null);
  const works = useWorksStore((s) => s.works);
  const fetchWorks = useWorksStore((s) => s.fetchWorks);

  // Sync studio settings & project list when modal opens
  useEffect(() => {
    if (!isModalOpen) {
      setSubFetchTarget(null);
      setSubFetchResult(null);
      setSubFetchError(null);
      return;
    }
    syncOverridesFromConfig(settingsConfig);
    if (currentProject?.id && glossaryProjectId === null) {
      setGlossaryProjectId(currentProject.id);
    }
    api.getProjects().then((list) => setProjects(list.map((p: any) => ({ id: p.id, name: p.name })))).catch(() => {});
    api.listSeriesBibles().then((res) => setSeriesBibles(res.bibles || [])).catch(() => {});
    fetchWorks().catch(() => {});
    if (currentProject?.work_id && workId === null) {
      setWorkId(currentProject.work_id);
    }
    if (currentProject?.series_bible_id && seriesBibleId === null) {
      setSeriesBibleId(currentProject.series_bible_id);
    }
    loadBatchHistory();
  }, [isModalOpen]);

  // Escape key close
  useEffect(() => {
    if (!isModalOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeModal();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isModalOpen, closeModal]);

  // Live polling while batch is running and tab is visible
  useEffect(() => {
    if (!isModalOpen || !activeJob) return;
    if (activeJob.status === 'paused') {
      refreshJobStatus();
      return;
    }
    if (activeJob.status !== 'running') return;

    let timer: ReturnType<typeof setInterval> | null = null;
    const stopPolling = () => {
      if (timer) {
        clearInterval(timer);
        timer = null;
      }
    };
    const startPolling = () => {
      if (timer || document.hidden) return;
      timer = setInterval(() => {
        refreshJobStatus();
      }, 2000);
    };
    const handleVisibilityChange = () => {
      if (document.hidden) {
        stopPolling();
      } else {
        refreshJobStatus();
        startPolling();
      }
    };

    if (!document.hidden) {
      refreshJobStatus();
      startPolling();
    }
    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      stopPolling();
    };
  }, [isModalOpen, activeJob?.id, activeJob?.status]);

  if (!isModalOpen) return null;

  const handleBrowseFolder = async () => {
    try {
      const res = await api.browseFolder(folderPath || undefined);
      if (res.folder_path) {
        setFolderPath(res.folder_path);
        await scanFolder(res.folder_path);
      }
    } catch (e: any) {
      addToast('error', e?.message || t('batchBrowseFolderFailed'));
    }
  };

  const handleBrowseOutputDir = async () => {
    try {
      const res = await api.browseFolder(outputDir || folderPath || undefined);
      if (res.folder_path) setOutputDir(res.folder_path);
    } catch (e: any) {
      addToast('error', e?.message || t('batchSelectOutputFailed'));
    }
  };

  const handleAddSingleFile = async () => {
    try {
      const res = await api.browseFile();
      if (res.file_path && res.filename) {
        addManualFile(res.file_path, res.filename);
      }
    } catch (e: any) {
      addToast('error', e?.message || t('batchAddFileFailed'));
    }
  };

  const handleStart = async () => {
    try {
      await startBatch({ ...settingsConfig });
      addToast('success', t('batchStartedToast'));
    } catch (e: any) {
      addToast('error', e?.message || t('batchStartFailed'));
    }
  };

  const handleApplyLive = async () => {
    try {
      await applyLiveConfig({ ...settingsConfig });
      addToast('success', t('batchUpdatedToast'));
    } catch (e: any) {
      addToast('error', e?.message || t('batchUpdateFailed'));
    }
  };

  const handleConfirmCancel = () => {
    requestConfirm({
      title: t('batchCancelBtn'),
      message: t('batchCancelConfirm'),
      destructive: true,
      onConfirm: async () => {
        await cancelBatch();
        addToast('warning', t('batchCancelledToast'));
      },
    });
  };

  const handleOpenSubFetch = async (item: ScannedFileItem) => {
    setSubFetchTarget(item);
    setSubFetchResult(null);
    setSubFetchError(null);
    setIsSearchingSubs(true);
    try {
      const res = await api.searchSourceSubtitles({ media_path: item.file_path });
      setSubFetchResult(res);
    } catch (e: any) {
      setSubFetchError(formatUserError(e));
    } finally {
      setIsSearchingSubs(false);
    }
  };

  const handleDownloadSourceSub = async (fileId: string) => {
    if (downloadingFileId) return;
    setDownloadingFileId(fileId);
    try {
      const res = await api.downloadSourceSubtitle({
        file_id: fileId,
        save_dir: outputDir || undefined,
      });
      addToast(
        'success',
        res.saved_path ? `${t('subFetchDownloadedToast')}: ${res.saved_path}` : t('subFetchDownloadedToast'),
        res.saved_path
          ? {
              actionLabel: t('shellOpenFolder'),
              onAction: () => {
                api.openInExplorer(res.saved_path!).catch(() => {});
              },
              durationMs: 6000,
            }
          : undefined
      );
    } catch (e: any) {
      addToast('error', formatUserError(e));
    } finally {
      setDownloadingFileId(null);
    }
  };

  const totalSelected = selectedFilenames.size;
  const isRunning = activeJob?.status === 'running';
  const isPaused = activeJob?.status === 'paused';
  const isCompleted = activeJob?.status === 'completed';
  const completedCount = activeJob?.completed_episodes || 0;
  const failedCount = activeJob?.failed_episodes || 0;
  const skippedOrFailedEpisodes = (activeJob?.episodes || []).filter(
    (e) => e.status === 'failed' || e.status === 'skipped'
  );
  const totalCount = activeJob?.total_episodes || totalSelected;
  const progressPercent = totalCount > 0 ? Math.round(((completedCount + failedCount) / totalCount) * 100) : 0;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={closeModal}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="batch-modal-title"
        onClick={(e) => e.stopPropagation()}
        className="bg-obsidian-canvas border border-obsidian-border rounded-xl w-full max-w-5xl shadow-2xl flex flex-col max-h-[88vh] overflow-hidden"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-6 py-4 border-b border-obsidian-border bg-obsidian-card">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-lg bg-brand-primary/15 border border-brand-primary/40 flex items-center justify-center text-brand-primary">
              <Layers className="w-4 h-4" />
            </div>
            <div>
              <h2 id="batch-modal-title" className="text-sm font-bold text-studio-primary">
                {t('batchTitle')}
              </h2>
              <p className="text-[11px] text-studio-secondary">{t('batchSubtitle')}</p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <div className="flex items-center bg-obsidian-canvas p-0.5 rounded-lg border border-obsidian-border text-xs">
              <button
                type="button"
                onClick={() => setActiveTab('queue')}
                className={`px-3 py-1 rounded-md font-medium transition-colors ${
                  activeTab === 'queue' ? 'bg-brand-primary text-slate-950 font-bold' : 'text-studio-secondary hover:text-studio-primary'
                }`}
              >
                {t('batchTabQueue')}
              </button>
              <button
                type="button"
                onClick={() => {
                  setActiveTab('history');
                  loadBatchHistory();
                }}
                className={`px-3 py-1 rounded-md font-medium flex items-center gap-1.5 transition-colors ${
                  activeTab === 'history' ? 'bg-brand-primary text-slate-950 font-bold' : 'text-studio-secondary hover:text-studio-primary'
                }`}
              >
                <History className="w-3.5 h-3.5" />
                <span>{t('batchTabHistory')}</span>
              </button>
            </div>

            <button
              type="button"
              onClick={closeModal}
              aria-label={t('closeBtn')}
              className="p-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover"
            >
              <X className="w-5 h-5" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="p-5 flex flex-col gap-4 overflow-y-auto flex-1">
          {errorMessage && (
            <div role="alert" className="bg-rose-950/70 border border-rose-700/60 p-3 rounded-lg flex items-center justify-between text-xs text-status-danger">
              <div className="flex items-center gap-2">
                <AlertCircle className="w-4 h-4 text-rose-400 shrink-0" />
                <span>{errorMessage}</span>
              </div>
              <button
                type="button"
                onClick={clearError}
                aria-label={t('toastCloseAria')}
                className="text-rose-300 hover:text-rose-100 px-1.5"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          )}

          {activeTab === 'history' ? (
            <div className="flex flex-col gap-2">
              {isLoadingHistory ? (
                <div className="flex justify-center py-10 text-studio-secondary">
                  <Loader2 className="w-6 h-6 animate-spin" />
                </div>
              ) : batchHistory.length === 0 ? (
                <div className="text-center py-10 text-xs text-studio-muted">{t('batchHistoryEmpty')}</div>
              ) : (
                batchHistory.map((job) => (
                  <div
                    key={job.id}
                    className="flex items-center justify-between p-3.5 rounded-lg bg-obsidian-card border border-obsidian-border text-xs"
                  >
                    <div className="flex flex-col gap-1 min-w-0">
                      <span className="font-bold text-studio-primary truncate">{job.name}</span>
                      <span className="text-[11px] text-studio-secondary font-mono tabular-nums">
                        {job.completed_episodes ?? 0}/{job.total_episodes ?? (job.episodes?.length ?? 0)} •{' '}
                        {job.status === 'running'
                          ? t('batchStatusRunning')
                          : job.status === 'completed'
                            ? t('batchStatusCompleted')
                            : job.status === 'paused'
                              ? t('batchStatusPaused')
                              : job.status}
                        {job.config?.batch_size
                          ? ` • ${t('batchHistorySizeSuffix', { size: job.config.batch_size })}`
                          : ''}
                      </span>
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <button
                        type="button"
                        onClick={async () => {
                          await selectHistoryJob(job);
                          setActiveTab('queue');
                        }}
                        className="px-2.5 py-1 rounded bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-brand-primary text-xs"
                      >
                        {t('batchHistoryOpen')}
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          requestConfirm({
                            title: t('confirmDeleteTitle'),
                            message: t('batchHistoryDeleteConfirm', { name: job.name }),
                            destructive: true,
                            onConfirm: () => deleteHistoryJob(job.id),
                          })
                        }
                        aria-label={t('batchDeleteHistoryAria')}
                        className="p-1.5 rounded hover:bg-rose-950/60 text-studio-secondary hover:text-rose-400"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>
          ) : (
            <>
              {/* Folder & File Picker */}
              <div className="flex flex-wrap items-center gap-2">
                <div className="flex-1 min-w-[240px] flex items-center gap-2 bg-obsidian-card border border-obsidian-border rounded-lg px-3 py-2 text-xs text-studio-primary">
                  <FolderOpen className="w-4 h-4 text-brand-primary shrink-0" />
                  <input
                    type="text"
                    value={folderPath}
                    onChange={(e) => setFolderPath(e.target.value)}
                    placeholder={t('batchFolderPlaceholder')}
                    className="bg-transparent border-none outline-none flex-1 font-mono text-[11px] ltr-isolated"
                  />
                </div>
                <button
                  type="button"
                  onClick={handleBrowseFolder}
                  className="px-3 py-2 rounded-lg bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-studio-primary text-xs font-medium flex items-center gap-1.5"
                >
                  <FolderOpen className="w-3.5 h-3.5 text-brand-primary" />
                  <span>{t('batchBrowseFolder')}</span>
                </button>
                <button
                  type="button"
                  onClick={handleAddSingleFile}
                  className="px-3 py-2 rounded-lg bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-studio-primary text-xs font-medium flex items-center gap-1.5"
                >
                  <Plus className="w-3.5 h-3.5 text-signal-cyan" />
                  <span>{t('batchAddFile')}</span>
                </button>
                <button
                  type="button"
                  onClick={() => scanFolder(folderPath)}
                  disabled={isScanning || !folderPath.trim()}
                  className="px-4 py-2 rounded-lg bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 text-xs font-bold flex items-center gap-1.5"
                >
                  {isScanning ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <FolderCheck className="w-3.5 h-3.5" />}
                  <span>{t('batchScanBtn')}</span>
                </button>
              </div>

              {/* Active Job Telemetry */}
              {activeJob && (
                <div className="bg-obsidian-card border border-brand-primary/30 p-4 rounded-xl flex flex-col gap-2.5">
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-bold text-studio-primary">
                      {isRunning ? t('batchStatusRunning') : isCompleted ? t('batchStatusCompleted') : isPaused ? t('batchStatusPaused') : activeJob.status}
                    </span>
                    <div className="flex items-center gap-3">
                      <span className="font-mono text-studio-secondary text-[11px] tabular-nums">
                        {t('batchTelemetryCounts', {
                          completed: completedCount,
                          total: totalCount,
                          failed: failedCount,
                        })}
                      </span>
                      {(outputDir || folderPath) && (
                        <button
                          type="button"
                          onClick={() => api.openInExplorer(outputDir || folderPath)}
                          className="text-brand-primary hover:underline flex items-center gap-1 text-[11px]"
                        >
                          <ExternalLink className="w-3 h-3" />
                          <span>{t('batchOpenFolder')}</span>
                        </button>
                      )}
                    </div>
                  </div>
                  <div className="w-full h-2 rounded-full bg-obsidian-hover overflow-hidden">
                    <div
                      className="h-full bg-gradient-to-r from-brand-primary to-emerald-400 transition-all duration-300"
                      style={{ width: `${progressPercent}%` }}
                    />
                  </div>
                </div>
              )}

              {/* Skipped / Failed Episodes Alert Banner */}
              {skippedOrFailedEpisodes.length > 0 && (
                <div
                  role="alert"
                  className="bg-amber-950/50 border border-amber-700/60 p-3.5 rounded-xl flex flex-col gap-2 text-xs"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 text-status-warning font-bold">
                      <AlertCircle className="w-4 h-4 text-amber-400 shrink-0" />
                      <span>
                        {t('batchSkippedBanner', { count: skippedOrFailedEpisodes.length })}
                      </span>
                    </div>
                    {!isRunning && (
                      <button
                        type="button"
                        onClick={retryFailedBatch}
                        className="px-3 py-1 rounded-md bg-amber-600 hover:bg-amber-500 text-slate-950 font-bold text-[11px] flex items-center gap-1.5 shrink-0"
                      >
                        <RotateCcw className="w-3 h-3" />
                        <span>{t('batchRetryRemainingCount', { count: skippedOrFailedEpisodes.length })}</span>
                      </button>
                    )}
                  </div>
                  <div className="flex flex-col gap-1 text-[11px] text-status-warning/90 max-h-24 overflow-y-auto">
                    {skippedOrFailedEpisodes.map((ep) => (
                      <div key={ep.id} className="flex items-center justify-between gap-2 bg-obsidian-canvas/60 px-2.5 py-1 rounded">
                        <span className="font-mono ltr-isolated truncate max-w-[220px]">{ep.filename}</span>
                        <span className="text-rose-300 truncate flex-1 text-end">
                          {ep.error_message ? formatUserError(ep.error_message) : t('batchUnknownReason')}
                        </span>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {/* Shared Season Series Bible Selector & Live TM Progress */}
              <div className="p-3.5 rounded-xl bg-obsidian-card border border-indigo-500/30 flex flex-col gap-2.5 text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-col gap-0.5">
                    <label className="font-semibold text-indigo-300">
                      {t('seasonBibleLabel')}
                    </label>
                    <span className="text-[11px] text-studio-secondary">{t('seasonOrderHint')}</span>
                  </div>
                  <select
                    value={seriesBibleId ?? ''}
                    onChange={(e) => setSeriesBibleId(e.target.value || null)}
                    className="min-w-[220px] px-2.5 py-1.5 rounded-md bg-obsidian-canvas border border-obsidian-border text-studio-primary text-xs focus:outline-none focus:border-indigo-500"
                  >
                    <option value="">{t('seasonBibleNone')}</option>
                    {seriesBibles.map((sb) => (
                      <option key={sb.id} value={sb.id}>
                        {sb.title}
                        {sb.arabic_title ? ` (${sb.arabic_title})` : ''} ({sb.characters.length})
                      </option>
                    ))}
                  </select>
                </div>

                {seasonProgress && activeJob && seasonProgress.batch_id === activeJob.id && (
                  <div className="pt-2 border-t border-obsidian-border/70 flex flex-col gap-1.5">
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                      <span className="font-semibold text-emerald-300">
                        {t('seasonProgressTitle')}
                      </span>
                      <div className="flex items-center gap-3 text-studio-secondary tabular-nums">
                        <span>
                          {t('seasonTmPropagated')}: <strong className="text-indigo-300">{seasonProgress.tm_entries_propagated}</strong>
                        </span>
                        {seasonProgress.active_episode_id && (
                          <span className="text-studio-secondary">
                            {t('seasonActiveEpisode')}:{' '}
                            {activeJob.episodes.find((ep) => ep.id === seasonProgress.active_episode_id)?.filename ||
                              seasonProgress.active_episode_id}
                          </span>
                        )}
                        <span className="font-mono text-emerald-300">
                          {Math.round(seasonProgress.progress_percent)}%
                        </span>
                      </div>
                    </div>
                    <div className="w-full h-1.5 rounded-full bg-obsidian-hover overflow-hidden">
                      <div
                        className="h-full bg-gradient-to-r from-indigo-500 to-emerald-400 transition-all duration-300"
                        style={{ width: `${Math.min(100, Math.max(0, seasonProgress.progress_percent))}%` }}
                      />
                    </div>
                  </div>
                )}
              </div>

              {/* Full Flexible Batch Customization Card */}
              <BatchOptionsCard
                outputMode={outputMode}
                setOutputMode={setOutputMode}
                continueOnError={continueOnError}
                setContinueOnError={setContinueOnError}
                subFormat={subFormat}
                setSubFormat={setSubFormat}
                outputDir={outputDir}
                setOutputDir={setOutputDir}
                onBrowseOutputDir={handleBrowseOutputDir}
                outputSuffix={outputSuffix}
                setOutputSuffix={setOutputSuffix}
                glossaryProjectId={glossaryProjectId}
                setGlossaryProjectId={setGlossaryProjectId}
                projects={projects}
                workId={workId}
                setWorkId={setWorkId}
                works={works}
                preserveSourceStyle={preserveSourceStyle}
                setPreserveSourceStyle={setPreserveSourceStyle}
                bidiRlmAnchor={bidiRlmAnchor}
                setBidiRlmAnchor={setBidiRlmAnchor}
                overrides={overrides}
                setOverride={setOverride}
                canApplyLive={Boolean(activeJob && (isRunning || isPaused))}
                onApplyLive={handleApplyLive}
              />

              {/* Post-Batch QA Gate Options */}
              <div className="flex flex-wrap items-center gap-4 px-3 py-2 rounded-lg bg-obsidian-card border border-obsidian-border text-[11px] text-studio-secondary">
                <label className="inline-flex items-center gap-1.5 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={runQaGate}
                    onChange={(e) => setRunQaGate(e.target.checked)}
                    className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
                  />
                  <span>{t('batchQaGateCheck')}</span>
                </label>
                <label className={`inline-flex items-center gap-1.5 ${runQaGate ? 'cursor-pointer' : 'opacity-45 cursor-not-allowed'}`}>
                  <input
                    type="checkbox"
                    disabled={!runQaGate}
                    checked={autoFixBeforeExport}
                    onChange={(e) => setAutoFixBeforeExport(e.target.checked)}
                    className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
                  />
                  <span>{t('batchAutoFixBeforeExport')}</span>
                </label>
                <label className={`inline-flex items-center gap-1.5 ${runQaGate ? 'cursor-pointer' : 'opacity-45 cursor-not-allowed'}`}>
                  <input
                    type="checkbox"
                    disabled={!runQaGate}
                    checked={pauseExportOnErrors}
                    onChange={(e) => setPauseExportOnErrors(e.target.checked)}
                    className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
                  />
                  <span>{t('batchPauseOnErrors')}</span>
                </label>
              </div>

              {/* Episodes Queue List */}
              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-semibold text-studio-secondary">
                    {t('batchEpisodeListTitle', { selected: totalSelected, total: queueItems.length })}
                  </span>
                  {queueItems.length > 0 && (
                    <div className="flex items-center gap-2">
                      <button type="button" onClick={selectAllFiles} className="text-brand-primary hover:underline text-[11px]">
                        {t('batchSelectAll')}
                      </button>
                      <button type="button" onClick={deselectAllFiles} className="text-studio-secondary hover:text-studio-primary text-[11px]">
                        {t('batchDeselectAll')}
                      </button>
                    </div>
                  )}
                </div>

                {queueItems.length === 0 ? (
                  <div className="border border-dashed border-obsidian-border rounded-xl p-8 text-center text-xs text-studio-muted">
                    {t('batchNoEpisodes')}
                  </div>
                ) : (
                  <div className="flex flex-col gap-1.5 max-h-64 overflow-y-auto pe-1">
                    {queueItems.map((item, idx) => {
                      const epStatus = (activeJob?.episodes || []).find((e) => e.file_path === item.file_path);
                      const isVideoItem = item.file_type === 'video';
                      const isActiveFetch = subFetchTarget?.file_path === item.file_path;
                      return (
                        <div key={item.file_path} className="flex items-center gap-1.5">
                          <div className="flex-1 min-w-0">
                            <BatchEpisodeRow
                              item={item}
                              index={idx}
                              total={queueItems.length}
                              isSelected={selectedFilenames.has(item.filename)}
                              selectedTrack={selectedTracks[item.filename]}
                              episodeStatus={epStatus}
                              onToggleSelect={() => toggleSelectFile(item.filename)}
                              onTrackChange={(trackIdx) => setTrackForFile(item.filename, trackIdx)}
                              onMoveUp={() => moveQueueItem(idx, -1)}
                              onMoveDown={() => moveQueueItem(idx, 1)}
                              onRemove={() => removeQueueItem(item.filename)}
                              onRetryRemaining={epStatus ? () => retrySingleEpisode(epStatus.id) : undefined}
                              onOpenInEditor={
                                epStatus && (epStatus.project_id || epStatus.output_sub_path)
                                  ? async () => {
                                      try {
                                        if (epStatus.project_id) {
                                          await useProjectStore.getState().flushPendingSave();
                                          const proj = await api.getProject(epStatus.project_id);
                                          useProjectStore.getState().setProject(proj);
                                          const player = usePlayerStore.getState();
                                          if (proj.media_path) {
                                            player.setAudioSrc(null);
                                            player.setVideoSrc(`/media/stream?path=${encodeURIComponent(proj.media_path)}`);
                                          } else {
                                            player.setVideoSrc(null);
                                            player.setAudioSrc(null);
                                            player.setDurationMs(0);
                                            player.setCurrentTimeMs(0);
                                            player.setIsPlaying(false);
                                          }
                                        } else if (epStatus.output_sub_path) {
                                          await openLocalPathFlow({
                                            filePath: epStatus.output_sub_path,
                                            ingestMode: 'file_dialog',
                                            onOpenExtractor: () => {},
                                          });
                                        }
                                        closeModal();
                                        window.dispatchEvent(new CustomEvent('subnova-focus-qa-panel'));
                                      } catch (e: any) {
                                        addToast('error', e?.message || t('batchOpenEpisodeFailed'));
                                      }
                                    }
                                  : undefined
                              }
                              disabled={isRunning || isPaused}
                              retryDisabled={isRunning}
                            />
                          </div>
                          {isVideoItem && (
                            <button
                              type="button"
                              onClick={() => handleOpenSubFetch(item)}
                              title={t('subFetchBtn')}
                              className={`px-2.5 py-2 rounded-lg border text-[11px] font-medium flex items-center gap-1.5 shrink-0 transition-colors ${
                                isActiveFetch
                                  ? 'bg-indigo-950/80 border-indigo-500/60 text-accent-indigo'
                                  : 'bg-obsidian-card hover:bg-obsidian-hover border-obsidian-border text-studio-secondary hover:text-studio-primary'
                              }`}
                            >
                              <Subtitles className="w-3.5 h-3.5 text-indigo-400 shrink-0" />
                              <span className="hidden sm:inline">{t('subFetchBtn')}</span>
                            </button>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}

                {/* Inline Source Subtitle Fetcher Drawer */}
                {subFetchTarget && (
                  <div className="mt-2 p-3.5 rounded-xl bg-obsidian-card border border-indigo-500/40 flex flex-col gap-2.5 text-xs">
                    <div className="flex items-center justify-between gap-2 border-b border-obsidian-border pb-2">
                      <div className="flex items-center gap-2 min-w-0">
                        <Subtitles className="w-4 h-4 text-indigo-400 shrink-0" />
                        <div className="flex flex-col min-w-0">
                          <span className="font-semibold text-studio-primary">{t('subFetchModalTitle')}</span>
                          <span className="text-[10px] text-studio-secondary font-mono truncate ltr-isolated text-start">
                            {subFetchTarget.filename}
                          </span>
                        </div>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        {subFetchResult?.movie_hash && (
                          <span
                            title={t('subFetchHashTooltip')}
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-obsidian-canvas border border-obsidian-border text-indigo-300 font-mono text-[10px] ltr-isolated"
                          >
                            <Hash className="w-3 h-3 text-indigo-400" />
                            <span>{subFetchResult.movie_hash}</span>
                          </span>
                        )}
                        <button
                          type="button"
                          onClick={() => handleOpenSubFetch(subFetchTarget)}
                          disabled={isSearchingSubs}
                          aria-label={t('subFetchRetrySearchAria')}
                          className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary disabled:opacity-40"
                        >
                          <RotateCcw className={`w-3.5 h-3.5 ${isSearchingSubs ? 'animate-spin' : ''}`} />
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setSubFetchTarget(null);
                            setSubFetchResult(null);
                            setSubFetchError(null);
                          }}
                          aria-label={t('closeBtn')}
                          className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary"
                        >
                          <X className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>

                    {isSearchingSubs ? (
                      <div className="flex items-center justify-center gap-2 py-4 text-studio-secondary">
                        <Loader2 className="w-4 h-4 animate-spin text-indigo-400" />
                        <span>{t('subFetchSearching')}</span>
                      </div>
                    ) : subFetchError ? (
                      <div className="p-2.5 rounded-lg bg-rose-950/60 border border-rose-800/50 text-status-danger flex items-center justify-between gap-2 text-[11px]">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                          <span className="truncate">{subFetchError}</span>
                        </div>
                        <button
                          type="button"
                          onClick={() => handleOpenSubFetch(subFetchTarget)}
                          className="px-2 py-0.5 rounded bg-rose-900/80 hover:bg-rose-800 text-white shrink-0"
                        >
                          {t('altRetry')}
                        </button>
                      </div>
                    ) : subFetchResult ? (
                      <div className="flex flex-col gap-2">
                        {subFetchResult.api_key_configured === false && (
                          <div className="p-2.5 rounded-lg bg-amber-950/50 border border-amber-700/50 text-status-warning text-[11px] flex items-start gap-2">
                            <AlertCircle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
                            <span>{t('subFetchNoApiKeyHint')}</span>
                          </div>
                        )}
                        {subFetchResult.offline_fallback === true && (
                          <div className="p-2.5 rounded-lg bg-amber-950/50 border border-amber-700/50 text-status-warning text-[11px] flex items-start gap-2">
                            <AlertCircle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
                            <span>{t('subFetchOfflineHint')}</span>
                          </div>
                        )}

                        {subFetchResult.candidates.length === 0 ? (
                          <div className="py-3 text-center text-[11px] text-studio-secondary">
                            {t('subFetchNoResults')}
                          </div>
                        ) : (
                          <div className="flex flex-col gap-1.5 max-h-44 overflow-y-auto pe-1">
                            {subFetchResult.candidates.map((cand) => {
                              const isDownloading = downloadingFileId === cand.file_id;
                              return (
                                <div
                                  key={cand.file_id}
                                  className="px-3 py-2 rounded-lg bg-obsidian-canvas border border-obsidian-border flex items-center justify-between gap-3"
                                >
                                  <div className="flex flex-col gap-0.5 min-w-0">
                                    <div className="flex items-center gap-2 min-w-0">
                                      <span className="font-medium text-studio-primary truncate ltr-isolated text-start">
                                        {cand.title}
                                      </span>
                                      {cand.matched_by_hash && (
                                        <span className="px-1.5 py-0.5 rounded bg-emerald-950/70 border border-emerald-700/50 text-emerald-300 text-[10px] font-semibold shrink-0">
                                          {t('subFetchHashMatched')}
                                        </span>
                                      )}
                                    </div>
                                    <div className="flex items-center gap-2 text-[10px] text-studio-secondary font-mono ltr-isolated">
                                      <span>{cand.language.toUpperCase()}</span>
                                      <span>•</span>
                                      <span>{cand.format.toUpperCase()}</span>
                                      {cand.fps ? (
                                        <>
                                          <span>•</span>
                                          <span>{cand.fps} FPS</span>
                                        </>
                                      ) : null}
                                      <span>•</span>
                                      <span>{cand.download_count.toLocaleString()} ↓</span>
                                    </div>
                                  </div>
                                  <button
                                    type="button"
                                    onClick={() => handleDownloadSourceSub(cand.file_id)}
                                    disabled={downloadingFileId !== null}
                                    className="px-2.5 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white text-[11px] font-semibold flex items-center gap-1.5 shrink-0 transition-colors"
                                  >
                                    {isDownloading ? (
                                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                    ) : (
                                      <Download className="w-3.5 h-3.5" />
                                    )}
                                    <span>{t('subFetchDownloadBtn')}</span>
                                  </button>
                                </div>
                              );
                            })}
                          </div>
                        )}
                      </div>
                    ) : null}
                  </div>
                )}
              </div>
            </>
          )}
        </div>

        {/* Footer Controls */}
        <div className="px-6 py-3.5 border-t border-obsidian-border bg-obsidian-card flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            {skippedOrFailedEpisodes.length > 0 && !isRunning && (
              <button
                type="button"
                onClick={retryFailedBatch}
                className="px-3.5 py-2 rounded-lg bg-amber-950/60 hover:bg-amber-900/60 border border-amber-700/50 text-status-warning text-xs font-semibold flex items-center gap-1.5"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                <span>{t('batchRetryRemainingCount', { count: skippedOrFailedEpisodes.length })}</span>
              </button>
            )}
          </div>

          <div className="flex items-center gap-2">
            {isRunning && (
              <button
                type="button"
                onClick={pauseBatch}
                className="px-4 py-2 rounded-lg bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-amber-300 text-xs font-semibold flex items-center gap-1.5"
              >
                <Pause className="w-3.5 h-3.5" />
                <span>{t('batchPauseBtn')}</span>
              </button>
            )}
            {isPaused && (
              <button
                type="button"
                onClick={resumeBatch}
                className="px-4 py-2 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-white text-xs font-semibold flex items-center gap-1.5"
              >
                <Play className="w-3.5 h-3.5" />
                <span>{t('batchResumeBtn')}</span>
              </button>
            )}
            {(isRunning || isPaused) && (
              <button
                type="button"
                onClick={handleConfirmCancel}
                className="px-3.5 py-2 rounded-lg bg-rose-950/70 hover:bg-rose-900/70 border border-rose-700/50 text-status-danger text-xs font-semibold"
              >
                {t('batchCancelBtn')}
              </button>
            )}
            {!isRunning && !isPaused && (
              <button
                type="button"
                onClick={handleStart}
                disabled={isProcessing || totalSelected === 0}
                className="px-5 py-2 rounded-lg bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 text-xs font-bold flex items-center gap-2 shadow-lg shadow-brand-primary/20"
              >
                {isProcessing ? <Loader2 className="w-4 h-4 animate-spin" /> : <Play className="w-4 h-4 fill-current" />}
                <span>{t('batchStartBtn')} ({totalSelected})</span>
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
