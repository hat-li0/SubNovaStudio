import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Loader2, RefreshCw, Sparkles, Lock, X, AlertCircle, Check } from 'lucide-react';
import { SubtitleCue, TranslationConfig } from '../../core/types';
import { getArabicFontCssFamily } from '../../core/arabicFonts';
import { getLanguageDirection, isArabicLanguage, isRtlLanguage } from '../../core/languages';
import { api, CueAlternative } from '../../services/api';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  projectId: string;
  cue: SubtitleCue;
  anchorRect: DOMRect;
  arabicFont: string;
  aiConfig: TranslationConfig;
  onApply: (translation: string) => void;
  onClose: () => void;
}

function visibleLength(text: string): number {
  return text
    .replace(/\{[^}]+\}/g, '')
    .replace(/<[^>]+>/g, '')
    .replace(/[\u064B-\u065F\u0670\u200B-\u200F\u202A-\u202E\uFEFF]/g, '')
    .replace(/\\N/g, '')
    .replace(/\s+/g, '')
    .length;
}

export const CueAlternativesPopover: React.FC<Props> = ({
  projectId,
  cue,
  anchorRect,
  arabicFont,
  aiConfig,
  onApply,
  onClose,
}) => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const popoverRef = useRef<HTMLDivElement>(null);
  const reqCounterRef = useRef(0);
  const [alternatives, setAlternatives] = useState<CueAlternative[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [isLockedResp, setIsLockedResp] = useState(cue.review_status === 'locked');
  const [error, setError] = useState<string | null>(null);
  const [pos, setPos] = useState<{ top: number; left: number; width: number }>({
    top: anchorRect.bottom + 6,
    left: anchorRect.left,
    width: Math.min(360, window.innerWidth - 24),
  });

  const isLocked = cue.review_status === 'locked' || isLockedResp;
  const durationSec = Math.max(0.1, (cue.end_ms - cue.start_ms) / 1000);
  const targetDir = getLanguageDirection(aiConfig.target_lang);
  const targetUsesArabicFont =
    isArabicLanguage(aiConfig.target_lang) || isRtlLanguage(aiConfig.target_lang);

  const fetchAlternatives = async () => {
    if (cue.review_status === 'locked') {
      setIsLockedResp(true);
      setAlternatives([]);
      return;
    }
    const reqId = ++reqCounterRef.current;
    setIsLoading(true);
    setError(null);
    try {
      const res = await api.generateCueAlternatives(projectId, cue.id, aiConfig);
      if (reqId !== reqCounterRef.current) return;
      if (res.locked) {
        setIsLockedResp(true);
        setAlternatives([]);
      } else {
        setIsLockedResp(false);
        setAlternatives(res.alternatives || []);
      }
    } catch (e: any) {
      if (reqId !== reqCounterRef.current) return;
      setError(e?.message || t('altConnectError'));
    } finally {
      if (reqId === reqCounterRef.current) setIsLoading(false);
    }
  };

  useEffect(() => {
    fetchAlternatives();
    return () => {
      reqCounterRef.current += 1;
    };
  }, [projectId, cue.id]);

  // Clamp position within viewport and flip above anchor when space below is tight
  useLayoutEffect(() => {
    const width = Math.min(360, window.innerWidth - 24);
    const elHeight = popoverRef.current?.offsetHeight || 280;
    const pad = 12;
    let left = anchorRect.right - width;
    if (left < pad) left = pad;
    if (left + width > window.innerWidth - pad) left = Math.max(pad, window.innerWidth - width - pad);

    let top = anchorRect.bottom + 6;
    if (top + elHeight > window.innerHeight - pad) {
      const above = anchorRect.top - elHeight - 6;
      top = above >= pad ? above : Math.max(pad, window.innerHeight - elHeight - pad);
    }
    setPos({ top, left, width });
  }, [anchorRect, alternatives.length, isLoading, error]);

  // Close on Escape or outside click
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    const onMouseDown = (e: MouseEvent) => {
      if (popoverRef.current && !popoverRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onMouseDown);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onMouseDown);
    };
  }, [onClose]);

  return createPortal(
    <div
      ref={popoverRef}
      dir={dir}
      role="dialog"
      aria-label={t('altAriaLabel', { id: cue.id })}
      style={{ top: pos.top, left: pos.left, width: pos.width }}
      className="fixed z-50 rounded-lg bg-obsidian-card border border-obsidian-border shadow-2xl shadow-black/60 p-3 text-xs text-studio-primary flex flex-col gap-2.5"
      onClick={(e) => e.stopPropagation()}
    >
      {/* Header */}
      <div className="flex items-center justify-between border-b border-obsidian-border pb-2">
        <div className="flex items-center gap-1.5 font-semibold text-studio-primary">
          <Sparkles className="w-3.5 h-3.5 text-cyan-400" />
          <span>{t('altHeader')}</span>
          <span className="font-mono text-[10px] text-studio-secondary ltr-isolated">#{cue.id}</span>
        </div>
        <div className="flex items-center gap-1">
          {!isLocked && (
            <button
              type="button"
              disabled={isLoading}
              onClick={fetchAlternatives}
              title={t('altRegenerateTitle')}
              aria-label={t('altRegenerateAria')}
              className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-cyan-300 disabled:opacity-40 transition-colors"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${isLoading ? 'animate-spin' : ''}`} />
            </button>
          )}
          <button
            type="button"
            onClick={onClose}
            aria-label={t('altCloseAria')}
            className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary transition-colors"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* 4 Required UI States */}
      {isLocked ? (
        <div className="flex items-center gap-2 p-3 rounded-md bg-indigo-950/50 border border-indigo-700/50 text-accent-indigo text-[11px]">
          <Lock className="w-4 h-4 shrink-0" />
          <span>{t('altLockedHint')}</span>
        </div>
      ) : isLoading ? (
        <div className="flex flex-col items-center justify-center py-6 gap-2 text-cyan-300">
          <Loader2 className="w-5 h-5 animate-spin" />
          <span className="text-[11px]">{t('altGenerating')}</span>
        </div>
      ) : error ? (
        <div className="flex flex-col gap-2 p-2.5 rounded-md bg-rose-950/60 border border-rose-800/50 text-status-danger text-[11px]">
          <div className="flex items-start gap-2">
            <AlertCircle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
            <span className="leading-relaxed">{error}</span>
          </div>
          <button
            type="button"
            onClick={fetchAlternatives}
            className="self-end px-2.5 py-1 rounded bg-rose-900/70 hover:bg-rose-800 text-white text-[10px] font-semibold"
          >
            {t('altRetry')}
          </button>
        </div>
      ) : alternatives.length === 0 ? (
        <div className="flex flex-col items-center gap-2 py-5 text-studio-secondary text-[11px] text-center">
          <span>{t('altEmpty')}</span>
          <button
            type="button"
            onClick={fetchAlternatives}
            className="px-3 py-1 rounded bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-cyan-300 text-[10px] font-semibold"
          >
            {t('altRetry')}
          </button>
        </div>
      ) : (
        <div className="flex flex-col gap-2 max-h-[300px] overflow-y-auto">
          {alternatives.map((alt, idx) => {
            const len = visibleLength(alt.translation);
            const cps = Math.round((len / durationSec) * 10) / 10;
            const highCps = cps > 20;
            return (
              <div
                key={idx}
                className="flex flex-col gap-1.5 p-2.5 rounded-md bg-obsidian-canvas border border-obsidian-border hover:border-cyan-600/60 transition-colors"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-cyan-950/80 text-cyan-300 border border-cyan-800/50">
                    {alt.style}
                  </span>
                  <span
                    className={`font-mono text-[10px] ltr-isolated ${
                      highCps ? 'text-amber-300' : 'text-studio-secondary'
                    }`}
                  >
                    {len}c • {cps.toFixed(1)} CPS
                  </span>
                </div>
                <p
                  dir={targetDir}
                  className={`text-sm leading-relaxed text-status-success select-text text-start ${
                    targetUsesArabicFont ? 'arabic-text' : 'font-sans'
                  }`}
                  style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
                >
                  {alt.translation.replace(/\\N/g, '\n')}
                </p>
                <div className="flex justify-end">
                  <button
                    type="button"
                    disabled={isLocked}
                    onClick={() => onApply(alt.translation)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold text-[10px] transition-colors"
                  >
                    <Check className="w-3 h-3" />
                    <span>{t('altApply')}</span>
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>,
    document.body
  );
};
