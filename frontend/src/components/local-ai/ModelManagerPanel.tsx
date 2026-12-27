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
      className={`rounded-panel border border-studio-border bg-studio-surface text-studio-primary ${
        compact ? 'p-3.5 space-y-3' : 'p-5 space-y-4'
      }`}
    >
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-studio-border pb-3">
        <div className="space-y-1">
          <h2 className={`text-base font-bold text-studio-primary ${arTextClass}`}>
            {isAr ? 'إدارة النماذج المثبتة' : 'Installed Models'}
          </h2>
          <div className="flex items-center gap-2 text-xs text-studio-secondary">
            <HardDrive className="h-3.5 w-3.5 shrink-0 text-accent-primary" aria-hidden="true" />
            <span>{t('localAiManagedStorage')}:</span>
            <span dir="ltr" className="ltr-isolated tabular-nums font-mono font-semibold text-studio-primary">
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
            className="inline-flex min-h-[44px] sm:min-h-[36px] min-w-[44px] sm:min-w-[36px] items-center justify-center rounded-control border border-studio-border bg-studio-elevated text-studio-secondary transition-colors duration-150 ease-out hover:border-studio-border-strong hover:bg-studio-hover hover:text-studio-primary disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-primary"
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
            className="inline-flex min-h-[44px] sm:min-h-[36px] items-center gap-2 rounded-control bg-accent-primary px-3.5 text-sm font-bold text-accent-ink transition-colors duration-150 ease-out hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-primary focus-visible:ring-offset-2 focus-visible:ring-offset-studio-surface"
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
          className="flex items-center gap-2.5 rounded-control border border-accent-primary/40 bg-accent-soft px-3.5 py-2.5 text-sm text-studio-primary"
        >
          <Loader2
            className="h-4 w-4 shrink-0 animate-spin text-accent-primary"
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
          className={`flex items-start justify-between gap-3 rounded-control border px-3.5 py-2.5 text-sm ${
            resolvedFeedback.tone === 'success'
              ? 'border-status-success/35 bg-status-success/10 text-studio-primary'
              : 'border-status-danger/40 bg-status-danger/10 text-studio-primary'
          }`}
        >
          <div className="flex items-start gap-2.5 min-w-0">
            {resolvedFeedback.tone === 'success' ? (
              <CheckCircle2
                className="mt-0.5 h-4 w-4 shrink-0 text-status-success"
                aria-hidden="true"
              />
            ) : (
              <AlertTriangle
                className="mt-0.5 h-4 w-4 shrink-0 text-status-danger"
                aria-hidden="true"
              />
            )}
            <div className="space-y-0.5 min-w-0">
              <p className={`font-semibold break-words ${arTextClass}`}>
                {resolvedFeedback.title}
              </p>
              {resolvedFeedback.detail && (
                <p className={`text-xs text-studio-secondary break-words ${arTextClass}`}>
                  {resolvedFeedback.detail}
                </p>
              )}
            </div>
          </div>

          <button
            type="button"
            onClick={() => setFeedback(null)}
            aria-label={isAr ? 'إغلاق التنبيه' : 'Dismiss notification'}
            className="rounded-control p-1.5 text-studio-secondary transition-colors duration-150 ease-out hover:bg-studio-hover hover:text-studio-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-primary"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      )}

      {/* Load Error */}
      {loadErrorMessage && (
        <div
          role="alert"
          className="flex items-start gap-2.5 rounded-control border border-status-danger/40 bg-status-danger/10 px-3.5 py-3 text-sm text-studio-primary"
        >
          <AlertTriangle
            className="mt-0.5 h-4 w-4 shrink-0 text-status-danger"
            aria-hidden="true"
          />
          <p className={arTextClass}>{loadErrorMessage}</p>
        </div>
      )}

      {/* Loading State */}
      {isLoading ? (
        <div className="flex items-center justify-center gap-2.5 py-8 text-sm text-studio-secondary">
          <Loader2 className="h-4 w-4 animate-spin text-accent-primary" aria-hidden="true" />
          <span>
            {isAr
              ? 'جاري تحميل قائمة النماذج المثبتة...'
              : 'Loading installed models...'}
          </span>
        </div>
      ) : models.length === 0 && !loadErrorMessage ? (
        <div className="rounded-panel border border-dashed border-studio-border bg-studio-canvas/60 px-4 py-7 text-center space-y-1.5">
          <p className={`text-sm font-semibold text-studio-primary ${arTextClass}`}>
            {isAr
              ? 'لا توجد نماذج محلية مثبتة حالياً'
              : 'No local models installed yet'}
          </p>
          <p className={`text-xs text-studio-secondary ${arTextClass}`}>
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
                className={`rounded-panel border transition-colors duration-150 ease-out ${
                  entry.is_active
                    ? 'border-status-success/45 bg-studio-canvas'
                    : !entry.file_exists
                      ? 'border-status-danger/35 bg-studio-canvas/80'
                      : 'border-studio-border bg-studio-canvas/70 hover:border-studio-border-strong'
                } ${compact ? 'p-3' : 'p-4'}`}
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  {/* Model Info */}
                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <h3 dir="ltr" className="text-sm font-bold font-mono text-studio-primary ltr-isolated break-all">
                        {entry.display_name}
                      </h3>

                      <span dir="ltr" className="ltr-isolated tabular-nums font-mono text-xs font-semibold text-studio-secondary">
                        {formatSizeGb(entry.size_bytes)}
                      </span>

                      {/* Source Badge */}
                      {entry.source === 'catalog' ? (
                        <span className="inline-flex items-center rounded-badge border border-accent-primary/30 bg-accent-soft px-2 py-0.5 text-xs font-semibold text-accent-primary">
                          {t('localAiSourceCatalog')}
                        </span>
                      ) : (
                        <span className="inline-flex items-center rounded-badge border border-studio-border-strong bg-studio-elevated px-2 py-0.5 text-xs font-semibold text-studio-primary">
                          {t('localAiSourceImported')}
                        </span>
                      )}

                      {/* Active Badge */}
                      {entry.is_active && (
                        <span className="inline-flex items-center gap-1.5 rounded-badge border border-status-success/45 bg-status-success/15 px-2.5 py-0.5 text-xs font-bold text-status-success">
                          <CheckCircle2 className="h-3.5 w-3.5 text-status-success" aria-hidden="true" />
                          <span>{t('localAiActiveNowBadge')}</span>
                        </span>
                      )}

                      {/* Missing File Warning */}
                      {!entry.file_exists && (
                        <span className="inline-flex items-center gap-1 rounded-badge border border-status-danger/40 bg-status-danger/15 px-2 py-0.5 text-xs font-semibold text-status-danger">
                          <AlertTriangle className="h-3 w-3" aria-hidden="true" />
                          <span>{t('localAiFileMissing')}</span>
                        </span>
                      )}
                    </div>

                    {compatibilityHint && (
                      <p className={`text-xs text-studio-secondary ${arTextClass}`}>
                        {compatibilityHint}
                      </p>
                    )}

                    {!compact && entry.path && (
                      <p
                        dir="ltr"
                        className="truncate text-xs font-mono tabular-nums text-studio-secondary ltr-isolated"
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
                      className={`inline-flex min-h-[44px] sm:min-h-[36px] items-center gap-1.5 rounded-control border px-3 text-xs font-bold transition-colors duration-150 ease-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-primary ${
                        entry.is_active
                          ? 'border-status-success/35 bg-status-success/10 text-status-success cursor-default'
                          : 'border-studio-border-strong bg-studio-elevated text-studio-primary hover:border-accent-primary/60 hover:bg-studio-hover disabled:cursor-not-allowed disabled:opacity-45'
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
                      className="inline-flex min-h-[44px] sm:min-h-[36px] items-center gap-1.5 rounded-control border border-studio-border bg-studio-elevated px-2.5 text-xs font-semibold text-studio-secondary transition-colors duration-150 ease-out hover:border-status-danger/50 hover:bg-status-danger/10 hover:text-status-danger disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-status-danger"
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
                    className="mt-3 flex flex-wrap items-center justify-between gap-2.5 rounded-control border border-status-danger/35 bg-status-danger/10 px-3 py-2.5 text-xs"
                  >
                    <p className={`text-studio-primary ${arTextClass}`}>
                      {entry.source === 'catalog' ? (
                        <>
                          {isAr
                            ? 'سيُحذف الملف من القرص وتُحرّر مساحة '
                            : 'This will delete the file from disk and free '}
                          <span dir="ltr" className="ltr-isolated tabular-nums font-mono font-bold text-studio-primary">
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
                        className="inline-flex min-h-[44px] sm:min-h-[36px] items-center rounded-control border border-studio-border-strong bg-studio-elevated px-2.5 font-semibold text-studio-primary transition-colors duration-150 ease-out hover:bg-studio-hover disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-primary"
                      >
                        {t('confirmCancel')}
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleConfirmDelete(entry)}
                        disabled={isDeleting}
                        className="inline-flex min-h-[44px] sm:min-h-[36px] items-center gap-1.5 rounded-control bg-status-danger px-3 font-bold text-white transition-colors duration-150 ease-out hover:bg-status-danger/90 disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-status-danger"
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
