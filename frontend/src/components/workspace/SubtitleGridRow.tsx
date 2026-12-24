import React, { useState, useEffect } from 'react';
import { SubtitleCue, QAWarning, WorkCharacter, CueReviewStatus } from '../../core/types';
import { getArabicFontCssFamily } from '../../core/arabicFonts';
import { useI18nStore } from '../../store/i18nStore';
import { useProjectStore } from '../../store/projectStore';
import { api } from '../../services/api';
import { AlertCircle, AlertTriangle, Check, Info, User, Sparkles, Move, Compass, Lock, Flag, CheckCircle2, Circle, Camera, Loader2, X } from 'lucide-react';

const REVIEW_STATUS_ORDER: CueReviewStatus[] = ['draft', 'reviewed', 'flagged', 'locked'];
const EMPTY_CHARACTERS: WorkCharacter[] = [];

function nextReviewStatus(current: CueReviewStatus): CueReviewStatus {
  const idx = REVIEW_STATUS_ORDER.indexOf(current);
  return REVIEW_STATUS_ORDER[(idx + 1) % REVIEW_STATUS_ORDER.length];
}

function formatTimestamp(ms: number): string {
  const totalSeconds = Math.max(0, ms) / 1000;
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = Math.floor(totalSeconds % 60);
  const millis = Math.floor(ms % 1000);
  return `${hours.toString().padStart(2, '0')}:${minutes.toString().padStart(2, '0')}:${seconds.toString().padStart(2, '0')}.${millis.toString().padStart(3, '0')}`;
}

export interface SubtitleGridRowProps {
  cue: SubtitleCue;
  rowIndex: number;
  virtualStart: number;
  measureElement?: (el: HTMLDivElement | null) => void;
  shouldStartEditing?: boolean;
  onConsumeAutoEdit?: (cueId: number) => void;
  isActive: boolean;
  isSelected: boolean;
  isTranslating: boolean;
  warnings: QAWarning[];
  arabicFont: string;
  totalCues: number;
  workCharacters?: WorkCharacter[];
  onRowClick: (cue: SubtitleCue, e: React.MouseEvent) => void;
  onToggleSelect: (id: number) => void;
  onUpdateCue: (id: number, changes: Partial<SubtitleCue>) => void;
  onJumpNext: (nextIndex: number, openEditor?: boolean) => void;
  onOpenAlternatives?: (cue: SubtitleCue, rect: DOMRect) => void;
}

function areRowPropsEqual(prev: SubtitleGridRowProps, next: SubtitleGridRowProps): boolean {
  return (
    prev.cue === next.cue &&
    prev.rowIndex === next.rowIndex &&
    prev.virtualStart === next.virtualStart &&
    prev.isActive === next.isActive &&
    prev.isSelected === next.isSelected &&
    prev.isTranslating === next.isTranslating &&
    prev.shouldStartEditing === next.shouldStartEditing &&
    prev.warnings === next.warnings &&
    prev.arabicFont === next.arabicFont &&
    prev.totalCues === next.totalCues &&
    prev.workCharacters === next.workCharacters &&
    prev.measureElement === next.measureElement &&
    prev.onRowClick === next.onRowClick &&
    prev.onToggleSelect === next.onToggleSelect &&
    prev.onUpdateCue === next.onUpdateCue &&
    prev.onJumpNext === next.onJumpNext &&
    prev.onOpenAlternatives === next.onOpenAlternatives
  );
}

