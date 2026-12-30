import React, { useState, useEffect } from 'react';
import { SubtitleCue, QAWarning, WorkCharacter, CueReviewStatus } from '../../core/types';
import { getArabicFontCssFamily } from '../../core/arabicFonts';
import { TextDirection } from '../../core/languages';
import { formatCompactCueActorBadge } from '../../core/speakerLabels';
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
  sourceDir?: TextDirection;
  targetDir?: TextDirection;
  sourceUsesArabicFont?: boolean;
  targetUsesArabicFont?: boolean;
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
    prev.sourceDir === next.sourceDir &&
    prev.targetDir === next.targetDir &&
    prev.sourceUsesArabicFont === next.sourceUsesArabicFont &&
    prev.targetUsesArabicFont === next.targetUsesArabicFont &&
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
  sourceDir = 'ltr',
  targetDir = 'rtl',
  sourceUsesArabicFont = false,
  targetUsesArabicFont = true,
  totalCues,
  workCharacters = EMPTY_CHARACTERS,
  onRowClick,
  onToggleSelect,
  onUpdateCue,
  onJumpNext,
  onOpenAlternatives,
}) => {
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);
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
  const compactActorBadge = formatCompactCueActorBadge(cue, locale);

  useEffect(() => {
    if (shouldStartEditing && !isTranslating) {
      setIsEditing(true);
      onConsumeAutoEdit?.(cue.id);
    }
  }, [shouldStartEditing, isTranslating, cue.id, onConsumeAutoEdit]);

  const rawDurationSec = Math.max(0, (cue.end_ms - cue.start_ms) / 1000);
  const cpsDurationSec = Math.max(0.1, rawDurationSec);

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
  const cps = Math.round((activeText.length / cpsDurationSec) * 10) / 10;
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

  const cpsBadge = (
    <span
      dir="ltr"
      className={`inline-block px-1.5 py-0.5 rounded-badge text-[10px] font-mono tabular-nums ltr-isolated font-semibold ${
        isCpsHigh
          ? 'bg-status-danger/15 text-status-danger border border-status-danger/50'
          : 'bg-studio-hover text-studio-secondary border border-studio-border-subtle'
      }`}
    >
      {cps.toFixed(1)}
    </span>
  );

  const reviewStatusLabel =
    reviewStatus === 'locked'
      ? t('statusLocked')
      : reviewStatus === 'flagged'
        ? t('statusFlagged')
        : reviewStatus === 'reviewed'
          ? t('statusReviewed')
          : t('statusDraft');

  const reviewAndStatusControls = (
    <div className="flex items-center justify-center gap-1 flex-wrap" title={warningTooltip || undefined}>
      <button
        type="button"
        onClick={handleCycleReviewStatus}
        title={t('rowCycleStatusTitle', { status: reviewStatusLabel })}
        aria-label={t('rowCycleStatusAria', { status: reviewStatusLabel })}
        className={`p-1 rounded-badge border transition-colors shrink-0 ${
          reviewStatus === 'locked'
            ? 'bg-accent-soft text-accent-primary border-accent-primary/60'
            : reviewStatus === 'flagged'
            ? 'bg-status-warning/15 text-status-warning border-status-warning/60'
            : reviewStatus === 'reviewed'
            ? 'bg-status-success/15 text-status-success border-status-success/60'
            : 'bg-studio-canvas text-studio-secondary border-studio-border hover:text-studio-primary'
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
            className={`p-1 rounded-badge border transition-colors shrink-0 ${
              framePopoverOpen
                ? 'bg-accent-soft text-accent-primary border-accent-primary/60'
                : 'border-studio-border bg-studio-canvas text-studio-secondary hover:text-accent-primary hover:border-accent-primary/50'
            }`}
          >
            <Camera className="w-3 h-3" />
          </button>
          {framePopoverOpen && (
            <div className="absolute top-full end-0 mt-1.5 z-40 w-60 max-w-[calc(100vw-2rem)] rounded-panel bg-studio-elevated border border-studio-border shadow-2xl p-2 space-y-1.5">
              <div className="flex items-center justify-between gap-2 text-[10px] text-studio-primary">
                <span className="font-semibold truncate">{t('vlmFramePreviewTitle')}</span>
                <div className="flex items-center gap-1.5 shrink-0">
                  <span dir="ltr" className="font-mono text-studio-secondary tabular-nums ltr-isolated">
                    {formatTimestamp(Math.round((cue.start_ms + cue.end_ms) / 2))}
                  </span>
                  <button
                    type="button"
                    onClick={() => setFramePopoverOpen(false)}
                    aria-label={t('closeBtn')}
                    className="p-0.5 rounded-badge text-studio-secondary hover:text-studio-primary hover:bg-studio-hover"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              </div>
              {frameLoading ? (
                <div className="h-28 rounded-control bg-studio-canvas border border-studio-border-subtle flex items-center justify-center text-accent-primary">
                  <Loader2 className="w-4 h-4 animate-spin" />
                </div>
              ) : frameError ? (
                <div className="p-2 rounded-control bg-status-danger/15 border border-status-danger/40 text-[10px] text-status-danger text-center">
                  {frameError}
                </div>
              ) : frameDataUrl ? (
                <img
                  src={frameDataUrl}
                  alt={t('vlmFramePreviewTitle')}
                  className="w-full rounded-control border border-studio-border-subtle object-cover aspect-video bg-black"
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
          className="p-1 rounded-badge border border-studio-border bg-studio-canvas text-accent-primary hover:bg-accent-soft hover:border-accent-primary/60 disabled:opacity-35 disabled:cursor-not-allowed transition-colors shrink-0"
        >
          <Sparkles className="w-3 h-3" />
        </button>
      )}
      {isTranslating ? (
        <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-status-warning/15 text-status-warning border border-status-warning/50 font-medium">
          <Sparkles className="w-2.5 h-2.5" /> {t('rowStatusLive')}
        </span>
      ) : hasError ? (
        <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-status-danger/15 text-status-danger border border-status-danger/40">
          <AlertCircle className="w-3 h-3" /> {t('rowStatusError')}
        </span>
      ) : hasWarning ? (
        <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-status-warning/15 text-status-warning border border-status-warning/40">
          <AlertTriangle className="w-3 h-3" /> {t('rowStatusWarning')}
        </span>
      ) : cue.translated_text.trim() ? (
        <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-status-success/15 text-status-success border border-status-success/40">
          <Check className="w-3 h-3" /> {t('rowStatusClean')}
        </span>
      ) : (
        <span className="flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-studio-hover text-studio-secondary border border-studio-border-subtle">
          <Info className="w-3 h-3" /> {t('rowStatusUntranslated')}
        </span>
      )}
    </div>
  );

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
      className={`flex flex-col gap-2 md:grid md:grid-cols-[44px_52px_115px_115px_64px_1fr_1fr_68px_142px] md:items-center md:gap-0 px-3 py-2.5 md:py-2 border-b border-studio-border-subtle border-s-2 text-xs cursor-pointer select-none transition-colors ${
        framePopoverOpen ? 'z-30 ' : ''
      }${
        isTranslating
          ? 'border-s-status-warning bg-status-warning/10'
          : isActive
          ? 'border-s-accent-primary bg-studio-elevated'
          : isSelected
          ? 'border-s-accent-primary/60 bg-studio-hover/70'
          : isLocked
          ? 'border-s-transparent bg-accent-primary/15 hover:bg-accent-primary/20'
          : isFlagged
          ? 'border-s-transparent bg-status-warning/5 hover:bg-status-warning/10'
          : 'border-s-transparent hover:bg-studio-hover/60'
      }`}
    >
      {/* Mobile Compact Meta Bar (< md) */}
      <div className="flex md:hidden items-center justify-between gap-2 flex-wrap">
        <div className="flex items-center gap-2 min-w-0 flex-wrap">
          <label
            className="inline-flex items-center justify-center min-w-[28px] min-h-[28px] -ms-1 cursor-pointer"
            onClick={(e) => e.stopPropagation()}
          >
            <input
              type="checkbox"
              aria-label={t('gridSelectCueAria', { id: cue.id })}
              checked={isSelected}
              onChange={() => onToggleSelect(cue.id)}
              className="w-4 h-4 rounded-badge border-studio-border bg-studio-hover accent-accent-primary focus:ring-0 cursor-pointer"
            />
          </label>
          <span dir="ltr" className="font-mono tabular-nums ltr-isolated text-studio-secondary font-medium">
            #{cue.id}
          </span>
          <span
            dir="ltr"
            className="font-mono tabular-nums ltr-isolated text-[11px] text-studio-secondary"
          >
            {formatTimestamp(cue.start_ms)} {'-->'} {formatTimestamp(cue.end_ms)}
          </span>
          <span
            dir="ltr"
            className="font-mono tabular-nums ltr-isolated text-[10px] text-studio-muted"
          >
            {rawDurationSec.toFixed(2)}s
          </span>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          {cpsBadge}
          {reviewAndStatusControls}
        </div>
      </div>

      {/* Desktop Select Checkbox (>= md) */}
      <div className="hidden md:flex items-center justify-center" onClick={(e) => e.stopPropagation()}>
        <input
          type="checkbox"
          aria-label={`Select cue ${cue.id}`}
          checked={isSelected}
          onChange={() => onToggleSelect(cue.id)}
          className="rounded-badge border-studio-border bg-studio-hover accent-accent-primary focus:ring-0 cursor-pointer"
        />
      </div>

      {/* Desktop ID (>= md) */}
      <div dir="ltr" className="hidden md:block text-center font-mono tabular-nums ltr-isolated text-studio-secondary font-medium">
        {cue.id}
      </div>

      {/* Desktop Start MS (>= md) */}
      <div dir="ltr" className="hidden md:flex font-mono tabular-nums ltr-isolated text-studio-primary/90 items-center gap-1">
        <span className="text-[11px]">{formatTimestamp(cue.start_ms)}</span>
      </div>

      {/* Desktop End MS (>= md) */}
      <div dir="ltr" className="hidden md:flex font-mono tabular-nums ltr-isolated text-studio-primary/90 items-center gap-1">
        <span className="text-[11px]">{formatTimestamp(cue.end_ms)}</span>
      </div>

      {/* Desktop Duration (>= md) */}
      <div dir="ltr" className="hidden md:block text-center font-mono tabular-nums ltr-isolated text-studio-secondary text-[11px]">
        {rawDurationSec.toFixed(2)}s
      </div>

      {/* Source Text with Speaker Selector, Tags/Style Badges & Double-Click Edit */}
      <div
        className="min-w-0 md:pe-3 overflow-hidden text-studio-primary/90 flex items-center gap-1.5 flex-wrap"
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
              className={`text-[10px] px-1 py-0.5 rounded-badge border outline-none shrink-0 max-w-[95px] cursor-pointer ${
                speakerInWorkChars
                  ? 'bg-accent-soft border-accent-primary/40 text-accent-primary font-semibold'
                  : 'bg-studio-hover border-studio-border text-studio-secondary'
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
                className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-accent-soft border border-accent-primary/35 text-accent-primary font-medium shrink-0 max-w-[110px] truncate"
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
              className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge bg-accent-soft border border-accent-primary/35 text-accent-primary font-medium shrink-0 max-w-[110px] truncate"
              title={rawSpeaker !== mappedSpeaker ? `${mappedSpeaker} (${rawSpeaker})` : rawSpeaker}
            >
              <User className="w-2.5 h-2.5 shrink-0" />
              <span className="truncate">{mappedSpeaker}</span>
            </span>
          )
        )}
        {compactActorBadge && (
          <span
            title={compactActorBadge.tooltip}
            className="inline-flex items-center text-[10px] px-1.5 py-0.5 rounded-badge bg-studio-hover/80 border border-studio-border-subtle text-studio-secondary shrink-0 max-w-[130px] min-w-0 truncate"
          >
            <span className="truncate">{compactActorBadge.text}</span>
          </span>
        )}
        {isTopAligned && (
          <span
            className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.5 rounded-badge bg-status-warning/15 text-status-warning border border-status-warning/40 font-medium shrink-0"
            title={t('rowTopSignTitle')}
          >
            <Compass className="w-2.5 h-2.5" /> {t('rowTopSignBadge')}
          </span>
        )}
        {hasPos && (
          <span
            className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.5 rounded-badge bg-accent-soft text-accent-primary border border-accent-primary/40 font-medium shrink-0"
            title={t('rowPosTitle')}
          >
            <Move className="w-2.5 h-2.5" /> {t('rowPosBadge')}
          </span>
        )}
        {isCustomStyle && (
          <span className="inline-flex items-center text-[10px] px-1.5 py-0.5 rounded-badge bg-studio-hover text-studio-secondary border border-studio-border shrink-0">
            {cue.style}
          </span>
        )}
        {isEditingSource ? (
          <input
            autoFocus
            type="text"
            dir={sourceDir}
            style={sourceUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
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
            className={`w-full bg-studio-hover border border-accent-primary rounded-control px-2 py-0.5 text-xs text-studio-primary outline-none text-start ${
              sourceUsesArabicFont ? 'font-arabic arabic-text' : sourceDir === 'ltr' ? 'font-sans ltr-isolated' : 'font-sans'
            }`}
          />
        ) : (
          <span
            dir={sourceDir}
            style={sourceUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
            className={`block whitespace-pre-wrap break-words leading-snug flex-1 min-w-[140px] text-start ${
              sourceUsesArabicFont ? 'arabic-text text-[13px] leading-[1.55]' : sourceDir === 'ltr' ? 'font-sans ltr-isolated' : 'font-sans'
            }`}
            title={t('rowEditSourceTitle')}
          >
            {cue.text}
          </span>
        )}
      </div>

      {/* Translated Text (Dynamic Target Direction & Font) with Live Translation Visibility */}
      <div
        className="min-w-0 md:border-s md:border-studio-border-subtle md:ps-3 overflow-hidden text-start"
        dir={targetDir}
        style={targetUsesArabicFont ? { fontFamily: getArabicFontCssFamily(arabicFont) } : undefined}
        onClick={(e) => {
          e.stopPropagation();
          setIsEditing(true);
        }}
      >
        {isEditing ? (
          <textarea
            autoFocus
            dir={targetDir}
            rows={Math.max(2, Math.min(6, localText.split('\n').length))}
            value={localText}
            onChange={(e) => setLocalText(e.target.value)}
            onBlur={commitEdit}
            onKeyDown={handleKeyDown}
            className={`w-full bg-studio-hover border border-accent-primary rounded-control px-2 py-1 text-[14px] leading-[1.6] text-studio-primary outline-none resize-y min-h-[48px] text-start ${
              targetUsesArabicFont ? 'font-arabic arabic-text' : 'font-sans'
            }`}
          />
        ) : isTranslating ? (
          <div className="flex items-center justify-start gap-1.5 text-status-warning font-medium">
            <Sparkles className="w-3.5 h-3.5" />
            <span className="text-xs">{t('rowLiveTranslating')}</span>
          </div>
        ) : (
          <span
            dir={targetDir}
            className={`block whitespace-pre-wrap break-words text-[14px] leading-[1.6] text-start ${
              targetUsesArabicFont ? 'arabic-text' : 'font-sans'
            } ${
              cue.translated_text.trim() ? 'text-studio-primary font-medium' : 'text-studio-secondary italic'
            }`}
          >
            {cue.translated_text.trim() || t('rowClickToTranslate')}
          </span>
        )}
      </div>

      {/* Desktop CPS Metric (>= md) */}
      <div className="hidden md:block text-center font-mono">
        {cpsBadge}
      </div>

      {/* Desktop Review Status Toggle + QA Status / Live Badge (>= md) */}
      <div className="hidden md:flex items-center justify-center">
        {reviewAndStatusControls}
      </div>
    </div>
  );
};

export const SubtitleGridRow = React.memo(SubtitleGridRowInner, areRowPropsEqual);
SubtitleGridRow.displayName = 'SubtitleGridRow';
