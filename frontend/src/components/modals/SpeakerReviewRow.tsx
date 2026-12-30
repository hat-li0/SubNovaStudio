import React from 'react';
import { AlertTriangle, ArrowRight, Lock } from 'lucide-react';
import { CharacterCard, GenderLabel, SubtitleCue } from '../../core/types';
import { TextDirection } from '../../core/languages';
import { formatGenderShort } from '../../core/speakerLabels';
import { useI18nStore } from '../../store/i18nStore';

export interface CueLabelDraft {
  classified_speaker: string;
  speaker_gender: GenderLabel;
  addressee: string;
  addressee_gender: GenderLabel;
}

export interface SpeakerReviewRowProps {
  cue: SubtitleCue;
  draft?: CueLabelDraft;
  rowIndex: number;
  virtualStart: number;
  isSelected: boolean;
  isFocused: boolean;
  confidenceThreshold: number;
  bibleConflict: { expectedGender: 'male' | 'female'; card: CharacterCard } | null;
  datalistId: string;
  sourceDir?: TextDirection;
  onToggleSelect: (cueId: number, rowIndex: number, shiftKey: boolean) => void;
  onFocusRow: (rowIndex: number) => void;
  onChangeDraft: (cueId: number, next: CueLabelDraft) => void;
}

const GENDER_OPTIONS: GenderLabel[] = ['male', 'female', 'plural', 'unknown'];

function stripSubtitleMarkup(text: string): string {
  return (text || '')
    .replace(/\{[^}]+\}/g, '')
    .replace(/\\N|\\n/g, ' ')
    .replace(/<[^>]+>/g, '')
    .trim();
}

function getEffectiveDraft(cue: SubtitleCue, draft?: CueLabelDraft): CueLabelDraft {
  if (draft) return draft;
  return {
    classified_speaker: cue.classified_speaker ?? '',
    speaker_gender: cue.speaker_gender ?? 'unknown',
    addressee: cue.addressee ?? '',
    addressee_gender: cue.addressee_gender ?? 'unknown',
  };
}

