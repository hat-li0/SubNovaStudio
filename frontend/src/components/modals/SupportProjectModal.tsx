import React, { useEffect } from 'react';
import { Coffee, ExternalLink, Heart, Star, Sparkles, X } from 'lucide-react';
import { useI18nStore } from '../../store/i18nStore';
import { useSupportStore } from '../../store/supportStore';
import { useToastStore } from '../../store/toastStore';
import { ApprovedExternalUrl, openExternalLink, SUPPORT_LINKS } from '../../core/links';

export const SupportProjectModal: React.FC = () => {
  const locale = useI18nStore((s) => s.locale);
  const t = useI18nStore((s) => s.t);
  const isOpen = useSupportStore((s) => s.isModalOpen);
  const triggerReason = useSupportStore((s) => s.triggerReason);
  const exportCount = useSupportStore((s) => s.exportCount);
  const closeModal = useSupportStore((s) => s.closeModal);
  const remindLater = useSupportStore((s) => s.remindLater);
  const dontShowAgain = useSupportStore((s) => s.dontShowAgain);
  const markSupported = useSupportStore((s) => s.markSupported);

  const handleDismiss = () => {
    if (triggerReason === 'manual') {
      closeModal();
    } else {
      remindLater();
    }
  };

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (triggerReason === 'manual') {
          closeModal();
        } else {
          remindLater();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, triggerReason, closeModal, remindLater]);

  if (!isOpen) return null;

  const handleOpenSupportLink = async (url: ApprovedExternalUrl) => {
    const opened = await openExternalLink(url);
    if (opened) {
      markSupported();
      useToastStore.getState().addToast('success', t('supportThankYouToast'));
    } else {
      useToastStore.getState().addToast('error', t('supportLinkOpenFailed'));
    }
  };

  const milestoneText =
    triggerReason === 'exports'
      ? t('supportModalMilestoneExports', { count: exportCount })
      : triggerReason === 'translation'
      ? t('supportModalMilestoneTranslation')
      : null;

  return (
    <div
      dir={locale === 'ar' ? 'rtl' : 'ltr'}
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={handleDismiss}
      role="dialog"
      aria-modal="true"
      aria-labelledby="support-project-modal-title"
    >
      <div
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-md max-h-[88vh] shadow-2xl overflow-y-auto flex flex-col"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-3 px-5 py-4 border-b border-obsidian-border bg-obsidian-hover/40">
          <div className="flex items-start gap-3 min-w-0">
            <div className="w-9 h-9 rounded-lg bg-rose-500/15 border border-rose-500/30 flex items-center justify-center text-rose-400 shrink-0 mt-0.5">
              <Heart className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h2
                id="support-project-modal-title"
                className="text-sm font-semibold text-studio-primary leading-snug"
              >
                {t('supportModalTitle')}
              </h2>
              <p className="text-[11px] text-studio-secondary mt-0.5">
                {t('supportModalBadge')}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={handleDismiss}
            aria-label={t('closeBtn')}
            className="p-1 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover transition-colors shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="p-5 flex flex-col gap-4">
          {milestoneText && (
            <div className="flex items-start gap-2.5 p-3 rounded-lg bg-amber-950/35 border border-brand-primary/30 text-xs text-status-warning leading-relaxed">
              <Sparkles className="w-4 h-4 text-brand-primary shrink-0 mt-0.5" />
              <span>{milestoneText}</span>
            </div>
          )}

          <div className="space-y-1.5">
            <p className="text-xs font-medium text-studio-primary leading-relaxed">
              {t('supportModalSubtitle')}
            </p>
            <p className="text-xs text-studio-secondary leading-relaxed">
              {t('supportModalDescription')}
            </p>
          </div>

          <div className="flex flex-col gap-2.5">
            <button
              type="button"
              onClick={() => handleOpenSupportLink(SUPPORT_LINKS.kofi)}
              className="w-full flex items-center justify-between gap-3 px-4 py-3 rounded-lg bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border hover:border-brand-primary/50 text-start transition-colors group"
            >
              <div className="flex items-center gap-3 min-w-0">
                <div className="w-8 h-8 rounded-md bg-brand-primary/15 border border-brand-primary/30 flex items-center justify-center text-brand-primary shrink-0">
                  <Coffee className="w-4 h-4" />
                </div>
                <div className="min-w-0">
                  <div className="text-xs font-semibold text-studio-primary group-hover:text-brand-primary transition-colors">
                    {t('supportKofiTitle')}
                  </div>
                  <div className="text-[11px] text-studio-secondary truncate">
                    {t('supportKofiDesc')}
                  </div>
                </div>
              </div>
              <ExternalLink className="w-3.5 h-3.5 text-studio-muted group-hover:text-brand-primary transition-colors shrink-0" />
            </button>

            <button
              type="button"
              onClick={() => handleOpenSupportLink(SUPPORT_LINKS.creatorsSa)}
              className="w-full flex items-center justify-between gap-3 px-4 py-3 rounded-lg bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border hover:border-emerald-500/50 text-start transition-colors group"
            >
              <div className="flex items-center gap-3 min-w-0">
                <div className="w-8 h-8 rounded-md bg-emerald-500/15 border border-emerald-500/30 flex items-center justify-center text-emerald-400 shrink-0">
                  <Heart className="w-4 h-4" />
                </div>
                <div className="min-w-0">
                  <div className="text-xs font-semibold text-studio-primary group-hover:text-emerald-300 transition-colors">
                    {t('supportCreatorsSaTitle')}
                  </div>
                  <div className="text-[11px] text-studio-secondary truncate">
                    {t('supportCreatorsSaDesc')}
                  </div>
                </div>
              </div>
              <ExternalLink className="w-3.5 h-3.5 text-studio-muted group-hover:text-emerald-400 transition-colors shrink-0" />
            </button>

            <button
              type="button"
              onClick={() => handleOpenSupportLink(SUPPORT_LINKS.github)}
              className="w-full flex items-center justify-between gap-3 px-4 py-3 rounded-lg bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border hover:border-signal-cyan/50 text-start transition-colors group"
            >
              <div className="flex items-center gap-3 min-w-0">
                <div className="w-8 h-8 rounded-md bg-signal-cyan/15 border border-signal-cyan/30 flex items-center justify-center text-signal-cyan shrink-0">
                  <Star className="w-4 h-4" />
                </div>
                <div className="min-w-0">
                  <div className="text-xs font-semibold text-studio-primary group-hover:text-signal-cyan transition-colors">
                    {t('supportGithubStarTitle')}
                  </div>
                  <div className="text-[11px] text-studio-secondary truncate">
                    {t('supportGithubStarDesc')}
                  </div>
                </div>
              </div>
              <ExternalLink className="w-3.5 h-3.5 text-studio-muted group-hover:text-signal-cyan transition-colors shrink-0" />
            </button>
          </div>
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30">
          <button
            type="button"
            onClick={dontShowAgain}
            className="px-2.5 py-1.5 rounded-md text-[11px] text-studio-secondary hover:text-studio-primary hover:bg-obsidian-hover transition-colors"
          >
            {t('supportDontShowAgain')}
          </button>
          <button
            type="button"
            onClick={remindLater}
            className="px-3.5 py-1.5 rounded-md bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-xs font-medium text-studio-primary transition-colors"
          >
            {t('supportRemindLater')}
          </button>
        </div>
      </div>
    </div>
  );
};
