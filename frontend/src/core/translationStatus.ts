import { GlossaryEntry, SubtitleCue } from './types';
import { isArabicLanguage, isCjkOrJapaneseSource, textMatchesTargetScript } from './languages';

const VECTOR_DRAWING_RE = /\{[^}]*\\p[1-9][^}]*\}/;
const SYMBOL_FONT_RE = /\{[^}]*\\fn(?:Webdings|Wingdings\s*\d*|Marlett|Symbol)\b[^}]*\}/i;
const KARAOKE_TAG_RE = /\{[^}]*\\(?:kf|ko|k|K)\d+/;
const KARAOKE_STYLE_RE =
  /(?:^|[\s_\-.])(?:op\d*|ed\d*|opening\d*|ending\d*|kara|karaoke|kfx|ro|rom|romaji|kanji|furigana|furi|lyrics?|songs?|insert[\s_\-.]?songs?|(?:op|ed)\d*(?:rom|romaji|kanji|eng|tl|kara|karaoke|lyrics?|sub|jp|jpn))(?:$|[\s_\-.0-9])/i;
const JAPANESE_CHAR_RE = /[\u3040-\u30ff\u4e00-\u9faf]/;
const SIGN_TAG_RE = /\\(?:pos|an[456789]|move|org|frz|fax|fay)\b/;
const SIGN_SPEAKER_RE = /^(?:signs?|titles?|typeset|captions?|on[\s_-]?screen)$/i;