const SpeakerReviewRowInner: React.FC<SpeakerReviewRowProps> = ({
  cue,
  draft,
  rowIndex,
  virtualStart,
  isSelected,
  isFocused,
  confidenceThreshold,
  bibleConflict,
  datalistId,
  sourceDir = 'ltr',
  onToggleSelect,
  onFocusRow,
  onChangeDraft,
}) => {
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);

  const isLocked = cue.review_status === 'locked';
  const current = getEffectiveDraft(cue, draft);
  const isDirty = Boolean(draft);
  const cleanSource = stripSubtitleMarkup(cue.text);

  const genderAriaLabels: Record<GenderLabel, string> = {
    male: t('speakerGenderMale'),
    female: t('speakerGenderFemale'),
    plural: t('speakerGenderPlural'),
    unknown: t('speakerGenderUnknown'),
  };

  const renderGenderToggle = (
    field: 'speaker_gender' | 'addressee_gender',
    value: GenderLabel,
    groupLabel: string
  ) => (
    <div
      role="group"
      aria-label={groupLabel}
      className="inline-flex items-center rounded-control border border-studio-border bg-studio-canvas overflow-hidden shrink-0"
    >
      {GENDER_OPTIONS.map((opt) => {
        const active = value === opt;
        let activeCls = 'bg-studio-hover text-studio-primary font-semibold';
        if (active) {
          if (opt === 'male') {
            activeCls = 'bg-accent-soft text-accent-primary font-semibold';
          } else if (opt === 'female') {
            activeCls = 'bg-accent-indigo-soft text-accent-indigo font-semibold';
          } else if (opt === 'plural') {
            activeCls = 'bg-status-success/15 text-status-success font-semibold';
          } else {
            activeCls = 'bg-studio-hover text-studio-secondary font-semibold';
          }
        }
        return (
          <button
            key={opt}
            type="button"
            disabled={isLocked}
            aria-label={`${groupLabel}: ${genderAriaLabels[opt]}`}
            aria-pressed={active}
            title={isLocked ? t('speakerLockedTooltip') : genderAriaLabels[opt]}
            onClick={(e) => {
              e.stopPropagation();
              if (isLocked) return;
              onChangeDraft(cue.id, { ...current, [field]: opt });
            }}
            className={`w-[27px] h-[26px] flex items-center justify-center text-[11px] transition-colors border-e last:border-e-0 border-studio-border-subtle disabled:opacity-45 disabled:cursor-not-allowed ${
              active ? activeCls : 'text-studio-muted hover:text-studio-primary hover:bg-studio-hover/60'
            }`}
          >
            {formatGenderShort(opt, locale)}
          </button>
        );
      })}
    </div>
  );

  const renderSourceBadge = () => {
    const effectiveSource = isDirty ? 'manual' : cue.label_source;
    const confidence = cue.label_confidence;
    const isLowConf =
      !isDirty &&
      effectiveSource === 'ai_prepass' &&
      typeof confidence === 'number' &&
      confidence < confidenceThreshold;

    let badge: React.ReactNode = (
      <span className="text-[10px] text-studio-muted px-1.5 py-0.5 rounded-badge bg-studio-canvas border border-studio-border-subtle">
        —
      </span>
    );

    if (effectiveSource === 'manual') {
      badge = (
        <span className="text-[10px] px-1.5 py-0.5 rounded-badge bg-accent-indigo-soft text-accent-indigo border border-accent-indigo/35 font-medium truncate">
          {t('speakerSourceManual')}
        </span>
      );
    } else if (effectiveSource === 'ai_prepass') {
      const pct = typeof confidence === 'number' ? `${Math.round(confidence * 100)}%` : '';
      badge = (
        <span
          className={`inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded-badge border font-medium truncate ${
            isLowConf
              ? 'bg-status-warning/15 text-status-warning border-status-warning/40'
              : 'bg-accent-soft text-accent-primary border-accent-primary/35'
          }`}
        >
          <span>{t('speakerSourceAi')}</span>
          {pct && (
            <span dir="ltr" className="font-mono tabular-nums ltr-isolated">
              {pct}
            </span>
          )}
        </span>
      );
    } else if (effectiveSource === 'heuristic') {
      badge = (
        <span className="text-[10px] px-1.5 py-0.5 rounded-badge bg-status-success/12 text-status-success border border-status-success/35 font-medium truncate">
          {t('speakerSourceHeuristic')}
        </span>
      );
    } else if (effectiveSource === 'ass_name') {
      badge = (
        <span className="text-[10px] px-1.5 py-0.5 rounded-badge bg-studio-hover text-studio-secondary border border-studio-border font-mono">
          {t('speakerSourceAss')}
        </span>
      );
    } else if (effectiveSource === 'diarization') {
      badge = (
        <span className="text-[10px] px-1.5 py-0.5 rounded-badge bg-studio-hover text-accent-primary border border-accent-primary/30 font-medium">
          {t('speakerSourceDiarization')}
        </span>
      );
    }

    const conflictGenderLabel = bibleConflict
      ? bibleConflict.expectedGender === 'male'
        ? t('speakerGenderMale')
        : t('speakerGenderFemale')
      : '';

    return (
      <div className="flex items-center justify-end gap-1 min-w-0">
        {bibleConflict && (
          <span
            title={t('speakerBibleConflictTooltip', {
              name: bibleConflict.card.arabic_name || bibleConflict.card.name,
              gender: conflictGenderLabel,
            })}
            className="inline-flex items-center justify-center p-1 rounded-badge bg-status-warning/15 text-status-warning border border-status-warning/45 shrink-0"
          >
            <AlertTriangle className="w-3 h-3" />
          </span>
        )}
        {badge}
      </div>
    );
  };

  return (
    <div
      data-index={rowIndex}
      onClick={() => onFocusRow(rowIndex)}
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: '100%',
        height: '46px',
        transform: `translateY(${virtualStart}px)`,
        contain: 'layout style',
      }}
      className={`grid grid-cols-[34px_50px_minmax(170px,1.35fr)_minmax(132px,0.95fr)_116px_22px_minmax(132px,0.95fr)_116px_96px] items-center gap-2 px-3 border-b border-studio-border-subtle border-s-2 text-xs transition-colors ${
        isFocused
          ? 'border-s-accent-primary bg-studio-elevated/90'
          : isSelected
            ? 'border-s-accent-primary/60 bg-accent-primary/15'
            : isLocked
              ? 'border-s-transparent bg-studio-canvas/60 opacity-80'
              : bibleConflict
                ? 'border-s-status-warning/70 bg-status-warning/5 hover:bg-status-warning/10'
                : 'border-s-transparent hover:bg-studio-hover/50'
      }`}
    >
      {/* Checkbox or Lock Icon */}
      <div className="flex items-center justify-center">
        {isLocked ? (
          <span
            title={t('speakerLockedTooltip')}
            aria-label={t('speakerLockedTooltip')}
            className="inline-flex items-center justify-center w-5 h-5 rounded-badge bg-accent-soft text-accent-primary border border-accent-primary/35 cursor-not-allowed"
          >
            <Lock className="w-3 h-3" />
          </span>
        ) : (
          <input
            type="checkbox"
            checked={isSelected}
            aria-label={t('gridSelectCueAria', { id: cue.id })}
            onClick={(e) => {
              e.stopPropagation();
              onToggleSelect(cue.id, rowIndex, e.shiftKey);
            }}
            onChange={() => {}}
            className="w-3.5 h-3.5 rounded-badge border-studio-border bg-studio-canvas accent-accent-primary cursor-pointer"
          />
        )}
      </div>

      {/* Cue ID */}
      <div
        dir="ltr"
        className="text-center font-mono text-[11px] tabular-nums ltr-isolated text-studio-secondary font-medium"
      >
        #{cue.id}
      </div>

      {/* Truncated Source Text */}
      <div className="min-w-0 flex items-center gap-1.5">
        <span
          dir={sourceDir}
          title={cleanSource}
          className={`truncate text-studio-primary/90 text-xs block min-w-0 text-start ${
            sourceDir === 'ltr' ? 'ltr-isolated' : 'arabic-text'
          }`}
        >
          {cleanSource || cue.text}
        </span>
      </div>

      {/* Speaker Input */}
      <div className="min-w-0">
        <input
          type="text"
          list={datalistId}
          disabled={isLocked}
          value={current.classified_speaker}
          placeholder={cue.speaker?.trim() || t('speakerInputPlaceholder')}
          title={isLocked ? t('speakerLockedTooltip') : current.classified_speaker || cue.speaker || undefined}
          onClick={(e) => e.stopPropagation()}
          onFocus={() => onFocusRow(rowIndex)}
          onChange={(e) =>
            onChangeDraft(cue.id, { ...current, classified_speaker: e.target.value })
          }
          className="w-full h-[26px] px-2 rounded-control bg-studio-canvas border border-studio-border focus:border-accent-primary text-xs text-studio-primary placeholder:text-studio-muted outline-none disabled:opacity-45 disabled:cursor-not-allowed text-start"
        />
      </div>

      {/* Speaker Gender 4-way Toggle */}
      <div className="flex items-center justify-center">
        {renderGenderToggle('speaker_gender', current.speaker_gender, t('speakerColSpeakerGender'))}
      </div>

      {/* RTL-Mirrored Direction Arrow */}
      <div className="flex items-center justify-center text-studio-muted">
        <ArrowRight className="w-3.5 h-3.5 rtl:rotate-180" aria-hidden="true" />
      </div>

      {/* Addressee Input */}
      <div className="min-w-0">
        <input
          type="text"
          list={datalistId}
          disabled={isLocked}
          value={current.addressee}
          placeholder={t('speakerAddresseePlaceholder')}
          title={isLocked ? t('speakerLockedTooltip') : current.addressee || undefined}
          onClick={(e) => e.stopPropagation()}
          onFocus={() => onFocusRow(rowIndex)}
          onChange={(e) =>
            onChangeDraft(cue.id, { ...current, addressee: e.target.value })
          }
          className="w-full h-[26px] px-2 rounded-control bg-studio-canvas border border-studio-border focus:border-accent-primary text-xs text-studio-primary placeholder:text-studio-muted outline-none disabled:opacity-45 disabled:cursor-not-allowed text-start"
        />
      </div>

      {/* Addressee Gender 4-way Toggle */}
      <div className="flex items-center justify-center">
        {renderGenderToggle('addressee_gender', current.addressee_gender, t('speakerColAddresseeGender'))}
      </div>

      {/* Source / Confidence + Conflict Badge */}
      <div className="min-w-0">{renderSourceBadge()}</div>
    </div>
  );
};

export const SpeakerReviewRow = React.memo(SpeakerReviewRowInner);
SpeakerReviewRow.displayName = 'SpeakerReviewRow';
