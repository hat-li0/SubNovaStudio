import React, { useState, useEffect, useMemo } from 'react';
import { api, ApiError } from '../../services/api';
import { useProjectStore } from '../../store/projectStore';
import {
  usePlayerStore,
  isSandboxStyleCustomized,
} from '../../store/playerStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useI18nStore } from '../../store/i18nStore';
import {
  ARABIC_FONTS,
  DEFAULT_SUBTITLE_EXPORT_FONT_SIZE,
  SOURCE_DEFAULT_FONT,
  getArabicFontCssFamily,
  isSourceDefaultFont,
  normalizeStoredArabicFont,
} from '../../core/arabicFonts';
import { listAssHeaderFonts } from '../../core/subtitleLayout';
import { FontBrowserModal } from './FontBrowserModal';
import {
  Download,
  Folder,
  Loader2,
  Sparkles,
  Check,
  ExternalLink,
  Type,
  Clapperboard,
} from 'lucide-react';

const EXPORT_PREFS_KEY = 'subnova_export_prefs_v2';

function loadExportPrefs() {
  try {
    const raw = localStorage.getItem(EXPORT_PREFS_KEY);
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

function saveExportPrefs(prefs: Record<string, any>) {
  try {
    localStorage.setItem(EXPORT_PREFS_KEY, JSON.stringify(prefs));
  } catch {}
}

interface Props {
  projectId: string;
  destinationDir: string;
  outputFilename: string;
  subFormat?: string;
  onFormatChange?: (fmt: string) => void;
  onBusyChange?: (busy: boolean) => void;
  onDirectorySaved?: (dir: string, sourceDir?: string | null) => void;
}

export const SubtitleExportTab: React.FC<Props> = ({
  projectId,
  destinationDir,
  outputFilename,
  subFormat: propSubFormat,
  onFormatChange,
  onBusyChange,
  onDirectorySaved,
}) => {
  const { t } = useI18nStore();
  const initialPrefs = loadExportPrefs();
  const currentProject = useProjectStore((s) => s.currentProject);
  const sandboxStyle = usePlayerStore((s) => s.sandboxStyle);
  const updateSandboxStyle = usePlayerStore((s) => s.updateSandboxStyle);
  const resetSandboxStyle = usePlayerStore((s) => s.resetSandboxStyle);
  const bidiRlmAnchor = useSettingsStore((s) => s.config.bidi_rlm_anchor ?? true);
  const [localFormat, setLocalFormat] = useState<string>(initialPrefs.format || 'ass');
  const [exportMode, setExportMode] = useState<'translated' | 'source' | 'bilingual'>(initialPrefs.mode || 'translated');
  const [fontName, setFontName] = useState<string>(() =>
    normalizeStoredArabicFont(initialPrefs.fontName || usePlayerStore.getState().arabicFont)
  );
  const fontSize = sandboxStyle.exportFontSize;
  const isCustomized = isSandboxStyleCustomized(sandboxStyle);
  const [preserveSourceStyle, setPreserveSourceStyle] = useState<boolean>(
    initialPrefs.preserveSourceStyle !== undefined ? Boolean(initialPrefs.preserveSourceStyle) : true
  );
  const [isSavingSub, setIsSavingSub] = useState(false);
  const [subSuccessPath, setSubSuccessPath] = useState<string | null>(null);
  const [isFontBrowserOpen, setIsFontBrowserOpen] = useState(false);
  const [shortsPreset, setShortsPreset] = useState<'highlight' | 'pop' | 'karaoke'>('highlight');
  const [isExportingShorts, setIsExportingShorts] = useState(false);

  const sourceHeaderFonts = useMemo(
    () => listAssHeaderFonts(currentProject?.raw_ass_header),
    [currentProject?.raw_ass_header]
  );

  const applyFontSelection = (nextFont: string) => {
    setFontName(nextFont);
    usePlayerStore.getState().setArabicFont(nextFont);
    useSettingsStore.getState().setArabicFontName(nextFont);
  };

  const activeFormat = propSubFormat ?? localFormat;

  useEffect(() => {
    saveExportPrefs({
      format: activeFormat,
      mode: exportMode,
      fontName,
      fontSize,
      preserveSourceStyle,
    });
  }, [activeFormat, exportMode, fontName, fontSize, preserveSourceStyle]);

  const syncLegacySourceDir = (directory?: string | null, backendSourceDir?: string | null) => {
    const resolved = backendSourceDir || directory;
    if (!resolved) return;
    const cur = useProjectStore.getState().currentProject;
    if (cur && cur.id === projectId && !cur.source_dir) {
      useProjectStore.setState({ currentProject: { ...cur, source_dir: resolved } });
    }
    onDirectorySaved?.(resolved, backendSourceDir);
  };

  const notifySaveSuccess = (savedPath: string) => {
    setSubSuccessPath(savedPath);
    useToastStore.getState().addToast(
      'success',
      t('exportSavedSuccess', { path: savedPath }),
      {
        actionLabel: t('shellOpenFolder'),
        onAction: () => {
          api.openInExplorer(savedPath).catch(() => {});
        },
        durationMs: 7000,
      }
    );
  };

  const handleSaveToDisk = async () => {
    setIsSavingSub(true);
    onBusyChange?.(true);
    setSubSuccessPath(null);
    const actualFilename = `${outputFilename.replace(/\.[^/.]+$/, '')}.${activeFormat}`;
    const taskId = createTaskId('export');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'export_subtitle',
      title: t('exportSavingTitle'),
      stage: t('exportSavingStage'),
      filename: actualFilename,
      percent: null,
      mode: 'background',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const res = await api.saveSubtitleToDisk(projectId, {
        format: activeFormat,
        mode: exportMode,
        destination_dir: destinationDir || undefined,
        custom_filename: actualFilename,
        font_name: fontName,
        font_size: fontSize,
        preserve_source_style: preserveSourceStyle,
        bidi_rlm_anchor: bidiRlmAnchor,
      });
      syncLegacySourceDir(res.directory, res.source_dir);
      useTaskStore.getState().completeTask(taskId, t('exportSavedDone'), 1000);
      notifySaveSuccess(res.saved_path);
    } catch (e: any) {
      if (
        e instanceof ApiError &&
        (e.code === 'permission_denied' || e.code === 'destination_required' || e.status === 403 || e.status === 409)
      ) {
        useToastStore.getState().addToast(
          'warning',
          e.code === 'permission_denied'
            ? t('exportNoWritePermissionAlt')
            : t('exportMissingDirAlt')
        );
        try {
          const picked = await api.pickSaveFile(
            e.directory || destinationDir || undefined,
            e.suggested_filename || actualFilename,
            `.${activeFormat}`
          );
          if (picked.file_path) {
            const retryRes = await api.saveSubtitleToDisk(projectId, {
              format: activeFormat,
              mode: exportMode,
              exact_output_path: picked.file_path,
              font_name: fontName,
              font_size: fontSize,
              preserve_source_style: preserveSourceStyle,
              bidi_rlm_anchor: bidiRlmAnchor,
            });
            syncLegacySourceDir(retryRes.directory, retryRes.source_dir);
            useTaskStore.getState().completeTask(taskId, t('exportSavedDone'), 1000);
            notifySaveSuccess(retryRes.saved_path);
          } else {
            useTaskStore.getState().dismissTask(taskId);
          }
        } catch (retryErr: any) {
          useTaskStore.getState().failTask(taskId, retryErr?.message || t('exportSaveFailedShort'));
          useToastStore.getState().addToast('error', t('exportSaveFailedToast', { error: retryErr?.message || t('errUnexpected') }));
        }
      } else {
        useTaskStore.getState().failTask(taskId, e?.message || t('exportSaveFailedShort'));
        useToastStore.getState().addToast('error', t('exportSaveFailedToast', { error: e?.message || t('errUnexpected') }));
      }
    } finally {
      setIsSavingSub(false);
      onBusyChange?.(false);
    }
  };

  const handleSaveAs = async () => {
    setIsSavingSub(true);
    onBusyChange?.(true);
    setSubSuccessPath(null);
    const actualFilename = `${outputFilename.replace(/\.[^/.]+$/, '')}.${activeFormat}`;
    try {
      const picked = await api.pickSaveFile(
        destinationDir || undefined,
        actualFilename,
        `.${activeFormat}`
      );
      if (!picked.file_path) return;
      await useProjectStore.getState().flushPendingSave();
      const res = await api.saveSubtitleToDisk(projectId, {
        format: activeFormat,
        mode: exportMode,
        exact_output_path: picked.file_path,
        font_name: fontName,
        font_size: fontSize,
        preserve_source_style: preserveSourceStyle,
        bidi_rlm_anchor: bidiRlmAnchor,
      });
      syncLegacySourceDir(res.directory, res.source_dir);
      notifySaveSuccess(res.saved_path);
    } catch (e: any) {
      useToastStore.getState().addToast('error', t('exportSaveFailedToast', { error: e?.message || t('errUnexpected') }));
    } finally {
      setIsSavingSub(false);
      onBusyChange?.(false);
    }
  };

  const handleOpenFolder = async (path: string) => {
    try {
      await api.openInExplorer(path);
    } catch {}
  };

  const handleExportShortsAss = async () => {
    setIsExportingShorts(true);
    onBusyChange?.(true);
    try {
      await useProjectStore.getState().flushPendingSave();
      const blob = await api.exportShortsAssBlob(
        projectId,
        shortsPreset,
        isSourceDefaultFont(fontName) ? undefined : fontName,
        fontSize
      );
      const baseName = outputFilename.replace(/\.[^/.]+$/, '') || 'subtitles';
      const downloadName = `${baseName}.shorts.${shortsPreset}.ass`;
      const url = URL.createObjectURL(blob);
      const link = document.createElement('a');
      link.href = url;
      link.download = downloadName;
      document.body.appendChild(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      useToastStore.getState().addToast('success', `${t('shortsExportTitle')} (${downloadName})`);
    } catch (e: any) {
      useToastStore
        .getState()
        .addToast('error', t('exportSaveFailedToast', { error: e?.message || t('errUnexpected') }));
    } finally {
      setIsExportingShorts(false);
      onBusyChange?.(false);
    }
  };

  return (
    <div className="flex flex-col gap-4">
      {/* Format Selection */}
      <div>
        <label className="text-[11px] text-studio-secondary mb-1 block">{t('exportSubFormatLabel')}</label>
        <div className="grid grid-cols-4 gap-2">
          {['srt', 'ass', 'vtt', 'sub'].map((fmt) => (
            <button
              key={fmt}
              onClick={() => {
                setLocalFormat(fmt);
                onFormatChange?.(fmt);
              }}
              className={`py-2 rounded border uppercase font-mono font-semibold transition-all ${
                activeFormat === fmt
                  ? 'bg-indigo-950 border-indigo-500 text-indigo-300'
                  : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:border-studio-border'
              }`}
            >
              .{fmt}
            </button>
          ))}
        </div>
      </div>

      {/* Dialogue Content Mode */}
      <div>
        <label className="text-[11px] text-studio-secondary mb-1 block">{t('exportDialogueModeLabel')}</label>
        <div className="grid grid-cols-3 gap-2">
          {[
            { id: 'translated', label: t('exportModeTranslated') },
            { id: 'source', label: t('exportModeSource') },
            { id: 'bilingual', label: t('exportModeBilingual') },
          ].map((m) => (
            <button
              key={m.id}
              onClick={() => setExportMode(m.id as any)}
              className={`py-2 px-1 rounded border text-center font-medium transition-all ${
                exportMode === m.id
                  ? 'bg-indigo-950 border-indigo-500 text-indigo-300'
                  : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:border-studio-border'
              }`}
            >
              {m.label}
            </button>
          ))}
        </div>
      </div>

      {/* Styled ASS Options */}
      {activeFormat === 'ass' && (
        <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2.5">
          <label className="flex items-center gap-2 cursor-pointer select-none">
            <input
              type="checkbox"
              checked={preserveSourceStyle}
              onChange={(e) => setPreserveSourceStyle(e.target.checked)}
              className="accent-indigo-500 w-3.5 h-3.5 rounded"
            />
            <div className="flex flex-col">
              <span className="font-semibold text-studio-primary text-xs flex items-center gap-1.5">
                <Sparkles className="w-3.5 h-3.5 text-indigo-400" />
                <span>{t('exportKeepSourceStyles')}</span>
              </span>
              <span className="text-[10px] text-studio-muted">
                {t('exportKeepSourceStylesDesc')}
              </span>
            </div>
          </label>

          <div className="flex flex-col gap-2 pt-2 border-t border-obsidian-border/60">
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <div className={preserveSourceStyle ? 'sm:col-span-2' : ''}>
                <label className="text-[10px] text-studio-secondary mb-1 block">{t('exportArabicFontLabel')}</label>
                <div className="flex items-center gap-1.5">
                  <select
                    value={fontName}
                    onChange={(e) => applyFontSelection(e.target.value)}
                    className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2 py-1.5 text-studio-primary outline-none text-[11px]"
                  >
                    <option value={SOURCE_DEFAULT_FONT}>
                      {t('exportUseSourceDefaultShort')}
                    </option>
                    {ARABIC_FONTS.map((f) => (
                      <option key={f.id} value={f.id}>
                        {f.nameAr}{f.recommended ? t('exportBestDefaultParen') : ''} - {f.tagAr}
                      </option>
                    ))}
                  </select>
                  <button
                    type="button"
                    onClick={() => setIsFontBrowserOpen(true)}
                    className="px-2.5 py-1.5 rounded bg-indigo-950/70 hover:bg-indigo-900/80 border border-indigo-500/40 text-accent-indigo text-[10px] font-semibold flex items-center gap-1 shrink-0 transition-colors"
                    title={t('exportPreviewFontsTitle')}
                  >
                    <Type className="w-3.5 h-3.5" />
                    <span>{t('exportPreviewBtn')}</span>
                  </button>
                </div>
              </div>
              {!preserveSourceStyle && (
                <div>
                  <label className="text-[10px] text-studio-secondary mb-1 block">{t('exportFontSizeLabel')}</label>
                  <input
                    type="number"
                    min={24}
                    max={96}
                    value={fontSize}
                    onChange={(e) =>
                      updateSandboxStyle({
                        exportFontSize:
                          parseInt(e.target.value, 10) || DEFAULT_SUBTITLE_EXPORT_FONT_SIZE,
                      })
                    }
                    className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1.5 text-studio-primary font-mono outline-none text-[11px]"
                  />
                </div>
              )}
            </div>

            {/* Style Sandbox Sync Indicator */}
            <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 rounded bg-indigo-950/35 border border-indigo-500/25 text-[10px]">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="font-semibold text-indigo-300">{t('exportSyncedWithPlayer')}</span>
                <span className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border font-mono text-studio-secondary">
                  {t('exportBadgeSize')} {sandboxStyle.exportFontSize}
                </span>
                <span className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border font-mono text-studio-secondary">
                  {t('exportBadgeOutline')} {sandboxStyle.outlineWidth}
                </span>
                <span className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border font-mono text-studio-secondary">
                  {t('exportBadgeShadow')} {sandboxStyle.shadowDepth}
                </span>
                <span className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border font-mono text-studio-secondary">
                  {t('exportBadgeMarginV')} {sandboxStyle.marginV}
                </span>
                {sandboxStyle.opaqueBox && (
                  <span className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border font-mono text-studio-secondary">
                    {t('exportBadgeBox')}
                  </span>
                )}
              </div>
              <div className="flex items-center gap-1.5">
                {preserveSourceStyle && isCustomized && (
                  <button
                    type="button"
                    onClick={() => setPreserveSourceStyle(false)}
                    className="px-2 py-0.5 rounded bg-indigo-600/80 hover:bg-indigo-500 text-white font-medium transition-colors"
                  >
                    {t('exportApplyPreviewSize')}
                  </button>
                )}
                {isCustomized && (
                  <button
                    type="button"
                    onClick={resetSandboxStyle}
                    className="px-2 py-0.5 rounded bg-obsidian-hover hover:bg-studio-hover border border-obsidian-border text-studio-secondary transition-colors"
                  >
                    {t('exportResetBtn')}
                  </button>
                )}
              </div>
            </div>

            {(() => {
              const previewFontPx = Math.max(
                13,
                Math.min(24, Math.round(sandboxStyle.exportFontSize * 0.34))
              );
              const previewStroke =
                sandboxStyle.outlineWidth > 0
                  ? `${+(sandboxStyle.outlineWidth * 0.9).toFixed(2)}px ${sandboxStyle.outlineColor}`
                  : '0px transparent';
              const previewShadow =
                sandboxStyle.shadowDepth > 0
                  ? `0px ${+(sandboxStyle.shadowDepth * 0.7).toFixed(2)}px ${Math.max(2, +(sandboxStyle.shadowDepth * 1.4).toFixed(1))}px rgba(0,0,0,0.95)`
                  : 'none';
              const sharedPreviewStyle: React.CSSProperties = {
                color: '#FFFFFF',
                paintOrder: 'stroke fill',
                WebkitTextStroke: previewStroke,
                textShadow: previewShadow,
              };
              const arabicPreviewText = isSourceDefaultFont(fontName)
                ? sourceHeaderFonts.length > 0
                  ? t('exportWillUseSourceFont', { fonts: sourceHeaderFonts.join(', ') })
                  : t('exportWillKeepSourceFont')
                : t('exportQuickPreviewSample');

              return (
                <div className="rounded-md bg-black/75 border border-obsidian-border/70 px-3 py-2 flex items-center justify-center">
                  <div
                    className={`flex flex-col items-center gap-0.5 text-center rounded ${
                      sandboxStyle.opaqueBox ? 'bg-black/75 px-3 py-1' : ''
                    }`}
                  >
                    {(exportMode === 'translated' || exportMode === 'bilingual') && (
                      <span
                        dir="rtl"
                        style={{
                          ...sharedPreviewStyle,
                          fontFamily: getArabicFontCssFamily(fontName, sourceHeaderFonts[0]),
                          fontSize: `${previewFontPx}px`,
                          fontWeight: 700,
                        }}
                      >
                        {arabicPreviewText}
                      </span>
                    )}
                    {(exportMode === 'source' || exportMode === 'bilingual') && (
                      <span
                        dir="ltr"
                        style={{
                          ...sharedPreviewStyle,
                          fontSize: `${
                            exportMode === 'bilingual'
                              ? Math.max(11, Math.round(previewFontPx * 0.76))
                              : previewFontPx
                          }px`,
                          fontWeight: exportMode === 'bilingual' ? 600 : 700,
                          color: exportMode === 'bilingual' ? '#E2E8F0' : '#FFFFFF',
                        }}
                      >
                        Sample English line for live preview.
                      </span>
                    )}
                  </div>
                </div>
              );
            })()}
          </div>
        </div>
      )}

      {subSuccessPath && (
        <div className="p-2.5 rounded bg-emerald-950/60 border border-emerald-800/40 text-emerald-300 text-[11px] flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5 truncate">
            <Check className="w-4 h-4 text-emerald-400 shrink-0" />
            <span className="truncate">
              {t('exportSavedToPrefix')}{' '}
              <span dir="ltr" className="ltr-isolated">
                {subSuccessPath}
              </span>
            </span>
          </div>
          <button
            onClick={() => handleOpenFolder(subSuccessPath)}
            className="px-2 py-0.5 rounded bg-emerald-900/80 hover:bg-emerald-800 text-white text-[10px] shrink-0 flex items-center gap-1"
          >
            <ExternalLink className="w-3 h-3" />
            <span>{t('exportOpenFolderBtn')}</span>
          </button>
        </div>
      )}

      <div className="flex gap-2 mt-1">
        <button
          onClick={handleSaveToDisk}
          disabled={isSavingSub}
          className="flex-1 py-2.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white font-semibold flex items-center justify-center gap-2 shadow-lg shadow-indigo-500/20 transition-all text-xs"
        >
          {isSavingSub ? <Loader2 className="w-4 h-4 animate-spin" /> : <Folder className="w-4 h-4" />}
          <span>{t('exportSaveInSourceFolder')}</span>
        </button>
        <button
          onClick={handleSaveAs}
          disabled={isSavingSub}
          className="px-3 py-2.5 rounded-md bg-obsidian-hover hover:bg-studio-elevated disabled:opacity-50 border border-obsidian-border text-studio-secondary text-xs font-medium"
          title={t('exportSaveAsTitle')}
        >
          <Download className="w-4 h-4" />
        </button>
      </div>

      {/* Wave 3: Shorts / Reels Dynamic Karaoke (.ass) Export Card */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2.5">
        <div className="flex items-center justify-between gap-2">
          <span className="font-semibold text-studio-primary text-xs flex items-center gap-1.5">
            <Clapperboard className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
            <span>{t('shortsExportTitle')}</span>
          </span>
          <span className="text-[10px] font-mono text-studio-secondary ltr-isolated">9:16 .ass</span>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="flex-1 min-w-[160px]">
            <label
              htmlFor="shorts-karaoke-preset"
              className="text-[10px] text-studio-secondary mb-1 block"
            >
              {t('shortsExportPresetLabel')}
            </label>
            <select
              id="shorts-karaoke-preset"
              value={shortsPreset}
              disabled={isExportingShorts}
              onChange={(e) => setShortsPreset(e.target.value as 'highlight' | 'pop' | 'karaoke')}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1.5 text-studio-primary outline-none focus:border-cyan-500 text-xs disabled:opacity-50"
            >
              <option value="highlight">{t('shortsPresetHighlight')}</option>
              <option value="pop">{t('shortsPresetPop')}</option>
              <option value="karaoke">{t('shortsPresetKaraoke')}</option>
            </select>
          </div>

          <button
            type="button"
            onClick={handleExportShortsAss}
            disabled={isExportingShorts || isSavingSub}
            className="self-end px-3.5 py-1.5 rounded-md bg-cyan-600 hover:bg-cyan-500 disabled:opacity-50 text-slate-950 font-semibold flex items-center gap-1.5 transition-colors text-xs shrink-0"
          >
            {isExportingShorts ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Download className="w-3.5 h-3.5" />
            )}
            <span>{t('shortsExportBtn')}</span>
          </button>
        </div>
      </div>

      <FontBrowserModal
        isOpen={isFontBrowserOpen}
        onClose={() => setIsFontBrowserOpen(false)}
        currentFont={fontName}
        onApply={applyFontSelection}
        sourceHeaderFonts={sourceHeaderFonts}
      />
    </div>
  );
};
