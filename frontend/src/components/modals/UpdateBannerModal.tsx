import React, { useEffect, useState } from 'react';
import { Download, Loader2, AlertTriangle, X, Sparkles, Copy, Check } from 'lucide-react';
import { useI18nStore } from '../../store/i18nStore';
import {
  useUpdaterStore,
  checkForAppUpdate,
  installAvailableUpdate,
  dismissUpdateModal,
} from '../../services/updater';

export const UpdateBannerModal: React.FC = () => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);

  const isModalOpen = useUpdaterStore((s) => s.isModalOpen);
  const availableVersion = useUpdaterStore((s) => s.availableVersion);
  const releaseNotes = useUpdaterStore((s) => s.releaseNotes);
  const isInstalling = useUpdaterStore((s) => s.isInstalling);
  const downloadPercent = useUpdaterStore((s) => s.downloadPercent);
  const downloadedBytes = useUpdaterStore((s) => s.downloadedBytes);
  const totalBytes = useUpdaterStore((s) => s.totalBytes);
  const downloadFinished = useUpdaterStore((s) => s.downloadFinished);
  const installError = useUpdaterStore((s) => s.installError);
  const installErrorDetail = useUpdaterStore((s) => s.installErrorDetail);
  const [copiedError, setCopiedError] = useState(false);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      checkForAppUpdate(true).catch(() => {});
    }, 4000);
    return () => window.clearTimeout(timer);
  }, []);

  if (!isModalOpen || !availableVersion) {
    return null;
  }

  const formatMb = (bytes: number) => (bytes / (1024 * 1024)).toFixed(1);
  const isFinishing = downloadFinished || downloadPercent >= 100;

  return (
    <div
      dir={dir}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="update-banner-modal-title"
    >
      <div className="w-full max-w-lg flex flex-col bg-obsidian-card border border-obsidian-border rounded-xl shadow-2xl overflow-hidden text-studio-primary">
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-canvas/70 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-lg bg-indigo-500/15 border border-indigo-500/35 flex items-center justify-center text-indigo-300 shrink-0">
              <Sparkles className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h2 id="update-banner-modal-title" className="text-sm font-semibold text-studio-primary truncate">
                {t('updaterAvailableTitle')}
              </h2>
              <p className="text-xs text-studio-secondary truncate tabular-nums">
                {t('updaterAvailableSubtitle', { version: availableVersion })}
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={isInstalling}
            onClick={dismissUpdateModal}
            className="p-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover disabled:opacity-40 transition-colors"
            aria-label={t('closeBtn')}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="px-5 py-4 space-y-4">
          <div className="space-y-1.5">
            <h3 className="text-xs font-semibold text-studio-secondary">
              {t('updaterReleaseNotesTitle')}
            </h3>
            <div className="max-h-48 overflow-y-auto rounded-lg border border-obsidian-border bg-obsidian-canvas/60 p-3 text-xs text-studio-secondary leading-relaxed whitespace-pre-wrap">
              {releaseNotes?.trim() || t('updaterNoReleaseNotes')}
            </div>
          </div>

          {isInstalling && (
            <div className="rounded-lg border border-indigo-500/40 bg-indigo-950/25 p-3 space-y-1.5">
              <div className="flex items-center justify-between gap-2 text-xs text-accent-indigo tabular-nums">
                <span className="inline-flex items-center gap-1.5">
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  <span>
                    {isFinishing
                      ? t('updaterInstalling')
                      : totalBytes > 0
                        ? t('updaterDownloadingBytes', {
                            downloaded: formatMb(downloadedBytes),
                            total: formatMb(totalBytes),
                            percent: downloadPercent,
                          })
                        : t('updaterDownloading', { percent: downloadPercent })}
                  </span>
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

          {installError && (
            <div className="rounded-lg border border-rose-500/40 bg-rose-950/30 px-3 py-2 text-xs text-status-danger space-y-1.5">
              <div className="flex items-center gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0" />
                <span className="break-words">{installError}</span>
              </div>
              {installErrorDetail && (
                <details className="pt-1 border-t border-rose-500/25">
                  <summary className="cursor-pointer text-[11px] text-rose-300/90 hover:text-status-danger select-none">
                    {t('updaterTechnicalDetailsToggle')}
                  </summary>
                  <div className="mt-1.5 space-y-1.5">
                    <pre
                      dir="ltr"
                      className="p-2 rounded bg-black/30 border border-rose-500/25 font-mono text-[10px] text-status-danger/90 whitespace-pre-wrap break-all select-text"
                    >
                      {installErrorDetail}
                    </pre>
                    <button
                      type="button"
                      onClick={() => {
                        navigator.clipboard?.writeText(installErrorDetail).then(() => {
                          setCopiedError(true);
                          window.setTimeout(() => setCopiedError(false), 2000);
                        }).catch(() => {});
                      }}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-rose-900/50 hover:bg-rose-800/60 border border-rose-700/40 text-[10px] text-status-danger transition-colors"
                    >
                      {copiedError ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                      <span>{copiedError ? t('updaterErrorCopied') : t('updaterCopyErrorBtn')}</span>
                    </button>
                  </div>
                </details>
              )}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-canvas/70 shrink-0">
          <button
            type="button"
            disabled={isInstalling}
            onClick={dismissUpdateModal}
            className="px-3 py-1.5 rounded-md hover:bg-studio-elevated text-studio-secondary hover:text-studio-primary disabled:opacity-40 text-xs transition-colors"
          >
            {t('updaterLaterBtn')}
          </button>
          <button
            type="button"
            disabled={isInstalling}
            onClick={() => {
              installAvailableUpdate().catch(() => {});
            }}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-white font-medium text-xs transition-colors shadow-sm"
          >
            {isInstalling ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Download className="w-3.5 h-3.5" />
            )}
            <span>{isInstalling ? t('updaterInstalling') : t('updaterInstallBtn')}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