const ASS_TAG_RE = /\{[^}]*\}?/g;
const HTML_TAG_RE = /<[^>]*>?/g;
const ARABIC_CHAR_RE = /[\u0600-\u06FF]/;
const LATIN_WORD_RE = /\b[A-Za-z]{2,}\b/g;
const NUMERIC_UNIT_RE = /\b\d+[A-Za-z]{1,3}\b/g;
const BIDI_STRIP_RE = /[\u200B-\u200F\u202A-\u202E\uFEFF]/g;
const PUNCT_SPACE_RE = /[\s،.؛؟!:"'()[\]«»\-—–…/\\|~`@#$%^&*_+={}<>,]+/g;

export interface TranslationBreakdown {
  total: number;
  translated: number;
  skipped: number;
  untranslated: number;
  untranslatedIds: number[];
}

function stripVisibleText(text: string): string {
  return (text || '')
    .replace(ASS_TAG_RE, '')
    .replace(HTML_TAG_RE, '')
    .replace(/\\N|\\n|\\h|\n/g, ' ')
    .replace(BIDI_STRIP_RE, '')
    .replace(/\s+/g, ' ')
    .trim();
}

function normalizeCompareText(text: string): string {
  return stripVisibleText(text).replace(PUNCT_SPACE_RE, ' ').replace(/\s+/g, ' ').trim().toLowerCase();
}

function hasLetters(text: string): boolean {
  return /\p{L}/u.test(text);
}

export function buildAllowedEnglishTerms(glossary?: GlossaryEntry[]): Set<string> {
  const allowed = new Set<string>();
  if (!glossary) return allowed;
  for (const g of glossary) {
    const target = (g.target || '').trim();
    if (!target || ARABIC_CHAR_RE.test(target)) continue;
    const matches = target.match(LATIN_WORD_RE);
    if (matches) {
      for (const w of matches) allowed.add(w.toLowerCase());
    }
  }
  return allowed;
}

function isCacheableSign(cue: SubtitleCue): boolean {
  const raw = (cue.text || '').trim();
  if (!raw) return false;
  const style = (cue.style || '').trim().toLowerCase();
  if (style && style !== 'default' && style !== 'main' && style !== 'dialogue' && style !== 'subnova_source') {
    return true;
  }
  const speaker = (cue.speaker || '').trim();
  if (speaker && SIGN_SPEAKER_RE.test(speaker)) return true;
  if (SIGN_TAG_RE.test(raw) || SIGN_TAG_RE.test(cue.raw_tags || '')) return true;
  const clean = stripVisibleText(raw);
  const latinLetters = clean.match(/[A-Za-z]/g) || [];
  return latinLetters.length >= 2 && latinLetters.every((ch) => ch === ch.toUpperCase());
}

export function isSkippedCue(
  cue: SubtitleCue,
  skipSongs = true,
  skipSigns = false,
  sourceLang = 'English'
): boolean {
  const raw = (cue.text || '').trim();
  if (!raw) return true;
  if (VECTOR_DRAWING_RE.test(raw) || SYMBOL_FONT_RE.test(raw)) return true;
  const clean = stripVisibleText(raw);
  if (!clean || !hasLetters(clean)) return true;
  if (skipSongs) {
    if (KARAOKE_TAG_RE.test(raw)) return true;
    const style = (cue.style || '').trim();
    if (style && KARAOKE_STYLE_RE.test(style)) return true;
    if (!isCjkOrJapaneseSource(sourceLang) && JAPANESE_CHAR_RE.test(clean)) return true;
  }
  if (skipSigns && isCacheableSign(cue)) return true;
  return false;
}

export function isUntranslatedCue(
  cue: SubtitleCue,
  glossary?: GlossaryEntry[],
  skipSongs = true,
  skipSigns = false,
  targetLang = 'Arabic',
  sourceLang = 'English'
): boolean {
  if (isSkippedCue(cue, skipSongs, skipSigns, sourceLang)) return false;
  const visibleTr = stripVisibleText(cue.translated_text || '');
  if (!visibleTr) return true;

  const allowed = buildAllowedEnglishTerms(glossary);
  const cleanSrc = stripVisibleText(cue.text || '');
  const srcLatin = (cleanSrc.match(LATIN_WORD_RE) || []).map((w) => w.toLowerCase());
  const allSrcWhitelisted = srcLatin.length > 0 && srcLatin.every((w) => allowed.has(w));

  const normSrc = normalizeCompareText(cue.text || '');
  const normTr = normalizeCompareText(cue.translated_text || '');
  if (normSrc && normTr === normSrc && hasLetters(normSrc) && !allSrcWhitelisted) {
    return true;
  }

  if (isArabicLanguage(targetLang)) {
    const hasArabic = ARABIC_CHAR_RE.test(visibleTr);
    if (hasLetters(visibleTr) && !hasArabic && !allSrcWhitelisted) {
      return true;
    }
    const trNoUnits = visibleTr.replace(NUMERIC_UNIT_RE, '');
    const nonWhitelisted = (trNoUnits.match(LATIN_WORD_RE) || []).filter(
      (w) => !allowed.has(w.toLowerCase())
    );
    if (nonWhitelisted.length >= 2) return true;
    const srcWordSet = new Set(srcLatin);
    if (nonWhitelisted.some((w) => w.length >= 4 && srcWordSet.has(w.toLowerCase()))) {
      return true;
    }
  } else if (hasLetters(visibleTr) && !allSrcWhitelisted && !textMatchesTargetScript(visibleTr, targetLang)) {
    return true;
  }

  return false;
}

export function computeTranslationBreakdown(
  cues: SubtitleCue[],
  glossary?: GlossaryEntry[],
  skipSongs = true,
  skipSigns = false,
  targetLang = 'Arabic',
  sourceLang = 'English'
): TranslationBreakdown {
  let translated = 0;
  let skipped = 0;
  const untranslatedIds: number[] = [];

  for (const cue of cues) {
    if (isSkippedCue(cue, skipSongs, skipSigns, sourceLang)) {
      skipped++;
    } else if (isUntranslatedCue(cue, glossary, skipSongs, skipSigns, targetLang, sourceLang)) {
      untranslatedIds.push(cue.id);
    } else {
      translated++;
    }
  }

  return {
    total: cues.length,
    translated,
    skipped,
    untranslated: untranslatedIds.length,
    untranslatedIds,
  };
}