const SubtitleGridRowInner: React.FC<SubtitleGridRowProps> = ({
  cue,
  rowIndex,
  virtualStart,
  measureElement,
  shouldStartEditing,
  onConsumeAutoEdit,
  isActive,
  isSelected,
  isTranslating,
  warnings,
  arabicFont,
  totalCues,
  workCharacters = EMPTY_CHARACTERS,
  onRowClick,
  onToggleSelect,
  onUpdateCue,
  onJumpNext,
  onOpenAlternatives,
}) => {
  const t = useI18nStore((s) => s.t);
  useI18nStore((s) => s.locale);
  const speakerMap = useProjectStore((s) => s.currentProject?.speaker_map);
  const mediaPath = useProjectStore((s) => s.currentProject?.media_path);
  const [isEditing, setIsEditing] = useState(false);
  const [localText, setLocalText] = useState(cue.translated_text);
  const [isEditingSource, setIsEditingSource] = useState(false);
  const [localSourceText, setLocalSourceText] = useState(cue.text);
  const [framePopoverOpen, setFramePopoverOpen] = useState(false);
  const [frameLoading, setFrameLoading] = useState(false);
  const [frameDataUrl, setFrameDataUrl] = useState<string | null>(null);
  const [frameError, setFrameError] = useState<string | null>(null);

  useEffect(() => {
    setLocalText(cue.translated_text);
  }, [cue.translated_text]);

  useEffect(() => {
    setLocalSourceText(cue.text);
  }, [cue.text]);

  useEffect(() => {
    setFramePopoverOpen(false);
    setFrameDataUrl(null);
    setFrameError(null);
  }, [cue.id, mediaPath]);

  const handleToggleFramePreview = async (e: React.MouseEvent) => {
    e.stopPropagation();
    if (!mediaPath) return;
    if (framePopoverOpen) {
      setFramePopoverOpen(false);
      return;
    }
    setFramePopoverOpen(true);
    if (frameDataUrl || frameLoading) return;
    setFrameLoading(true);
    setFrameError(null);
    try {
      const midMs = Math.round((cue.start_ms + cue.end_ms) / 2);
      const res = await api.previewVideoFrame(mediaPath, midMs, cue.id);
      setFrameDataUrl(`data:${res.mime_type || 'image/jpeg'};base64,${res.base64_jpeg}`);
    } catch {
      setFrameError(t('vlmFramePreviewFailed'));
    } finally {
      setFrameLoading(false);
    }
  };

  const rawSpeaker = cue.speaker?.trim() || '';
  const mappedSpeaker = rawSpeaker && speakerMap?.[rawSpeaker] ? speakerMap[rawSpeaker] : rawSpeaker;
  const speakerInWorkChars = Boolean(rawSpeaker && workCharacters.some((ch) => ch.source_name === rawSpeaker));

  useEffect(() => {
    if (shouldStartEditing && !isTranslating) {
      setIsEditing(true);
      onConsumeAutoEdit?.(cue.id);
    }
  }, [shouldStartEditing, isTranslating, cue.id, onConsumeAutoEdit]);

  const durationSec = Math.max(0.1, (cue.end_ms - cue.start_ms) / 1000);

  // Strip ASS override tags, HTML tags, Tashkeel diacritics, and invisible BiDi marks prior to calculating CPS metrics
  const cleanSource = (cue.text || '')
    .replace(/\{[^\}]+\}/g, '')
    .replace(/<[^>]+>/g, '')
    .trim();
  const cleanTarget = (cue.translated_text || '')
    .replace(/\{[^\}]+\}/g, '')
    .replace(/<[^>]+>/g, '')
    .replace(/[\u064B-\u065F\u0670\u200B-\u200F\u202A-\u202E\uFEFF]/g, '')
    .trim();
  const activeText = cleanTarget || cleanSource;
  const cps = Math.round((activeText.length / durationSec) * 10) / 10;
  const isCpsHigh = cps > 20;

  const hasError = warnings.some((w) => w.severity === 'error');
  const hasWarning = warnings.some((w) => w.severity === 'warning');
  const reviewStatus: CueReviewStatus = cue.review_status || 'draft';
  const isLocked = reviewStatus === 'locked';
  const isFlagged = reviewStatus === 'flagged';

  const handleCycleReviewStatus = (e: React.MouseEvent) => {
    e.stopPropagation();
    onUpdateCue(cue.id, { review_status: nextReviewStatus(reviewStatus) });
  };

  // Detect on-screen text attributes (Sign, Title, Top alignment, Pos)
  const isTopAligned = /\\an[789]/.test(cue.text) || /\\an[789]/.test(cue.raw_tags || '');
  const hasPos = /\\pos\(/.test(cue.text) || /\\pos\(/.test(cue.raw_tags || '');
  const isCustomStyle = cue.style && cue.style !== 'Default' && cue.style !== 'SubNova_Source';

  const commitEdit = () => {
    setIsEditing(false);
    if (localText !== cue.translated_text) {
      onUpdateCue(cue.id, { translated_text: localText });
    }
  };

  const commitSourceEdit = () => {
    setIsEditingSource(false);
    if (localSourceText !== cue.text) {
      onUpdateCue(cue.id, { text: localSourceText });
    }
  };

  useEffect(() => {
    if (!isEditing && !isEditingSource) return;
    const handleCommit = () => {
      if (isEditing) commitEdit();
      if (isEditingSource) commitSourceEdit();
    };
    window.addEventListener('subnova-commit-active-edit', handleCommit);
    return () => window.removeEventListener('subnova-commit-active-edit', handleCommit);
  }, [isEditing, isEditingSource, localText, localSourceText, cue.translated_text, cue.text]);

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Tab' && !e.ctrlKey && !e.altKey && !e.metaKey) {
      e.preventDefault();
      commitEdit();
      if (e.shiftKey) {
        if (rowIndex > 0) onJumpNext(rowIndex - 1, true);
      } else {
        if (rowIndex + 1 < totalCues) onJumpNext(rowIndex + 1, true);
      }
    } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      commitEdit();
      if (rowIndex + 1 < totalCues) {
        onJumpNext(rowIndex + 1, true);
      }
    } else if (e.altKey && e.key === 'ArrowDown') {
      e.preventDefault();
      commitEdit();
      if (rowIndex + 1 < totalCues) onJumpNext(rowIndex + 1, true);
    } else if (e.altKey && e.key === 'ArrowUp') {
      e.preventDefault();
      commitEdit();
      if (rowIndex > 0) onJumpNext(rowIndex - 1, true);
    } else if (e.key === 'Escape') {
      setLocalText(cue.translated_text);
      setIsEditing(false);
    }
  };

  const warningTooltip = warnings.map((w) => w.message).join('\n');

  return (
    <div
      ref={measureElement}
      data-index={rowIndex}
      onClick={(e) => onRowClick(cue, e)}
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: '100%',
        minHeight: '72px',
        transform: `translateY(${virtualStart}px)`,
        contain: 'layout style',
      }}
      className={`grid grid-cols-[44px_52px_115px_115px_64px_1fr_1fr_68px_142px] items-center px-3 py-2 border-b border-obsidian-border/60 text-xs cursor-pointer select-none ${
        framePopoverOpen ? 'z-30 ' : ''
      }${
        isTranslating
          ? 'bg-cyan-950/40 border-signal-cyan/60'
          : isActive
          ? 'bg-brand-primary/15 border-brand-primary/50'
          : isSelected
          ? 'bg-obsidian-hover'
          : isLocked
          ? 'bg-indigo-950/20 hover:bg-indigo-950/30'
          : isFlagged
          ? 'bg-amber-950/15 hover:bg-amber-950/25'
          : 'hover:bg-obsidian-card/70'
      }`}
    >
      {/* Select Checkbox */}
      <div className="flex items-center justify-center" onClick={(e) => e.stopPropagation()}>
        <input
          type="checkbox"
          checked={isSelected}
          onChange={() => onToggleSelect(cue.id)}
          className="rounded border-obsidian-border bg-obsidian-hover text-indigo-500 focus:ring-0 cursor-pointer"
        />
      </div>

      {/* ID */}
      <div className="text-center font-mono text-slate-400 font-medium">{cue.id}</div>

      {/* Start MS */}
      <div className="font-mono text-slate-300 flex items-center gap-1">
        <span className="text-[11px]">{formatTimestamp(cue.start_ms)}</span>
      </div>

      {/* End MS */}
      <div className="font-mono text-slate-300 flex items-center gap-1">
        <span className="text-[11px]">{formatTimestamp(cue.end_ms)}</span>
      </div>

      {/* Duration */}
      <div className="text-center font-mono text-slate-400 text-[11px]">{durationSec.toFixed(2)}s</div>

      {/* Source Text with Speaker Selector, Tags/Style Badges & Double-Click Edit */}
      <div
        className="pe-3 overflow-hidden text-slate-200 flex items-center gap-1.5"
        onDoubleClick={(e) => {
          e.stopPropagation();
          setIsEditingSource(true);
        }}
      >
        {workCharacters.length > 0 ? (
          <>
            <select
              value={speakerInWorkChars ? rawSpeaker : ''}
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => onUpdateCue(cue.id, { speaker: e.target.value || null })}
              title={t('rowAssignSpeakerTitle')}
              className={`text-[10px] px-1 py-0.5 rounded border outline-none shrink-0 max-w-[95px] cursor-pointer ${
                speakerInWorkChars
                  ? 'bg-brand-primary/15 border-brand-primary/40 text-brand-primary font-semibold'
                  : 'bg-obsidian-hover border-obsidian-border text-slate-400'
              }`}
            >
              <option value="">{t('rowSpeakerPlaceholder')}</option>
              {workCharacters.map((ch) => (
                <option key={ch.id} value={ch.source_name}>
                  {ch.arabic_name || ch.source_name}
                </option>
              ))}
            </select>
            {rawSpeaker && !speakerInWorkChars && (
              <span
                className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-full bg-indigo-500/15 border border-indigo-500/35 text-indigo-300 font-medium shrink-0 max-w-[110px] truncate"
                title={rawSpeaker !== mappedSpeaker ? `${mappedSpeaker} (${rawSpeaker})` : rawSpeaker}
              >
                <User className="w-2.5 h-2.5 shrink-0" />
                <span className="truncate">{mappedSpeaker}</span>
              </span>
            )}
          </>
        ) : (
          rawSpeaker && (
            <span
              className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-full bg-indigo-500/15 border border-indigo-500/35 text-indigo-300 font-medium shrink-0 max-w-[110px] truncate"
              title={rawSpeaker !== mappedSpeaker ? `${mappedSpeaker} (${rawSpeaker})` : rawSpeaker}
            >
              <User className="w-2.5 h-2.5 shrink-0" />
              <span className="truncate">{mappedSpeaker}</span>
            </span>
          )
        )}
        {isTopAligned && (
          <span className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.2 rounded bg-amber-950/80 text-amber-300 border border-amber-800/50 font-mono shrink-0" title="Top On-Screen Text">
            <Compass className="w-2.5 h-2.5" /> Top
          </span>
        )}
        {hasPos && (
          <span className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.2 rounded bg-cyan-950/80 text-cyan-300 border border-cyan-800/50 font-mono shrink-0" title="Screen Coordinates Position">
            <Move className="w-2.5 h-2.5" /> Pos
          </span>
        )}
        {isCustomStyle && (
          <span className="inline-flex items-center text-[10px] px-1.5 py-0.2 rounded bg-obsidian-hover text-slate-300 border border-obsidian-subtle shrink-0">
            {cue.style}
          </span>
        )}
        {isEditingSource ? (
          <input
            autoFocus
            type="text"
            value={localSourceText}
            onClick={(e) => e.stopPropagation()}
            onChange={(e) => setLocalSourceText(e.target.value)}
            onBlur={commitSourceEdit}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                commitSourceEdit();
              } else if (e.key === 'Escape') {
                setLocalSourceText(cue.text);
                setIsEditingSource(false);
              }
            }}
            className="w-full bg-obsidian-hover border border-brand-primary rounded px-2 py-0.5 text-xs text-slate-100 outline-none ltr-isolated"
          />
        ) : (
          <span className="font-sans block whitespace-pre-wrap break-words leading-snug ltr-isolated" title={t('rowEditSourceTitle')}>
            {cue.text}
          </span>
        )}
      </div>

      {/* Translated Text (Target RTL) with Live Translation Visibility */}
      <div
        className="ps-3 overflow-hidden text-right"
        dir="rtl"
        style={{ fontFamily: getArabicFontCssFamily(arabicFont) }}
        onClick={(e) => {
          e.stopPropagation();
          setIsEditing(true);
        }}
      >
        {isEditing ? (
          <textarea
            autoFocus
            rows={Math.max(2, Math.min(6, localText.split('\n').length))}
            value={localText}
            onChange={(e) => setLocalText(e.target.value)}
            onBlur={commitEdit}
            onKeyDown={handleKeyDown}
            className="w-full bg-obsidian-hover border border-brand-primary rounded px-2 py-1 text-sm text-emerald-300 outline-none font-arabic arabic-text leading-relaxed resize-y min-h-[48px]"
          />
        ) : isTranslating ? (
          <div className="flex items-center justify-end gap-1.5 text-signal-cyan font-medium">
            <Sparkles className="w-3.5 h-3.5" />
            <span className="text-xs">{t('rowLiveTranslating')}</span>
          </div>
        ) : (
          <span
            className={`block whitespace-pre-wrap break-words arabic-text text-[15px] leading-relaxed ${
              cue.translated_text.trim() ? 'text-emerald-300 font-medium' : 'text-slate-600 italic'
            }`}
          >
            {cue.translated_text.trim() || t('rowClickToTranslate')}
          </span>
        )}
      </div>

      {/* CPS Metric */}
      <div className="text-center font-mono">
        <span
          className={`inline-block px-1.5 py-0.5 rounded text-[10px] font-semibold ${
            isCpsHigh ? 'bg-rose-950/80 text-rose-400 border border-rose-800/60' : 'bg-slate-800/80 text-slate-300'
          }`}
        >
          {cps.toFixed(1)}
        </span>
      </div>

      {/* Review Status Toggle + QA Status / Live Badge */}
      <div className="flex items-center justify-center gap-1" title={warningTooltip || undefined}>
        <button
          type="button"
          onClick={handleCycleReviewStatus}
          title={`Review status: ${reviewStatus}`}
          aria-label={`Cycle review status (current: ${reviewStatus})`}
          className={`p-1 rounded border transition-colors shrink-0 ${
            reviewStatus === 'locked'
              ? 'bg-indigo-950/80 text-indigo-300 border-indigo-500/70'
              : reviewStatus === 'flagged'
              ? 'bg-amber-950/80 text-amber-300 border-amber-500/70'
              : reviewStatus === 'reviewed'
              ? 'bg-emerald-950/80 text-emerald-300 border-emerald-600/60'
              : 'bg-obsidian-canvas text-slate-500 border-obsidian-border hover:text-slate-300'
          }`}
        >
          {reviewStatus === 'locked' ? (
            <Lock className="w-3 h-3" />
          ) : reviewStatus === 'flagged' ? (
            <Flag className="w-3 h-3" />
          ) : reviewStatus === 'reviewed' ? (
            <CheckCircle2 className="w-3 h-3" />
          ) : (
            <Circle className="w-3 h-3" />
          )}
        </button>
        {mediaPath && (
          <div className="relative shrink-0" onClick={(e) => e.stopPropagation()}>
            <button
              type="button"
              onClick={handleToggleFramePreview}
              title={t('vlmFramePreviewBtn')}
              aria-label={t('vlmFramePreviewBtn')}
              aria-expanded={framePopoverOpen}
              className={`p-1 rounded border transition-colors shrink-0 ${
                framePopoverOpen
                  ? 'bg-indigo-950/80 text-indigo-300 border-indigo-500/70'
                  : 'border-obsidian-border bg-obsidian-canvas text-slate-400 hover:text-indigo-300 hover:border-indigo-500/50'
              }`}
            >
              <Camera className="w-3 h-3" />
            </button>
            {framePopoverOpen && (
              <div className="absolute top-full end-0 mt-1.5 z-40 w-60 rounded-lg bg-obsidian-elevated border border-obsidian-border shadow-2xl p-2 space-y-1.5">
                <div className="flex items-center justify-between gap-2 text-[10px] text-slate-300">
                  <span className="font-semibold truncate">{t('vlmFramePreviewTitle')}</span>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <span className="font-mono text-slate-400 tabular-nums ltr-isolated">
                      {formatTimestamp(Math.round((cue.start_ms + cue.end_ms) / 2))}
                    </span>
                    <button
                      type="button"
                      onClick={() => setFramePopoverOpen(false)}
                      aria-label={t('closeBtn')}
                      className="p-0.5 rounded text-slate-400 hover:text-white hover:bg-obsidian-hover"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </div>
                </div>
                {frameLoading ? (
                  <div className="h-28 rounded bg-obsidian-canvas border border-obsidian-border flex items-center justify-center text-indigo-400">
                    <Loader2 className="w-4 h-4 animate-spin" />
                  </div>
                ) : frameError ? (
                  <div className="p-2 rounded bg-rose-950/40 border border-rose-800/50 text-[10px] text-rose-300 text-center">
                    {frameError}
                  </div>
                ) : frameDataUrl ? (
                  <img
                    src={frameDataUrl}
                    alt={t('vlmFramePreviewTitle')}
                    className="w-full rounded border border-obsidian-border object-cover aspect-video bg-black"
                  />
                ) : null}
              </div>
            )}
          </div>
        )}
        {onOpenAlternatives && (
          <button
            type="button"
            disabled={isLocked || isTranslating}
            onClick={(e) => {
              e.stopPropagation();
              onOpenAlternatives(cue, e.currentTarget.getBoundingClientRect());
            }}
            title={isLocked ? t('rowAltLockedTitle') : t('rowAltTitle')}
            aria-label={isLocked ? t('rowAltLockedAria') : t('rowAltAria')}
            className="p-1 rounded border border-obsidian-border bg-obsidian-canvas text-cyan-400 hover:bg-cyan-950/70 hover:border-cyan-600/60 disabled:opacity-35 disabled:cursor-not-allowed transition-colors shrink-0"
          >
            <Sparkles className="w-3 h-3" />
          </button>
        )}
        {isTranslating ? (
          <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-indigo-900/90 text-indigo-200 border border-indigo-500/80 font-mono">
            <Sparkles className="w-2.5 h-2.5" /> Live
          </span>
        ) : hasError ? (
          <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-rose-950/70 text-rose-400 border border-rose-800/40">
            <AlertCircle className="w-3 h-3" /> {t('rowStatusError')}
          </span>
        ) : hasWarning ? (
          <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-amber-950/70 text-amber-300 border border-amber-800/40">
            <AlertTriangle className="w-3 h-3" /> {t('rowStatusWarning')}
          </span>
        ) : cue.translated_text.trim() ? (
          <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-emerald-950/70 text-emerald-400 border border-emerald-800/40">
            <Check className="w-3 h-3" /> {t('rowStatusClean')}
          </span>
        ) : (
          <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-slate-800/50 text-slate-400">
            <Info className="w-3 h-3" /> {t('rowStatusUntranslated')}
          </span>
        )}
      </div>
    </div>
  );
};

export const SubtitleGridRow = React.memo(SubtitleGridRowInner, areRowPropsEqual);
SubtitleGridRow.displayName = 'SubtitleGridRow';
