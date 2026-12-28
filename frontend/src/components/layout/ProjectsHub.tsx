import React, { useState, useEffect, useRef } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { api } from '../../services/api';
import { MediaTrack } from '../../core/types';
import { getDemoCues, getDemoGlossary } from '../../core/demoProject';
import { RecentProjectsList } from './RecentProjectsList';
import { FolderOpen, Plus, Upload, Sparkles, X, Loader2, Layers, AlertCircle } from 'lucide-react';
import { useBatchStore } from '../../store/batchStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { ingestFileFlow, isDesktopRuntime, openLocalPathFlow, runBackgroundWaveformExtraction } from '../../services/mediaTasks';

interface PendingDropFile {
  filePath: string;
  filename: string;
  parentDir?: string;
}

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onOpenExtractor: (mediaPath: string, tracks: MediaTrack[]) => void;
  pendingDrop?: PendingDropFile | null;
  onConsumePendingDrop?: () => void;
}

export const ProjectsHub: React.FC<Props> = ({
  isOpen,
  onClose,
  onOpenExtractor,
  pendingDrop,
  onConsumePendingDrop,
}) => {
  const { currentProject, setProject } = useProjectStore();
  const { setVideoSrc, setAudioSrc, setDurationMs, setCurrentTimeMs, setIsPlaying } = usePlayerStore();
  const resetPlayerState = () => {
    setVideoSrc(null);
    setAudioSrc(null);
    setDurationMs(0);
    setCurrentTimeMs(0);
    setIsPlaying(false);
  };
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);

  const [projects, setProjects] = useState<any[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [isUploading, setIsUploading] = useState(false);
  const [isBrowsing, setIsBrowsing] = useState(false);
  const [importStage, setImportStage] = useState<string | null>(null);
  const [newProjectName, setNewProjectName] = useState('');
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const loadProjects = async () => {
    setIsLoading(true);
    setErrorMessage(null);
    try {
      const list = await api.getProjects();
      setProjects(list);
    } catch (e: any) {
      setErrorMessage(
        locale === 'ar'
          ? `تعذّر تحميل المشاريع: ${e.message}`
          : `Failed to load projects: ${e.message}`
      );
    } finally {
      setIsLoading(false);
    }
  };

  useEffect(() => {
    if (isOpen) loadProjects();
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isUploading) {
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, isUploading, onClose]);

  const handleSelectProject = async (projId: string) => {
    setErrorMessage(null);
    const taskId = createTaskId('open');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'open_project',
      title: t('hubOpeningProjectTitle'),
      stage: t('hubOpeningProjectStage'),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const fullProj = await api.getProject(projId);
      setProject(fullProj);
      if (fullProj.media_path) {
        setVideoSrc(`/media/stream?path=${encodeURIComponent(fullProj.media_path)}`);
        runBackgroundWaveformExtraction(fullProj.id, fullProj.media_path, fullProj.original_filename || fullProj.name).catch(() => {});
      } else {
        resetPlayerState();
      }
      useTaskStore.getState().completeTask(taskId, t('hubOpeningProjectDone'), 500);
      onClose();
    } catch (e: any) {
      useTaskStore
        .getState()
        .failTask(
          taskId,
          e?.message || (locale === 'ar' ? 'تعذّر تحميل المشروع' : 'Failed to load project')
        );
      // Remove stale/missing project from local state
      setProjects((prev) => prev.filter((p) => p.id !== projId));
      setErrorMessage(
        locale === 'ar'
          ? `المشروع لم يعد موجوداً أو تعذّر تحميله: ${e.message}`
          : `Project no longer exists or could not be loaded: ${e.message}`
      );
    }
  };

  const handleCreateNew = async () => {
    const name =
      newProjectName.trim() ||
      (locale === 'ar' ? `مشروع ${projects.length + 1}` : `Project ${projects.length + 1}`);
    setErrorMessage(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      const newP = await api.createProject(name);
      setProject(newP);
      resetPlayerState();
      setNewProjectName('');
      onClose();
    } catch (e: any) {
      setErrorMessage(
        locale === 'ar' ? `تعذّر إنشاء المشروع: ${e.message}` : `Creation failed: ${e.message}`
      );
    }
  };

  const handleDelete = async (projId: string, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.deleteProject(projId);
      if (currentProject?.id === projId) {
        setProject(null);
        resetPlayerState();
      }
      setProjects((prev) => prev.filter((p) => p.id !== projId));
    } catch (err: any) {
      setErrorMessage(
        locale === 'ar' ? `تعذّر الحذف: ${err.message}` : `Delete failed: ${err.message}`
      );
    }
  };

  const handleOpenLocalPath = async (
    filePath: string,
    filename?: string,
    parentDir?: string,
    droppedAtMs?: number,
    ingestMode: 'native_drop' | 'file_dialog' = 'native_drop'
  ) => {
    setIsUploading(true);
    setImportStage(t('hubPreparingFileStage'));
    setErrorMessage(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      await openLocalPathFlow({
        filePath,
        filename,
        parentDir,
        droppedAtMs,
        ingestMode,
        onOpenExtractor,
        onSuccessClose: onClose,
        onError: (msg) => setErrorMessage(msg),
      });
    } finally {
      setIsUploading(false);
      setImportStage(null);
    }
  };

  const openLocalPathRef = useRef(handleOpenLocalPath);
  openLocalPathRef.current = handleOpenLocalPath;
  const nativeDropHandledRef = useRef(false);
  const dropFallbackTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const dragCounterRef = useRef(0);
  const [isDraggingOver, setIsDraggingOver] = useState(false);

  useEffect(() => {
    if (!isOpen || !pendingDrop?.filePath || !pendingDrop?.filename) return;
    const drop = pendingDrop;
    onConsumePendingDrop?.();
    openLocalPathRef.current(drop.filePath, drop.filename, drop.parentDir, undefined, 'native_drop');
  }, [isOpen, pendingDrop, onConsumePendingDrop]);

  useEffect(() => {
    if (!isOpen) return;
    const onNativeDrop = (ev: Event) => {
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
      nativeDropHandledRef.current = true;
      dragCounterRef.current = 0;
      setIsDraggingOver(false);
      if (dropFallbackTimerRef.current) {
        clearTimeout(dropFallbackTimerRef.current);
        dropFallbackTimerRef.current = null;
      }
      openLocalPathRef.current(targetPath, detail?.filename, detail?.parentDir, detail?.droppedAtMs, 'native_drop');
    };
    window.addEventListener('subnova:native-drop', onNativeDrop);
    return () => {
      window.removeEventListener('subnova:native-drop', onNativeDrop);
      if (dropFallbackTimerRef.current) {
        clearTimeout(dropFallbackTimerRef.current);
        dropFallbackTimerRef.current = null;
      }
    };
  }, [isOpen]);

  const handleDragEnter = (e: React.DragEvent) => {
    e.preventDefault();
    dragCounterRef.current += 1;
    if (dragCounterRef.current === 1) {
      setIsDraggingOver(true);
    }
  };

  const handleDragOver = (e: React.DragEvent) => {
    e.preventDefault();
  };

  const handleDragLeave = (e: React.DragEvent) => {
    e.preventDefault();
    dragCounterRef.current = Math.max(0, dragCounterRef.current - 1);
    if (dragCounterRef.current === 0) {
      setIsDraggingOver(false);
    }
  };

  const handleDropFiles = async (e: React.DragEvent) => {
    e.preventDefault();
    dragCounterRef.current = 0;
    setIsDraggingOver(false);

    const desktopMode = isDesktopRuntime();
    if (!desktopMode) {
      e.stopPropagation();
    }
    if (!e.dataTransfer.files || e.dataTransfer.files.length === 0) return;
    const file = e.dataTransfer.files[0];
    if (desktopMode) {
      // Allow drop event to bubble to document so pywebview's DOMEventHandler captures pywebviewFullPath.
      // Never fall back to HTTP FormData upload of multi-GB videos in desktop mode.
      nativeDropHandledRef.current = false;
      if (dropFallbackTimerRef.current) clearTimeout(dropFallbackTimerRef.current);
      dropFallbackTimerRef.current = setTimeout(() => {
        dropFallbackTimerRef.current = null;
        if (!nativeDropHandledRef.current) {
          const msg = useI18nStore.getState().t('hubDropPathFailed');
          setErrorMessage(msg);
          useToastStore.getState().addToast('error', msg);
        }
      }, 2500);
      return;
    }
    const nativePath = ((file as any).path as string | undefined) || '';
    const parentDir = nativePath && (nativePath.includes('\\') || nativePath.includes('/'))
      ? nativePath.split(/[\\/]/).slice(0, -1).join('\\')
      : undefined;
    setIsUploading(true);
    setImportStage(t('hubPreparingFileStage'));
    setErrorMessage(null);
    try {
      await ingestFileFlow({
        filePath: nativePath,
        filename: file.name,
        parentDir,
        fileBlob: file,
        ingestMode: nativePath ? 'native_drop' : 'http_upload',
        onOpenExtractor,
        onSuccessClose: onClose,
        onError: (msg) => setErrorMessage(msg),
      });
    } finally {
      setIsUploading(false);
      setImportStage(null);
    }
  };

  const handleNativeBrowseFile = async () => {
    if (isBrowsing || isUploading) return;
    setIsBrowsing(true);
    try {
      const res = await api.browseFile();
      if (!res.file_path || !res.filename) return;
      await handleOpenLocalPath(res.file_path, res.filename, res.parent_dir || undefined, undefined, 'file_dialog');
    } catch (err: any) {
      setErrorMessage(
        locale === 'ar' ? `تعذّر فتح الملف: ${err.message}` : `Could not open file: ${err.message}`
      );
    } finally {
      setIsBrowsing(false);
    }
  };

  const handleLoadDemo = async () => {
    setIsLoading(true);
    setErrorMessage(null);
    const taskId = createTaskId('demo');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'open_project',
      title: t('hubLoadingDemoTitle'),
      stage: t('hubLoadingDemoStage'),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const p = await api.createProject(
        locale === 'ar'
          ? 'تجريبي: ترجمة Cyberpunk 2077'
          : 'Demo: Cyberpunk 2077 Subtitles'
      );
      p.cues = getDemoCues() as any;
      p.glossary = getDemoGlossary() as any;
      await api.updateProject(p);
      setProject(p);
      resetPlayerState();
      useTaskStore.getState().completeTask(taskId, t('hubLoadingDemoDone'), 500);
      onClose();
    } catch (err: any) {
      useTaskStore
        .getState()
        .failTask(
          taskId,
          err?.message || (locale === 'ar' ? 'تعذّر تحميل المشروع التجريبي' : 'Failed to load demo')
        );
      setErrorMessage(
        locale === 'ar'
          ? `تعذّر تحميل المشروع التجريبي: ${err.message}`
          : `Failed to load demo: ${err.message}`
      );
    } finally {
      setIsLoading(false);
    }
  };

  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-4">
      <div className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-2xl shadow-lg overflow-hidden flex flex-col max-h-[85vh]">
        {/* Header */}
        <div className="flex items-center justify-between px-6 py-4 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2.5 text-studio-primary font-semibold text-base">
            <FolderOpen className="w-5 h-5 text-indigo-400" />
            <span>{t('projectsHubTitle')}</span>
          </div>
          <button onClick={onClose} className="p-1 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated">
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Error Banner */}
        {errorMessage && (
          <div className="mx-6 mt-4 p-3 rounded-lg bg-rose-950/70 border border-rose-800/60 text-rose-300 text-xs flex items-center gap-2">
            <AlertCircle className="w-4 h-4 shrink-0" />
            <span className="flex-1">{errorMessage}</span>
            <button onClick={() => setErrorMessage(null)} className="text-rose-400 hover:text-status-danger">
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {/* Content Body */}
        <div className="p-6 flex flex-col gap-5 overflow-y-auto">
          {/* Instant Drag-and-Drop Zone */}
          <div
            onDragEnter={handleDragEnter}
            onDragOver={handleDragOver}
            onDragLeave={handleDragLeave}
            onDrop={handleDropFiles}
            onClick={() => { if (!isUploading) handleNativeBrowseFile(); }}
            className={`border-2 border-dashed p-6 rounded-xl flex flex-col items-center justify-center gap-2 text-center transition-colors cursor-pointer group ${
              isDraggingOver
                ? 'border-indigo-500 bg-indigo-950/20'
                : 'border-obsidian-border hover:border-indigo-500/70 bg-obsidian-canvas'
            }`}
          >
            {isUploading ? (
              <div className="flex flex-col items-center gap-1.5">
                <Loader2 className="w-8 h-8 text-indigo-400 animate-spin" />
                {importStage && <span className="text-xs text-indigo-300 font-medium">{importStage}</span>}
              </div>
            ) : (
              <div className="w-12 h-12 rounded-full bg-obsidian-hover flex items-center justify-center text-indigo-400 group-hover:scale-105 transition-transform">
                <Upload className="w-6 h-6" />
              </div>
            )}
            <p className="font-semibold text-studio-primary text-sm">
              {locale === 'ar'
                ? 'اسحب وأفلت ملف فيديو أو ترجمة هنا'
                : 'Drag & Drop Video or Subtitle File Here'}
            </p>
            <p className="text-xs text-studio-muted max-w-sm">
              {locale === 'ar' ? (
                <>
                  يدعم <span className="font-mono text-studio-secondary ltr-isolated">.mkv, .mp4, .webm</span> و{' '}
                  <span className="font-mono text-studio-secondary ltr-isolated">.srt, .ass, .vtt</span>
                </>
              ) : (
                <>
                  Supports <span className="font-mono text-studio-secondary">.mkv, .mp4, .webm</span> and{' '}
                  <span className="font-mono text-studio-secondary">.srt, .ass, .vtt</span>
                </>
              )}
            </p>
            <div className="flex items-center gap-2 mt-1">
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  handleNativeBrowseFile();
                }}
                className="px-3 py-1.5 rounded-lg bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-indigo-300 text-xs font-medium flex items-center gap-1.5 transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                <span>{t('hubBrowseFile')}</span>
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onClose();
                  useBatchStore.getState().openModal();
                }}
                className="px-3 py-1.5 rounded-lg bg-indigo-950/50 hover:bg-indigo-900/50 border border-indigo-800/40 text-indigo-300 text-xs font-medium flex items-center gap-1.5 transition-colors"
              >
                <Layers className="w-3.5 h-3.5 text-indigo-400" />
                <span>{t('hubBatchFolder')}</span>
              </button>
            </div>
          </div>

          {/* New Project Input & Demo Loader */}
          <div className="flex items-center gap-2">
            <input
              type="text"
              value={newProjectName}
              onChange={(e) => setNewProjectName(e.target.value)}
              placeholder={locale === 'ar' ? 'اسم المشروع الجديد...' : 'New project name...'}
              className="flex-1 bg-obsidian-hover border border-obsidian-border rounded-md px-3 py-2 text-studio-primary text-xs outline-none focus:border-indigo-500"
            />
            <button
              onClick={handleCreateNew}
              className="px-4 py-2 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white font-medium text-xs flex items-center gap-1.5 transition-colors"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>{t('projectsHubCreateBtn')}</span>
            </button>
            <button
              onClick={handleLoadDemo}
              className="px-3 py-2 rounded-md bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-indigo-300 font-medium text-xs flex items-center gap-1.5 transition-colors"
              title={locale === 'ar' ? 'تحميل مشروع تجريبي جاهز' : 'Load preloaded sample project'}
            >
              <Sparkles className="w-3.5 h-3.5 text-indigo-400" />
              <span>{t('projectsHubLoadDemoBtn')}</span>
            </button>
          </div>

          {/* Recent Projects List */}
          <RecentProjectsList
            projects={projects}
            currentProjectId={currentProject?.id}
            isLoading={isLoading}
            onSelectProject={handleSelectProject}
            onDeleteProject={handleDelete}
          />
        </div>
      </div>
    </div>
  );
};
