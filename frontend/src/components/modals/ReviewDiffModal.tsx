import React, { useMemo, useState } from 'react';
import { X, RotateCcw, Check, History, Sparkles } from 'lucide-react';
import { useProjectStore } from '../../store/projectStore';
import { useSettingsStore } from '../../store/settingsStore';
import { usePlayerStore } from '../../store/playerStore';
import { useI18nStore } from '../../store/i18nStore';
import { getArabicFontCssFamily } from '../../core/arabicFonts';
import {
  getLanguageDirection,
  isArabicLanguage,
  isAutoLanguage,
  isRtlLanguage,
} from '../../core/languages';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onOpenSnapshots?: () => void;
}

export const ReviewDiffModal: React.FC<Props> = ({ isOpen, onClose, onOpenSnapshots }) => {
  const { dir, t } = useI18nStore();
  const currentProject = useProjectStore((s) => s.currentProject);
  const detectedSourceLang = useProjectStore((s) => s.detectedSourceLang);
  const lastReviewSummary = useProjectStore((s) => s.lastReviewSummary);
  const updateCue = useProjectStore((s) => s.updateCue);
  const config = useSettingsStore((s) => s.config);
  const arabicFont = usePlayerStore((s) => s.arabicFont);
  const [itemState, setItemState] = useState<Record<number, 'reverted' | 'accepted'>>({});

  const rawSourceLang = currentProject?.source_lang || config.source_lang || 'English';
  const effectiveSourceLang =
    isAutoLanguage(rawSourceLang) && detectedSourceLang ? detectedSourceLang : rawSourceLang;
  const sourceLang = isAutoLanguage(effectiveSourceLang) ? 'English' : effectiveSourceLang;
  const targetLang = currentProject?.target_lang || config.target_lang || 'Arabic';
  const sourceDir = getLanguageDirection(sourceLang);
  const targetDir = getLanguageDirection(targetLang);
  const sourceUsesArabicFont = isArabicLanguage(sourceLang) || isRtlLanguage(sourceLang);
  const targetUsesArabicFont = isArabicLanguage(targetLang) || isRtlLanguage(targetLang);

  const appliedDiffs = useMemo(
    () => (lastReviewSummary?.diffs || []).filter((d) => d.applied),
    [lastReviewSummary]
  );

  if (!isOpen || !lastReviewSummary) return null;

  const handleRevert = (cueId: number, beforeText: string) => {
    updateCue(cueId, { translated_text: beforeText });
    setItemState((prev) => ({ ...prev, [cueId]: 'reverted' }));
  };

  const handleAccept = (cueId: number) => {
    updateCue(cueId, { review_status: 'reviewed' });
    setItemState((prev) => ({ ...prev, [cueId]: 'accepted' }));
  };

  return (
    <div
      className="fixed inset-0 z-[120] flex items-center justify-center bg-black/70 p-4"
      dir={dir}
      role="dialog"
      aria-modal="true"
      aria-label={t('reviewDiffTitle')}
    >
      <div className="w-full max-w-4xl max-h-[85vh] flex flex-col rounded-panel border border-studio-border bg-studio-surface shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-4 py-3 border-b border-studio-border bg-studio-canvas">
          <div className="flex items-center gap-2 min-w-0">
            <Sparkles className="w-4 h-4 text-violet-400 shrink-0" />
            <h2 className="text-sm font-bold text-studio-primary truncate">
              {t('reviewDiffTitle')}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-control hover:bg-studio-elevated text-studio-secondary hover:text-studio-primary transition-colors"
            aria-label={t('snapCloseAria')}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 px-4 py-2.5 border-b border-studio-border-subtle bg-studio-elevated/40 text-xs">
          <div className="rounded-control border border-studio-border px-2.5 py-1.5 bg-studio-canvas">
            <span className="text-studio-secondary">{t('reviewDiffReviewed')}: </span>
            <span className="font-mono font-semibold text-studio-primary">{lastReviewSummary.reviewed_cues}</span>
          </div>
          <div className="rounded-control border border-violet-700/50 px-2.5 py-1.5 bg-violet-950/30">
            <span className="text-violet-300">{t('reviewDiffPatched')}: </span>
            <span className="font-mono font-semibold text-violet-200">{lastReviewSummary.patched_cues}</span>
          </div>
          <div className="rounded-control border border-amber-700/50 px-2.5 py-1.5 bg-amber-950/30">
            <span className="text-amber-300">{t('reviewDiffRejected')}: </span>
            <span className="font-mono font-semibold text-amber-200">{lastReviewSummary.rejected_patches}</span>
          </div>
          <div className="rounded-control border border-emerald-700/50 px-2.5 py-1.5 bg-emerald-950/30">
            <span className="text-emerald-300">{t('reviewDiffProtected')}: </span>
            <span className="font-mono font-semibold text-emerald-200">{lastReviewSummary.skipped_protected_cues}</span>
          </div>
        </div>

        <div className="flex-1 overflow-y-auto p-4 space-y-3">
          {appliedDiffs.length === 0 ? (
            <div className="text-center text-sm text-studio-secondary py-10">
              {t('reviewDiffEmpty')}
            </div>
          ) : (
            appliedDiffs.map((diff) => {
              const state = itemState[diff.cue_id];
              return (
                <div
                  key={diff.cue_id}
                  className="rounded-panel border border-studio-border bg-studio-canvas p-3 space-y-2"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="font-mono text-xs px-1.5 py-0.5 rounded bg-studio-elevated text-studio-primary border border-studio-border">
                        #{diff.cue_id}
                      </span>
                      <span className="text-[11px] px-2 py-0.5 rounded-full bg-violet-950/70 text-violet-300 border border-violet-700/50">
                        {diff.reason || 'review'}
                      </span>
                      <span
                        className={`text-xs text-studio-secondary truncate text-start ${
                          sourceUsesArabicFont ? 'arabic-text' : 'font-sans'
                        }`}
                        dir={sourceDir}
                        style={sourceUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                      >
                        {diff.source_text}
                      </span>
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <button
                        type="button"
                        disabled={state === 'reverted'}
                        onClick={() => handleRevert(diff.cue_id, diff.before)}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control text-xs border border-amber-700/60 bg-amber-950/40 text-amber-200 hover:bg-amber-900/50 disabled:opacity-50"
                      >
                        <RotateCcw className="w-3 h-3" />
                        <span>{state === 'reverted' ? t('reviewDiffReverted') : t('reviewDiffRevert')}</span>
                      </button>
                      <button
                        type="button"
                        disabled={state === 'accepted'}
                        onClick={() => handleAccept(diff.cue_id)}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control text-xs border border-emerald-700/60 bg-emerald-950/40 text-emerald-200 hover:bg-emerald-900/50 disabled:opacity-50"
                      >
                        <Check className="w-3 h-3" />
                        <span>{state === 'accepted' ? t('reviewDiffAccepted') : t('reviewDiffAccept')}</span>
                      </button>
                    </div>
                  </div>
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-2 text-xs">
                    <div className="rounded-control border border-rose-800/40 bg-rose-950/20 p-2">
                      <div className="text-[10px] text-rose-300 mb-1">{t('reviewDiffBefore')}</div>
                      <div
                        className={`text-studio-primary whitespace-pre-wrap text-start ${
                          targetUsesArabicFont ? 'arabic-text' : 'font-sans'
                        }`}
                        dir={targetDir}
                        style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                      >
                        {diff.before}
                      </div>
                    </div>
                    <div className="rounded-control border border-emerald-800/40 bg-emerald-950/20 p-2">
                      <div className="text-[10px] text-emerald-300 mb-1">{t('reviewDiffAfter')}</div>
                      <div
                        className={`text-studio-primary whitespace-pre-wrap text-start ${
                          targetUsesArabicFont ? 'arabic-text' : 'font-sans'
                        }`}
                        dir={targetDir}
                        style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                      >
                        {diff.after}
                      </div>
                    </div>
                  </div>
                </div>
              );
            })
          )}
        </div>

        <div className="flex items-center justify-between gap-2 px-4 py-3 border-t border-studio-border bg-studio-canvas">
          {onOpenSnapshots ? (
            <button
              type="button"
              onClick={() => {
                onClose();
                onOpenSnapshots();
              }}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control text-xs border border-studio-border bg-studio-elevated hover:border-accent-primary text-studio-primary"
            >
              <History className="w-3.5 h-3.5" />
              <span>{t('reviewDiffOpenSnapshots')}</span>
            </button>
          ) : (
            <div />
          )}
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-control text-xs bg-accent-primary text-white hover:opacity-90"
          >
            {t('snapCloseAria')}
          </button>
        </div>
      </div>
    </div>
  );
};
