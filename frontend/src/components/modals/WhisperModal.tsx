import React, { useEffect, useState, useCallback, useRef } from 'react';
import {
  X,
  Mic,
  Download,
  CheckCircle2,
  AlertTriangle,
  Cpu,
  Zap,
  Loader2,
  Square,
  Play,
} from 'lucide-react';
import { api } from '../../services/api';
import { applyImportLanguageDetection } from '../../services/mediaTasks';
import { WhisperStatusResponse, WhisperTranscribeResponse } from '../../core/types';
import { useProjectStore } from '../../store/projectStore';
import { useI18nStore } from '../../store/i18nStore';
import { useToastStore } from '../../store/toastStore';

interface WhisperModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export const WhisperModal: React.FC<WhisperModalProps> = ({ isOpen, onClose }) => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const currentProject = useProjectStore((s) => s.currentProject);

  const [status, setStatus] = useState<WhisperStatusResponse | null>(null);
  const [loadingStatus, setLoadingStatus] = useState(false);
  const [selectedModelId, setSelectedModelId] = useState<string>('small');
  const [language, setLanguage] = useState<string>('auto');
  const [replaceExisting, setReplaceExisting] = useState<boolean>(true);
  const [wordTimestamps, setWordTimestamps] = useState<boolean>(false);
  const [vocalIsolation, setVocalIsolation] = useState<boolean>(false);

  const [activeDownloadTarget, setActiveDownloadTarget] = useState<string | null>(null);
  const [downloadPercent, setDownloadPercent] = useState<number>(0);
  const [downloadedBytes, setDownloadedBytes] = useState<number>(0);
  const [totalBytes, setTotalBytes] = useState<number>(0);
  const downloadTaskIdRef = useRef<string | null>(null);

  const formatMb = (bytes: number) => (bytes / (1024 * 1024)).toFixed(1);

  const [isTranscribing, setIsTranscribing] = useState<boolean>(false);
  const [transcribePercent, setTranscribePercent] = useState<number>(0);
  const transcribeTaskIdRef = useRef<string | null>(null);

  const [lastResult, setLastResult] = useState<WhisperTranscribeResponse | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const refreshStatus = useCallback(async () => {
    setLoadingStatus(true);
    setErrorMessage(null);
    try {
      const res = await api.getWhisperStatus();
      setStatus(res);
      const installed = res.models.find((m) => m.installed);
      if (installed) {
        setSelectedModelId((prev) =>
          res.models.some((m) => m.id === prev && m.installed) ? prev : installed.id
        );
      }
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : t('whisperErrorGeneric'));
    } finally {
      setLoadingStatus(false);
    }
  }, [t]);

  useEffect(() => {
    if (!isOpen) return;
    setLastResult(null);
    setErrorMessage(null);
    refreshStatus();
  }, [isOpen, refreshStatus]);

  useEffect(() => {
    if (!isOpen) return;

    const onDownloadProgress = (e: Event) => {
      const detail = (e as CustomEvent).detail;
      if (!detail || detail.task_id !== downloadTaskIdRef.current) return;
      if (typeof detail.percent === 'number') {
        setDownloadPercent(Math.max(0, Math.min(100, Math.round(detail.percent))));
      }
      if (typeof detail.downloaded_bytes === 'number' && Number.isFinite(detail.downloaded_bytes)) {
        setDownloadedBytes(Math.max(0, detail.downloaded_bytes));
      }
      if (typeof detail.total_bytes === 'number' && Number.isFinite(detail.total_bytes)) {
        setTotalBytes(Math.max(0, detail.total_bytes));
      }
    };

    const onTranscribeProgress = (e: Event) => {
      const detail = (e as CustomEvent).detail;
      if (!detail || detail.task_id !== transcribeTaskIdRef.current) return;
      if (typeof detail.percent === 'number') {
        setTranscribePercent(Math.max(0, Math.min(100, Math.round(detail.percent))));
      }
    };

    window.addEventListener('subnova-whisper-download-progress', onDownloadProgress);
    window.addEventListener('subnova-whisper-transcribe-progress', onTranscribeProgress);
    return () => {
      window.removeEventListener('subnova-whisper-download-progress', onDownloadProgress);
      window.removeEventListener('subnova-whisper-transcribe-progress', onTranscribeProgress);
    };
  }, [isOpen]);

  if (!isOpen) return null;

  const handleDownload = async (target: 'binary' | 'model', modelId?: string) => {
    const taskId = `whisper_dl_${Date.now()}`;
    downloadTaskIdRef.current = taskId;
    setActiveDownloadTarget(target === 'binary' ? 'binary' : modelId || 'model');
    setDownloadPercent(0);
    setDownloadedBytes(0);
    setTotalBytes(0);
    setErrorMessage(null);
    try {
      await api.downloadWhisperAsset({ target, model_id: modelId, task_id: taskId });
      await refreshStatus();
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('whisperErrorGeneric');
      if (!msg.toLowerCase().includes('cancel') && !msg.includes('إلغاء')) {
        setErrorMessage(msg);
      }
    } finally {
      downloadTaskIdRef.current = null;
      setActiveDownloadTarget(null);
      setDownloadPercent(0);
      setDownloadedBytes(0);
      setTotalBytes(0);
    }
  };

  const handleCancelDownload = () => {
    const tid = downloadTaskIdRef.current;
    if (tid) {
      api.cancelWhisperTask(tid).catch(() => {});
    }
  };

  const handleStartTranscribe = async () => {
    if (!currentProject?.id || !currentProject.media_path) {
      setErrorMessage(t('whisperNoMediaWarning'));
      return;
    }
    const taskId = `whisper_tr_${Date.now()}`;
    transcribeTaskIdRef.current = taskId;
    setIsTranscribing(true);
    setTranscribePercent(0);
    setLastResult(null);
    setErrorMessage(null);

    try {
      const res = await api.transcribeWithWhisper({
        project_id: currentProject.id,
        media_path: currentProject.media_path,
        model_id: selectedModelId,
        language: language === 'auto' ? undefined : language,
        replace_existing: replaceExisting,
        word_timestamps: wordTimestamps,
        vocal_isolation: vocalIsolation,
        task_id: taskId,
      });
      setLastResult(res);
      const updatedProject = await api.getProject(currentProject.id);
      if (useProjectStore.getState().currentProject?.id === updatedProject.id) {
        useProjectStore.getState().syncProjectFromServer(updatedProject);
        applyImportLanguageDetection(res);
      }
      useToastStore.getState().addToast(
        res.gpu_fallback_to_cpu ? 'warning' : 'success',
        t('whisperCompletedSummary', { count: res.cue_count })
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('whisperErrorGeneric');
      if (!msg.toLowerCase().includes('cancel') && !msg.includes('إلغاء')) {
        setErrorMessage(msg);
      }
    } finally {
      transcribeTaskIdRef.current = null;
      setIsTranscribing(false);
      setTranscribePercent(0);
    }
  };

  const handleCancelTranscribe = () => {
    const tid = transcribeTaskIdRef.current;
    if (tid) {
      api.cancelWhisperTask(tid).catch(() => {});
    }
  };

  const selectedModel = status?.models.find((m) => m.id === selectedModelId);
  const canTranscribe =
    Boolean(status?.binary_installed) &&
    Boolean(selectedModel?.installed) &&
    Boolean(currentProject?.id && currentProject?.media_path) &&
    !isTranscribing &&
    !activeDownloadTarget;

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="whisper-modal-title"
    >
      <div className="w-full max-w-2xl max-h-[88vh] flex flex-col bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl overflow-hidden text-studio-primary">
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-canvas/70 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-lg bg-indigo-500/15 border border-indigo-500/35 flex items-center justify-center text-indigo-300 shrink-0">
              <Mic className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h2 id="whisper-modal-title" className="text-sm font-semibold text-studio-primary truncate">
                {t('whisperTitle')}
              </h2>
              <p className="text-xs text-studio-secondary truncate">{t('whisperSubtitle')}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover transition-colors"
            aria-label={t('closeBtn')}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Scrollable Content */}
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
          {/* Engine & Hardware Acceleration Status */}
          <div className="rounded-lg border border-obsidian-border bg-obsidian-canvas/60 p-3.5 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs">
                <span className="text-studio-secondary">{t('whisperBinaryStatus')}:</span>
                {loadingStatus && !status ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-indigo-400" />
                ) : status?.binary_installed ? (
                  <span className="inline-flex items-center gap-1 text-emerald-300 font-medium">
                    <CheckCircle2 className="w-3.5 h-3.5" />
                    {t('whisperBinaryInstalled')}
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1 text-amber-300 font-medium">
                    <AlertTriangle className="w-3.5 h-3.5" />
                    {t('whisperBinaryMissing')}
                  </span>
                )}
              </div>

              <div className="flex items-center gap-2">
                {status && (
                  <span className="inline-flex items-center gap-1.5 text-xs text-studio-secondary tabular-nums">
                    {status.gpu_supported ? (
                      <>
                        <Zap className="w-3.5 h-3.5 text-emerald-400" />
                        <span>
                          {t('whisperAccelGpu')}
                          {status.gpu_vram_gb ? ` (${status.gpu_vram_gb.toFixed(1)} GB)` : ''}
                        </span>
                      </>
                    ) : (
                      <>
                        <Cpu className="w-3.5 h-3.5 text-studio-secondary" />
                        <span>{t('whisperAccelCpu')}</span>
                      </>
                    )}
                  </span>
                )}

                {!status?.binary_installed && (
                  activeDownloadTarget === 'binary' ? (
                    <button
                      type="button"
                      onClick={handleCancelDownload}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-rose-600/80 hover:bg-rose-600 text-white text-xs font-medium transition-colors"
                    >
                      <Square className="w-3 h-3 fill-current" />
                      {t('whisperCancelDownload')}
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={Boolean(activeDownloadTarget) || isTranscribing}
                      onClick={() => handleDownload('binary')}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white text-xs font-medium transition-colors"
                    >
                      <Download className="w-3.5 h-3.5" />
                      {t('whisperDownloadBinary')}
                    </button>
                  )
                )}
              </div>
            </div>

            {activeDownloadTarget === 'binary' && (
              <div className="space-y-1">
                <div className="flex justify-between gap-2 text-[11px] text-indigo-300 tabular-nums">
                  <span>
                    {totalBytes > 0
                      ? t('whisperDownloadProgressBytes', {
                          downloaded: formatMb(downloadedBytes),
                          total: formatMb(totalBytes),
                          percent: downloadPercent,
                        })
                      : t('whisperDownloadProgress', { percent: downloadPercent })}
                  </span>
                  <span dir="ltr">{downloadPercent}%</span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-studio-elevated overflow-hidden">
                  <div
                    className="h-full bg-indigo-500 transition-[width] duration-150"
                    style={{ width: `${downloadPercent}%` }}
                  />
                </div>
              </div>
            )}
          </div>

          {/* Models Catalog */}
          <div className="space-y-2">
            <h3 className="text-xs font-semibold text-studio-secondary">{t('whisperModelsTitle')}</h3>
            <div className="divide-y divide-obsidian-border rounded-lg border border-obsidian-border bg-obsidian-canvas/40 overflow-hidden">
              {(status?.models || []).map((model) => {
                const isSelected = selectedModelId === model.id;
                const isDownloadingThis = activeDownloadTarget === model.id;
                return (
                  <div
                    key={model.id}
                    onClick={() => setSelectedModelId(model.id)}
                    className={`flex flex-col gap-2 px-3.5 py-2.5 cursor-pointer transition-colors ${
                      isSelected ? 'bg-indigo-950/35' : 'hover:bg-obsidian-hover/60'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-3">
                      <div className="flex items-center gap-2.5 min-w-0">
                        <input
                          type="radio"
                          name="whisper-model"
                          checked={isSelected}
                          onChange={() => setSelectedModelId(model.id)}
                          className="accent-indigo-500"
                        />
                        <div className="min-w-0">
                          <div className="text-xs font-medium text-studio-primary truncate">
                            {model.display_name}
                          </div>
                          <div className="text-[11px] text-studio-secondary tabular-nums">
                            {t('whisperModelSize')}: {model.size_mb} MB · {t('whisperModelMinVram')}: {model.min_vram_gb} GB
                          </div>
                        </div>
                      </div>

                      <div className="flex items-center gap-2 shrink-0" onClick={(e) => e.stopPropagation()}>
                        {model.installed ? (
                          <span className="inline-flex items-center gap-1 text-xs text-emerald-300 font-medium">
                            <CheckCircle2 className="w-3.5 h-3.5" />
                            {t('whisperModelInstalled')}
                          </span>
                        ) : isDownloadingThis ? (
                          <div className="flex items-center gap-2">
                            <span className="text-[11px] text-indigo-300 tabular-nums" dir="ltr">
                              {downloadPercent}%
                            </span>
                            <button
                              type="button"
                              onClick={handleCancelDownload}
                              className="inline-flex items-center gap-1 px-2 py-1 rounded bg-rose-600/80 hover:bg-rose-600 text-white text-[11px] transition-colors"
                            >
                              <Square className="w-2.5 h-2.5 fill-current" />
                              {t('whisperCancelDownload')}
                            </button>
                          </div>
                        ) : (
                          <button
                            type="button"
                            disabled={Boolean(activeDownloadTarget) || isTranscribing}
                            onClick={() => handleDownload('model', model.id)}
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-obsidian-hover hover:bg-studio-hover disabled:opacity-40 border border-obsidian-border text-xs text-studio-primary transition-colors"
                          >
                            <Download className="w-3 h-3" />
                            {t('whisperModelDownload')}
                          </button>
                        )}
                      </div>
                    </div>

                    {isDownloadingThis && (
                      <div className="space-y-1">
                        <div className="flex justify-between gap-2 text-[11px] text-indigo-300 tabular-nums">
                          <span>
                            {totalBytes > 0
                              ? t('whisperDownloadProgressBytes', {
                                  downloaded: formatMb(downloadedBytes),
                                  total: formatMb(totalBytes),
                                  percent: downloadPercent,
                                })
                              : t('whisperDownloadProgress', { percent: downloadPercent })}
                          </span>
                          <span dir="ltr">{downloadPercent}%</span>
                        </div>
                        <div className="h-1.5 w-full rounded-full bg-studio-elevated overflow-hidden">
                          <div
                            className="h-full bg-indigo-500 transition-[width] duration-150"
                            style={{ width: `${downloadPercent}%` }}
                          />
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </div>

          {/* Transcription Options */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
            <label className="flex flex-col gap-1 text-xs text-studio-secondary">
              <span className="text-studio-secondary">{t('whisperLanguageLabel')}</span>
              <select
                value={language}
                onChange={(e) => setLanguage(e.target.value)}
                disabled={isTranscribing}
                className="bg-obsidian-canvas border border-obsidian-border rounded-md px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-indigo-500"
              >
                <option value="auto">{t('whisperLangAuto')}</option>
                <option value="ar">{t('whisperLangAr')}</option>
                <option value="en">{t('whisperLangEn')}</option>
                <option value="ja">{t('whisperLangJa')}</option>
              </select>
            </label>

            <label className="flex items-center gap-2 text-xs text-studio-secondary self-end pb-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={replaceExisting}
                onChange={(e) => setReplaceExisting(e.target.checked)}
                disabled={isTranscribing}
                className="accent-indigo-500"
              />
              <span>{t('whisperReplaceExisting')}</span>
            </label>
          </div>

          {/* Wave 3: Word-Level Timestamps & Vocal Isolation Pre-Pass */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg border border-obsidian-border bg-obsidian-canvas/45 p-3">
            <label className="flex items-start gap-2 text-xs text-studio-primary cursor-pointer">
              <input
                type="checkbox"
                checked={wordTimestamps}
                onChange={(e) => setWordTimestamps(e.target.checked)}
                disabled={isTranscribing}
                className="accent-indigo-500 mt-0.5 shrink-0"
              />
              <div className="flex flex-col gap-0.5">
                <span className="font-medium">{t('whisperWordTimestamps')}</span>
                <span className="text-[11px] text-studio-secondary leading-snug">
                  {t('whisperWordTimestampsHint')}
                </span>
              </div>
            </label>

            <label className="flex items-start gap-2 text-xs text-studio-primary cursor-pointer">
              <input
                type="checkbox"
                checked={vocalIsolation}
                onChange={(e) => setVocalIsolation(e.target.checked)}
                disabled={isTranscribing}
                className="accent-indigo-500 mt-0.5 shrink-0"
              />
              <div className="flex flex-col gap-0.5">
                <span className="font-medium">{t('whisperVocalIsolation')}</span>
                <span className="text-[11px] text-studio-secondary leading-snug">
                  {t('whisperVocalIsolationHint')}
                </span>
              </div>
            </label>
          </div>

          {/* Active Transcription Progress */}
          {isTranscribing && (
            <div className="rounded-lg border border-indigo-500/40 bg-indigo-950/25 p-3 space-y-1.5">
              <div className="flex items-center justify-between text-xs text-accent-indigo tabular-nums">
                <span className="inline-flex items-center gap-1.5">
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  {t('whisperTranscribing')}
                </span>
                <span>{transcribePercent}%</span>
              </div>
              <div className="h-1.5 w-full rounded-full bg-studio-elevated overflow-hidden">
                <div
                  className="h-full bg-indigo-500 transition-[width] duration-150"
                  style={{ width: `${transcribePercent}%` }}
                />
              </div>
            </div>
          )}

          {/* Warnings / Results / Errors */}
          {!currentProject?.media_path && (
            <div className="rounded-lg border border-amber-500/40 bg-amber-950/25 px-3 py-2 text-xs text-status-warning flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>{t('whisperNoMediaWarning')}</span>
            </div>
          )}

          {lastResult?.gpu_fallback_to_cpu && (
            <div className="rounded-lg border border-amber-500/40 bg-amber-950/25 px-3 py-2 text-xs text-status-warning flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>{t('whisperGpuFallbackNotice')}</span>
            </div>
          )}

          {lastResult && (
            <div className="rounded-lg border border-emerald-500/40 bg-emerald-950/25 px-3 py-2 text-xs text-status-success flex items-center gap-2">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>{t('whisperCompletedSummary', { count: lastResult.cue_count })}</span>
            </div>
          )}

          {errorMessage && (
            <div className="rounded-lg border border-rose-500/40 bg-rose-950/30 px-3 py-2 text-xs text-status-danger flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span className="break-words">{errorMessage}</span>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-canvas/70 shrink-0">
          {isTranscribing ? (
            <button
              type="button"
              onClick={handleCancelTranscribe}
              className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-rose-600 hover:bg-rose-500 text-white text-xs font-medium transition-colors"
            >
              <Square className="w-3.5 h-3.5 fill-current" />
              {t('whisperCancelTranscribe')}
            </button>
          ) : (
            <button
              type="button"
              disabled={!canTranscribe}
              onClick={handleStartTranscribe}
              className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 disabled:cursor-not-allowed text-white text-xs font-medium transition-colors"
            >
              <Play className="w-3.5 h-3.5 fill-current" />
              {t('whisperStartTranscribe')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
};
