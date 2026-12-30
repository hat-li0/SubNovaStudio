import { CharacterCard, GenderLabel, LabelSource, SubtitleCue } from './types';
import type { Locale } from './locales';

export const DEFAULT_CLASSIFY_CONFIDENCE_THRESHOLD = 0.65;

export function hasAnyClassificationMetadata(cue: SubtitleCue): boolean {
  return Boolean(
    cue.classified_speaker?.trim() ||
      cue.speaker_gender ||
      cue.addressee?.trim() ||
      cue.addressee_gender ||
      cue.label_source
  );
}

export function isCueLabeled(cue: SubtitleCue): boolean {
  const hasSpeaker = Boolean(cue.classified_speaker?.trim());
  const hasConcreteSpeakerGender = Boolean(
    cue.speaker_gender && cue.speaker_gender !== 'unknown'
  );
  const hasAddressee = Boolean(cue.addressee?.trim());
  const hasConcreteAddresseeGender = Boolean(
    cue.addressee_gender && cue.addressee_gender !== 'unknown'
  );
  return hasSpeaker || hasConcreteSpeakerGender || hasAddressee || hasConcreteAddresseeGender;
}

export function normalizeCharacterLookupKey(value: string | null | undefined): string {
  return (value || '').trim().toLowerCase();
}

export function buildBibleGenderLookup(
  characters: CharacterCard[]
): Map<string, { gender: 'male' | 'female'; card: CharacterCard }> {
  const map = new Map<string, { gender: 'male' | 'female'; card: CharacterCard }>();
  for (const card of characters) {
    const g = (card.gender || '').trim().toLowerCase();
    if (g !== 'male' && g !== 'female') continue;
    const keys = [card.name, card.arabic_name, ...(card.aliases || [])];
    for (const rawKey of keys) {
      const k = normalizeCharacterLookupKey(rawKey);
      if (k && !map.has(k)) {
        map.set(k, { gender: g, card });
      }
    }
  }
  return map;
}

export function getCueBibleConflict(
  cue: Pick<SubtitleCue, 'classified_speaker' | 'speaker_gender'>,
  bibleLookup: Map<string, { gender: 'male' | 'female'; card: CharacterCard }>
): { expectedGender: 'male' | 'female'; card: CharacterCard } | null {
  if (bibleLookup.size === 0) return null;
  const speakerKey = normalizeCharacterLookupKey(cue.classified_speaker);
  if (!speakerKey) return null;
  const entry = bibleLookup.get(speakerKey);
  if (!entry) return null;
  const cueGender = cue.speaker_gender;
  if (cueGender && cueGender !== 'unknown' && cueGender !== entry.gender) {
    return { expectedGender: entry.gender, card: entry.card };
  }
  return null;
}

export function isCueNeedsReview(
  cue: SubtitleCue,
  bibleLookup: Map<string, { gender: 'male' | 'female'; card: CharacterCard }>,
  confidenceThreshold = DEFAULT_CLASSIFY_CONFIDENCE_THRESHOLD
): boolean {
  if (getCueBibleConflict(cue, bibleLookup)) return true;
  const hasSpeaker = Boolean(
    cue.classified_speaker?.trim() ||
      (cue.label_source === 'heuristic' && cue.speaker?.trim())
  );
  const hasAddressee = Boolean(cue.addressee?.trim());
  const hasConcreteGender = Boolean(cue.speaker_gender && cue.speaker_gender !== 'unknown');
  const hasConcreteAddresseeGender = Boolean(
    cue.addressee_gender && cue.addressee_gender !== 'unknown'
  );
  if (
    cue.label_source === 'heuristic' &&
    (hasConcreteGender || hasConcreteAddresseeGender || hasSpeaker || hasAddressee)
  ) {
    return false;
  }
  if (!hasSpeaker || !hasConcreteGender) return true;
  if (
    cue.label_source === 'ai_prepass' &&
    typeof cue.label_confidence === 'number' &&
    cue.label_confidence < confidenceThreshold
  ) {
    return true;
  }
  return false;
}

export interface CueLabelStats {
  total: number;
  labeled: number;
  assigned: number;
  unknown: number;
  conflicts: number;
  locked: number;
  anyMetadata: boolean;
}

