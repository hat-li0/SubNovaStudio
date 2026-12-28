import React, { useState, useMemo, useEffect } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { api } from '../../services/api';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { Download, Film, FileText, X } from 'lucide-react';
import { SaveLocationBar, SaveLocationStatus } from './SaveLocationBar';
import { SubtitleExportTab } from './SubtitleExportTab';
import { VideoMuxTab } from './VideoMuxTab';

function readStoredPref(key: string, field: string, fallback: string): string {
  try {
    const raw = localStorage.getItem(key);
    const parsed = raw ? JSON.parse(raw) : null;
    return parsed?.[field] || fallback;
  } catch {
    return fallback;
  }
}

interface Props {
  isOpen: boolean;
  onClose: () => void;
}

export const ExportMuxModal: React.FC<Props> = ({ isOpen, onClose }) => {
  const { t } = useI18nStore();
  const { currentProject } = useProjectStore();
  const [activeTab, setActiveTab] = useState<'subtitle' | 'video'>('subtitle');
  const [activeSubFormat, setActiveSubFormat] = useState<string>(() =>
    readStoredPref('subnova_export_prefs_v2', 'format', 'ass')
  );
  const [activeVideoContainer, setActiveVideoContainer] = useState<string>(() =>
    readStoredPref('subnova_mux_prefs_v2', 'targetContainer', 'mkv')
  );
  const [isBusy, setIsBusy] = useState<boolean>(false);

  // Clean stem calculation without .ara duplication
  const cleanStem = useMemo(() => {
    if (!currentProject) return 'subnova_export';
    const raw = currentProject.original_filename || currentProject.name || 'subnova_export';
    const nameWithoutExt = raw.replace(/\.[^/.]+$/, '');
    return nameWithoutExt.replace(/\.ara$/i, '');
  }, [currentProject]);

  // Default directory: project source_dir or media_path directory
  const defaultDir = useMemo(() => {
    if (!currentProject) return '';
    if (currentProject.source_dir) return currentProject.source_dir;
    if (currentProject.media_path) {
      const match = currentProject.media_path.match(/^(.*)[/\\][^/\\]*$/);
      if (match) return match[1];
    }
    return '';
  }, [currentProject]);

  const [destinationDir, setDestinationDir] = useState<string>(defaultDir);
  const [locationStatus, setLocationStatus] = useState<SaveLocationStatus>(defaultDir ? 'source' : 'missing');

  // Automatically fetch the true external save destination (original video directory)
  useEffect(() => {
    if (!currentProject || !isOpen) return;
    if (!currentProject.media_path) {
      setActiveTab('subtitle');
    }
    api
      .getSaveDestination(currentProject.id)
      .then((res) => {
        if (res.needs_folder_selection || res.is_fallback) {
          setDestinationDir('');
          setLocationStatus('missing');
        } else if (res.is_source_dir && res.writable === false) {
          setDestinationDir(res.resolved_dir);
          setLocationStatus('readonly');
        } else if (res.is_source_dir) {
          setDestinationDir(res.resolved_dir);
          setLocationStatus('source');
        } else {
          setDestinationDir(res.resolved_dir);
          setLocationStatus('custom');
        }
      })
      .catch(() => {
        setDestinationDir(defaultDir);
        setLocationStatus(defaultDir ? 'source' : 'missing');
      });
  }, [currentProject?.id, currentProject?.media_path, isOpen, defaultDir]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, isBusy, onClose]);

  if (!isOpen || !currentProject) return null;

  const subtitleFilename = `${cleanStem}.ara.${activeSubFormat}`;
  const videoFilename = `${cleanStem}.ara.${activeVideoContainer}`;

  const handleBrowseFolder = async () => {
    try {
      const res = await api.browseFolder(destinationDir || undefined);
      if (res.folder_path) {
        setDestinationDir(res.folder_path);
        setLocationStatus('custom');
      }
    } catch (err: any) {
      useToastStore.getState().addToast('error', t('exportFolderPickerFailed', { error: err.message }));
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-lg shadow-2xl overflow-hidden flex flex-col"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2 text-studio-primary font-semibold">
            <Download className="w-5 h-5 text-indigo-400" />
            <span>{t('exportMuxModalTitle')}</span>
          </div>
          <button
            onClick={onClose}
            className="p-1 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated"
            title={isBusy ? t('runInBackground') : t('closeBtn')}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Tab Switcher */}
        <div className="grid grid-cols-2 p-1.5 bg-obsidian-canvas border-b border-obsidian-border text-xs">
          <button
            onClick={() => setActiveTab('subtitle')}
            className={`py-1.5 rounded-md font-medium transition-colors flex items-center justify-center gap-1.5 ${
              activeTab === 'subtitle' ? 'bg-obsidian-hover text-studio-primary shadow-sm' : 'text-studio-secondary hover:text-studio-primary'
            }`}
          >
            <FileText className="w-3.5 h-3.5" />
            <span>{t('exportMuxSubFilesLabel')}</span>
          </button>
          <button
            onClick={() => setActiveTab('video')}
            className={`py-1.5 rounded-md font-medium transition-colors flex items-center justify-center gap-1.5 ${
              activeTab === 'video' ? 'bg-obsidian-hover text-studio-primary shadow-sm' : 'text-studio-secondary hover:text-studio-primary'
            }`}
          >
            <Film className="w-3.5 h-3.5" />
            <span>{t('exportMuxVideoOutputLabel')}</span>
          </button>
        </div>

        {/* Content Body */}
        <div className="p-5 flex flex-col gap-4 text-xs text-studio-secondary">
          <SaveLocationBar
            destinationDir={destinationDir}
            outputFilename={activeTab === 'subtitle' ? subtitleFilename : videoFilename}
            locationStatus={locationStatus}
            onBrowseFolder={handleBrowseFolder}
          />

          {activeTab === 'subtitle' ? (
            <SubtitleExportTab
              projectId={currentProject.id}
              destinationDir={destinationDir}
              outputFilename={subtitleFilename}
              subFormat={activeSubFormat}
              onFormatChange={setActiveSubFormat}
              onBusyChange={setIsBusy}
              onDirectorySaved={(dir) => {
                setDestinationDir(dir);
                setLocationStatus((prev) => (prev === 'missing' ? 'source' : prev));
              }}
            />
          ) : (
            <VideoMuxTab
              projectId={currentProject.id}
              mediaPath={currentProject.media_path}
              destinationDir={destinationDir}
              outputFilename={videoFilename}
              targetContainer={activeVideoContainer}
              onContainerChange={setActiveVideoContainer}
              onBusyChange={setIsBusy}
              onDirectorySaved={(dir) => {
                setDestinationDir(dir);
                setLocationStatus((prev) => (prev === 'missing' ? 'source' : prev));
              }}
            />
          )}
        </div>
      </div>
    </div>
  );
};
