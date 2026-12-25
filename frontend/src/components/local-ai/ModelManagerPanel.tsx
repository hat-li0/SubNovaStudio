import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  FolderPlus,
  HardDrive,
  Loader2,
  Play,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-react';
import { useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import type { InstalledModelEntry } from '../../core/localAiTypes';
import {
  deleteModel,
  formatLocalAiError,
  importModel,
  listInstalledModels,
  selectModel,
} from './localAiIpc';

export interface ModelManagerPanelProps {
  onModelActivated?: (modelId: string) => void;
  compact?: boolean;
}

const BYTES_PER_GB = 1024 * 1024 * 1024;

function formatSizeGb(sizeBytes: number): string {
  if (!Number.isFinite(sizeBytes) || sizeBytes <= 0) {
    return '0.0 GB';
  }
  const gb = sizeBytes / BYTES_PER_GB;
  const digits = gb < 1 ? 2 : 1;
  return `${gb.toFixed(digits)} GB`;
}

type FeedbackNotice =
  | { tone: 'success'; kind: 'import'; entry: InstalledModelEntry }
  | { tone: 'error'; kind: 'import'; error: unknown }
  | { tone: 'success'; kind: 'activate'; entry: InstalledModelEntry }
  | { tone: 'error'; kind: 'activate'; error: unknown }
  | { tone: 'success'; kind: 'delete'; source: InstalledModelEntry['source'] }
  | { tone: 'error'; kind: 'delete'; error: unknown };

function getCompatibilityHint(
  entry: InstalledModelEntry,
  locale: 'ar' | 'en'
): string {
  if (locale === 'en' && entry.compatibility_hint_en) {
    return entry.compatibility_hint_en;
  }
  return entry.compatibility_hint_ar;
}

export const ModelManagerPanel: React.FC<ModelManagerPanelProps> = ({
  onModelActivated,
  compact = false,
}) => {
  const { locale, t } = useI18nStore();
  const isAr = locale === 'ar';
  const [models, setModels] = useState<InstalledModelEntry[]>([]);
  const [isLoading, setIsLoading] = useState<boolean>(true);
  const [isImporting, setIsImporting] = useState<boolean>(false);
  const [activatingId, setActivatingId] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<unknown>(null);
  const [feedback, setFeedback] = useState<FeedbackNotice | null>(null);

  const loadModels = useCallback(async (showSpinner = false) => {
    if (showSpinner) {
      setIsLoading(true);
    }
    setLoadError(null);
    try {
      const entries = await listInstalledModels();
      setModels(entries);
    } catch (err) {
      setLoadError(err);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadModels(true);
  }, [loadModels]);

  const managedStorageBytes = useMemo(() => {
    return models.reduce((sum, entry) => {
      if (entry.source === 'catalog' && entry.file_exists) {
        return sum + Math.max(0, entry.size_bytes);
      }
      return sum;
    }, 0);
  }, [models]);

  const handleImportModel = useCallback(async () => {
    if (isImporting) {
      return;
    }
    setIsImporting(true);
    setFeedback(null);
    try {
      const imported = await importModel(null);
      if (!imported) {
        // User cancelled the native file picker — stay silent.
        return;
      }
      await loadModels(false);
      setFeedback({
        tone: 'success',
        kind: 'import',
        entry: imported,
      });
    } catch (err) {
      setFeedback({
        tone: 'error',
        kind: 'import',
        error: err,
      });
    } finally {
      setIsImporting(false);
    }
  }, [isImporting, loadModels]);

  const handleActivate = useCallback(
    async (entry: InstalledModelEntry) => {
      if (entry.is_active || !entry.file_exists || activatingId !== null) {
        return;
      }
      setActivatingId(entry.id);
      setConfirmDeleteId(null);
      setFeedback(null);
      try {
        await selectModel(entry.id);
        const settingsState = useSettingsStore.getState();
        settingsState.setProvider('embedded');
        settingsState.setModel(entry.id);
        if (!settingsState.availableModels.includes(entry.id)) {
          settingsState.setAvailableModels([...settingsState.availableModels, entry.id]);
        }
        await loadModels(false);
        onModelActivated?.(entry.id);
        setFeedback({
          tone: 'success',
          kind: 'activate',
          entry,
        });
      } catch (err) {
        setFeedback({
          tone: 'error',
          kind: 'activate',
          error: err,
        });
      } finally {
        setActivatingId(null);
      }
    },
    [activatingId, loadModels, onModelActivated]
  );

  const handleConfirmDelete = useCallback(
    async (entry: InstalledModelEntry) => {
      if (deletingId !== null) {
        return;
      }
      setDeletingId(entry.id);
      setFeedback(null);
      try {
        await deleteModel(entry.id);
        setConfirmDeleteId(null);
        await loadModels(false);
        setFeedback({
          tone: 'success',
          kind: 'delete',
          source: entry.source,
        });
      } catch (err) {
        setFeedback({
          tone: 'error',
          kind: 'delete',
          error: err,
        });
      } finally {
        setDeletingId(null);
      }
    },
    [deletingId, loadModels]
  );

  const resolvedFeedback = useMemo(() => {
    if (!feedback) return null;
    if (feedback.kind === 'import') {
      if (feedback.tone === 'success') {
        return {
          tone: feedback.tone,
          title: isAr
            ? `تم استيراد النموذج بنجاح: ${feedback.entry.display_name}`
            : `Model imported successfully: ${feedback.entry.display_name}`,
          detail: getCompatibilityHint(feedback.entry, locale),
        };
      }
      return {
        tone: feedback.tone,
        title: isAr ? 'تعذر استيراد ملف GGUF' : 'Could not import GGUF file',
        detail: formatLocalAiError(feedback.error),
      };
    }
    if (feedback.kind === 'activate') {
      if (feedback.tone === 'success') {
        return {
          tone: feedback.tone,
          title: isAr
            ? `تم تفعيل النموذج بنجاح: ${feedback.entry.display_name}`
            : `Model activated successfully: ${feedback.entry.display_name}`,
          detail: isAr
            ? 'المحرك المدمج جاهز للعمل على هذا النموذج.'
            : 'The embedded engine is ready to run this model.',
        };
      }
      return {
        tone: feedback.tone,
        title: isAr
          ? 'تعذر تفعيل النموذج المحدد'
          : 'Could not activate the selected model',
        detail: formatLocalAiError(feedback.error),
      };
    }
    if (feedback.tone === 'success') {
      return {
        tone: feedback.tone,
        title:
          feedback.source === 'catalog'
            ? isAr
              ? 'تم حذف النموذج وتحرير المساحة بنجاح'
              : 'Model deleted and disk space freed'
            : isAr
              ? 'تمت إزالة النموذج من القائمة بنجاح'
              : 'Model removed from the list',
      };
    }
    return {
      tone: feedback.tone,
      title: isAr ? 'تعذر حذف النموذج' : 'Could not delete model',
      detail: formatLocalAiError(feedback.error),
    };
  }, [feedback, isAr, locale]);

  const loadErrorMessage = loadError !== null ? formatLocalAiError(loadError) : null;
  const isBusy = isImporting || activatingId !== null || deletingId !== null;
  const arTextClass = isAr ? 'arabic-text' : '';

  return (
    <section
      aria-label={isAr ? 'إدارة النماذج المحلية المثبتة' : 'Manage installed local models'}
      className={`rounded-xl border border-obsidian-border bg-obsidian-card text-slate-100 ${
        compact ? 'p-3.5 space-y-3' : 'p-5 space-y-4'
      }`}
    >
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-obsidian-border pb-3">
        <div className="space-y-1">
          <h2 className={`text-base font-bold text-slate-100 ${arTextClass}`}>
            {isAr ? 'إدارة النماذج المثبتة' : 'Installed Models'}
          </h2>
          <div className="flex items-center gap-2 text-xs text-slate-400">
            <HardDrive className="h-3.5 w-3.5 shrink-0 text-signal-cyan" aria-hidden="true" />
            <span>{t('localAiManagedStorage')}:</span>
            <span className="ltr-isolated tabular-nums font-semibold text-slate-200">
              {formatSizeGb(managedStorageBytes)}
            </span>
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void loadModels(true)}
            disabled={isLoading || isBusy}
            aria-label={isAr ? 'تحديث قائمة النماذج' : 'Refresh model list'}
            title={isAr ? 'تحديث قائمة النماذج' : 'Refresh model list'}
            className="inline-flex h-9 w-9 items-center justify-center rounded-lg border border-obsidian-border bg-obsidian-canvas text-slate-300 transition-colors duration-150 ease-out hover:border-obsidian-subtle hover:bg-obsidian-hover hover:text-slate-100 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary"
          >
            <RefreshCw
              className={`h-4 w-4 ${isLoading ? 'animate-spin' : ''}`}
              aria-hidden="true"
            />
          </button>

          <button
            type="button"
            onClick={() => void handleImportModel()}
            disabled={isBusy}
            className="inline-flex h-9 items-center gap-2 rounded-lg bg-brand-primary px-3.5 text-sm font-bold text-obsidian-canvas transition-colors duration-150 ease-out hover:bg-brand-hover disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary focus-visible:ring-offset-2 focus-visible:ring-offset-obsidian-card"
          >
            {isImporting ? (
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
            ) : (
              <FolderPlus className="h-4 w-4" aria-hidden="true" />
            )}
            <span>{t('localAiImportGgufBtn')}</span>
          </button>
        </div>
      </div>

      {/* Activating / Auto-installing Status Banner */}
      {activatingId !== null && (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center gap-2.5 rounded-lg border border-brand-primary/40 bg-brand-primary/10 px-3.5 py-2.5 text-sm text-amber-100"
        >
          <Loader2
            className="h-4 w-4 shrink-0 animate-spin text-brand-primary"
            aria-hidden="true"
          />
          <span className={`font-semibold ${arTextClass}`}>
            {isAr
              ? 'جاري تجهيز المحرك وتشغيل النموذج...'
              : 'Preparing engine and starting model...'}
          </span>
        </div>
      )}

      {/* Feedback Banner */}
      {resolvedFeedback && (
        <div
          role={resolvedFeedback.tone === 'error' ? 'alert' : 'status'}
          className={`flex items-start justify-between gap-3 rounded-lg border px-3.5 py-2.5 text-sm ${
            resolvedFeedback.tone === 'success'
              ? 'border-signal-emerald/35 bg-signal-emerald/10 text-emerald-100'
              : 'border-signal-rose/40 bg-signal-rose/10 text-rose-100'
          }`}
        >
          <div className="flex items-start gap-2.5 min-w-0">
            {resolvedFeedback.tone === 'success' ? (
              <CheckCircle2
                className="mt-0.5 h-4 w-4 shrink-0 text-signal-emerald"
                aria-hidden="true"
              />
            ) : (
              <AlertTriangle
                className="mt-0.5 h-4 w-4 shrink-0 text-signal-rose"
                aria-hidden="true"
              />
            )}
            <div className="space-y-0.5 min-w-0">
              <p className={`font-semibold break-words ${arTextClass}`}>
                {resolvedFeedback.title}
              </p>
              {resolvedFeedback.detail && (
                <p className={`text-xs text-slate-200/90 break-words ${arTextClass}`}>
                  {resolvedFeedback.detail}
                </p>
              )}
            </div>
          </div>

          <button
            type="button"
            onClick={() => setFeedback(null)}
            aria-label={isAr ? 'إغلاق التنبيه' : 'Dismiss notification'}
            className="rounded p-1 text-slate-300 transition-colors duration-150 ease-out hover:bg-obsidian-hover hover:text-slate-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      )}

      {/* Load Error */}
      {loadErrorMessage && (
        <div
          role="alert"
          className="flex items-start gap-2.5 rounded-lg border border-signal-rose/40 bg-signal-rose/10 px-3.5 py-3 text-sm text-rose-100"
        >
          <AlertTriangle
            className="mt-0.5 h-4 w-4 shrink-0 text-signal-rose"
            aria-hidden="true"
          />
          <p className={arTextClass}>{loadErrorMessage}</p>
        </div>
      )}

      {/* Loading State */}
      {isLoading ? (
        <div className="flex items-center justify-center gap-2.5 py-8 text-sm text-slate-400">
          <Loader2 className="h-4 w-4 animate-spin text-brand-primary" aria-hidden="true" />
          <span>
            {isAr
              ? 'جاري تحميل قائمة النماذج المثبتة...'
              : 'Loading installed models...'}
          </span>
        </div>
      ) : models.length === 0 && !loadErrorMessage ? (
        <div className="rounded-lg border border-dashed border-obsidian-border bg-obsidian-canvas/60 px-4 py-7 text-center space-y-1.5">
          <p className={`text-sm font-semibold text-slate-200 ${arTextClass}`}>
            {isAr
              ? 'لا توجد نماذج محلية مثبتة حالياً'
              : 'No local models installed yet'}
          </p>
          <p className={`text-xs text-slate-400 ${arTextClass}`}>
            {isAr
              ? 'يمكنك تثبيت نموذج من الكتالوج أو استيراد ملف GGUF محفوظ على جهازك مباشرة.'
              : 'Install a model from the catalog or import a GGUF file saved on your PC.'}
          </p>
        </div>
      ) : (
        <ul className={compact ? 'space-y-2.5' : 'space-y-3'}>
          {models.map((entry) => {
            const isActivating = activatingId === entry.id;
            const isDeleting = deletingId === entry.id;
            const isConfirmingDelete = confirmDeleteId === entry.id;
            const canActivate = entry.file_exists && !entry.is_active && !isBusy;
            const compatibilityHint = getCompatibilityHint(entry, locale);

            return (
              <li
                key={entry.id}
                className={`rounded-lg border transition-colors duration-150 ease-out ${
                  entry.is_active
                    ? 'border-signal-emerald/45 bg-obsidian-canvas'
                    : !entry.file_exists
                      ? 'border-signal-rose/35 bg-obsidian-canvas/80'
                      : 'border-obsidian-border bg-obsidian-canvas/70 hover:border-obsidian-subtle'
                } ${compact ? 'p-3' : 'p-4'}`}
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  {/* Model Info */}
                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <h3 className="text-sm font-bold text-slate-100 ltr-isolated break-all">
                        {entry.display_name}
                      </h3>

                      <span className="ltr-isolated tabular-nums text-xs font-semibold text-slate-300">
                        {formatSizeGb(entry.size_bytes)}
                      </span>

                      {/* Source Badge */}
                      {entry.source === 'catalog' ? (
                        <span className="inline-flex items-center rounded-md border border-signal-cyan/30 bg-signal-cyan/10 px-2 py-0.5 text-xs font-semibold text-signal-cyan">
                          {t('localAiSourceCatalog')}
                        </span>
                      ) : (
                        <span className="inline-flex items-center rounded-md border border-brand-primary/35 bg-brand-primary/10 px-2 py-0.5 text-xs font-semibold text-brand-primary">
                          {t('localAiSourceImported')}
                        </span>
                      )}

                      {/* Active Badge */}
                      {entry.is_active && (
                        <span className="inline-flex items-center gap-1.5 rounded-md border border-signal-emerald/50 bg-signal-emerald/20 px-2.5 py-0.5 text-xs font-bold text-emerald-200">
                          <CheckCircle2 className="h-3.5 w-3.5 text-signal-emerald" aria-hidden="true" />
                          <span>{t('localAiActiveNowBadge')}</span>
                        </span>
                      )}

                      {/* Missing File Warning */}
                      {!entry.file_exists && (
                        <span className="inline-flex items-center gap-1 rounded-md border border-signal-rose/40 bg-signal-rose/15 px-2 py-0.5 text-xs font-semibold text-signal-rose">
                          <AlertTriangle className="h-3 w-3" aria-hidden="true" />
                          <span>{t('localAiFileMissing')}</span>
                        </span>
                      )}
                    </div>

                    {compatibilityHint && (
                      <p className={`text-xs text-slate-300 ${arTextClass}`}>
                        {compatibilityHint}
                      </p>
                    )}

                    {!compact && entry.path && (
                      <p
                        className="truncate text-xs text-slate-400 ltr-isolated"
                        title={entry.path}
                      >
                        {entry.path}
                      </p>
                    )}
                  </div>

                  {/* Per-model Actions */}
                  <div className="flex items-center gap-2 shrink-0">
                    <button
                      type="button"
                      onClick={() => void handleActivate(entry)}
                      disabled={!canActivate}
                      className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-3 text-xs font-bold transition-colors duration-150 ease-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary ${
                        entry.is_active
                          ? 'border-signal-emerald/30 bg-signal-emerald/10 text-signal-emerald cursor-default'
                          : 'border-obsidian-subtle bg-obsidian-card text-slate-100 hover:border-brand-primary/60 hover:bg-obsidian-hover disabled:cursor-not-allowed disabled:opacity-45'
                      }`}
                    >
                      {isActivating ? (
                        <>
                          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                          <span>{isAr ? 'جاري التشغيل...' : 'Starting...'}</span>
                        </>
                      ) : entry.is_active ? (
                        <>
                          <CheckCircle2 className="h-3.5 w-3.5" aria-hidden="true" />
                          <span>{t('localAiActiveNowBadge')}</span>
                        </>
                      ) : (
                        <>
                          <Play className="h-3.5 w-3.5" aria-hidden="true" />
                          <span>{t('localAiActivateBtn')}</span>
                        </>
                      )}
                    </button>

                    <button
                      type="button"
                      onClick={() =>
                        setConfirmDeleteId((prev) =>
                          prev === entry.id ? null : entry.id
                        )
                      }
                      disabled={isBusy}
                      aria-expanded={isConfirmingDelete}
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-obsidian-border bg-obsidian-card px-2.5 text-xs font-semibold text-slate-300 transition-colors duration-150 ease-out hover:border-signal-rose/50 hover:bg-signal-rose/10 hover:text-signal-rose disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal-rose"
                    >
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>{t('localAiDeleteBtn')}</span>
                    </button>
                  </div>
                </div>

                {/* Inline Delete Confirmation Bar */}
                {isConfirmingDelete && (
                  <div
                    role="region"
                    aria-label={isAr ? 'تأكيد حذف النموذج' : 'Confirm model deletion'}
                    className="mt-3 flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-signal-rose/35 bg-signal-rose/10 px-3 py-2.5 text-xs"
                  >
                    <p className={`text-rose-100 ${arTextClass}`}>
                      {entry.source === 'catalog' ? (
                        <>
                          {isAr
                            ? 'سيُحذف الملف من القرص وتُحرّر مساحة '
                            : 'This will delete the file from disk and free '}
                          <span className="ltr-isolated tabular-nums font-bold text-slate-50">
                            {formatSizeGb(entry.size_bytes)}
                          </span>
                        </>
                      ) : isAr ? (
                        'إزالة من القائمة فقط — لن يُحذف الملف الأصلي'
                      ) : (
                        'Remove from list only — the original file will not be deleted'
                      )}
                    </p>

                    <div className="flex items-center gap-2 shrink-0">
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(null)}
                        disabled={isDeleting}
                        className="inline-flex h-7 items-center rounded-md border border-obsidian-subtle bg-obsidian-card px-2.5 font-semibold text-slate-200 transition-colors duration-150 ease-out hover:bg-obsidian-hover disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary"
                      >
                        {t('confirmCancel')}
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleConfirmDelete(entry)}
                        disabled={isDeleting}
                        className="inline-flex h-7 items-center gap-1.5 rounded-md bg-signal-rose px-3 font-bold text-white transition-colors duration-150 ease-out hover:bg-rose-600 disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-signal-rose"
                      >
                        {isDeleting && (
                          <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
                        )}
                        <span>
                          {entry.source === 'catalog'
                            ? isAr
                              ? 'تأكيد الحذف'
                              : 'Confirm Delete'
                            : isAr
                              ? 'إزالة'
                              : 'Remove'}
                        </span>
                      </button>
                    </div>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
};

export default ModelManagerPanel;