export function computeCueLabelStats(
  cues: SubtitleCue[],
  bibleLookup: Map<string, { gender: 'male' | 'female'; card: CharacterCard }> = new Map(),
  confidenceThreshold = DEFAULT_CLASSIFY_CONFIDENCE_THRESHOLD
): CueLabelStats {
  let labeled = 0;
  let assigned = 0;
  let unknown = 0;
  let conflicts = 0;
  let locked = 0;
  let anyMetadata = false;

  for (const cue of cues) {
    if (cue.review_status === 'locked') locked++;
    if (!anyMetadata && hasAnyClassificationMetadata(cue)) {
      anyMetadata = true;
    }
    const isLbl = isCueLabeled(cue);
    if (isLbl) labeled++;
    const hasConflict = Boolean(getCueBibleConflict(cue, bibleLookup));
    if (hasConflict) conflicts++;
    const needsReview = isCueNeedsReview(cue, bibleLookup, confidenceThreshold);
    if (needsReview) {
      unknown++;
    } else {
      assigned++;
    }
  }

  return {
    total: cues.length,
    labeled,
    assigned,
    unknown,
    conflicts,
    locked,
    anyMetadata,
  };
}

export function formatGenderShort(
  gender: GenderLabel | null | undefined,
  locale: Locale
): string {
  if (locale === 'ar') {
    switch (gender) {
      case 'male':
        return 'ذ';
      case 'female':
        return 'أ';
      case 'plural':
        return 'ج';
      default:
        return '؟';
    }
  }
  switch (gender) {
    case 'male':
      return 'M';
    case 'female':
      return 'F';
    case 'plural':
      return 'Pl';
    default:
      return '?';
  }
}

export function formatLabelSource(
  source: LabelSource | null | undefined,
  locale: Locale
): string {
  if (!source) return '';
  if (locale === 'ar') {
    switch (source) {
      case 'heuristic':
        return 'استنتاج تلقائي';
      case 'ass_name':
        return 'ملف الترجمة';
      case 'diarization':
        return 'تمييز صوتي';
      case 'ai_prepass':
        return 'تصنيف الذكاء';
      case 'manual':
        return 'يدوي';
    }
  }
  switch (source) {
    case 'heuristic':
      return 'Auto-inferred';
    case 'ass_name':
      return 'ASS Tag';
    case 'diarization':
      return 'Diarization';
    case 'ai_prepass':
      return 'AI Pre-Pass';
    case 'manual':
      return 'Manual';
  }
}

export function formatCompactCueActorBadge(
  cue: SubtitleCue,
  locale: Locale
): { text: string; tooltip: string } | null {
  const spk = cue.classified_speaker?.trim() || '';
  const spkG = cue.speaker_gender && cue.speaker_gender !== 'unknown' ? cue.speaker_gender : null;
  const addr = cue.addressee?.trim() || '';
  const addrG = cue.addressee_gender && cue.addressee_gender !== 'unknown' ? cue.addressee_gender : null;

  if (!spk && !spkG && !addr && !addrG) return null;

  const arrow = locale === 'ar' ? '←' : '→';
  const spkShortG = spkG ? formatGenderShort(spkG, locale) : '';
  const addrShortG = addrG ? formatGenderShort(addrG, locale) : '';

  let text = '';
  if (spk && addr) {
    text = `${spk} ${arrow} ${addr}`;
  } else if (spk) {
    text = spkShortG ? `${spk} · ${spkShortG}` : spk;
  } else if (spkShortG && addrShortG) {
    text = `${spkShortG}${arrow}${addrShortG}`;
  } else if (spkShortG) {
    text = spkShortG;
  } else if (addr) {
    text = `${arrow} ${addr}`;
  } else {
    text = `${arrow} ${addrShortG}`;
  }

  const parts: string[] = [];
  if (spk || spkG) {
    parts.push(`${locale === 'ar' ? 'المتحدث' : 'Speaker'}: ${spk || '—'}${spkShortG ? ` (${spkShortG})` : ''}`);
  }
  if (addr || addrG) {
    parts.push(`${locale === 'ar' ? 'المخاطَب' : 'Addressee'}: ${addr || '—'}${addrShortG ? ` (${addrShortG})` : ''}`);
  }
  if (cue.label_source) {
    const conf = typeof cue.label_confidence === 'number' ? ` ${Math.round(cue.label_confidence * 100)}%` : '';
    parts.push(`${formatLabelSource(cue.label_source, locale)}${conf}`);
  }

  return { text, tooltip: parts.join(' | ') };
}
