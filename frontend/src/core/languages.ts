export const AUTO_LANG_ID = 'auto' as const;

export type TextDirection = 'ltr' | 'rtl';
export type ScriptFamily = 'latin' | 'arabic' | 'japanese' | 'korean' | 'chinese' | 'cyrillic';
export type CanonicalLanguageId =
  | 'en'
  | 'ar'
  | 'ja'
  | 'ko'
  | 'zh'
  | 'es'
  | 'fr'
  | 'de'
  | 'it'
  | 'pt'
  | 'ru'
  | 'tr';

export interface LanguageSpec {
  id: CanonicalLanguageId;
  englishName: string;
  arabicName: string;
  nativeName: string;
  iso639_2: string;
  defaultSuffix: string;
  direction: TextDirection;
  scriptFamily: ScriptFamily;
}

export const SUPPORTED_LANGUAGES: readonly LanguageSpec[] = [
  {
    id: 'en',
    englishName: 'English',
    arabicName: 'الإنجليزية',
    nativeName: 'English',
    iso639_2: 'eng',
    defaultSuffix: '.eng',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
  {
    id: 'ar',
    englishName: 'Arabic',
    arabicName: 'العربية',
    nativeName: 'العربية',
    iso639_2: 'ara',
    defaultSuffix: '.ara',
    direction: 'rtl',
    scriptFamily: 'arabic',
  },
  {
    id: 'ja',
    englishName: 'Japanese',
    arabicName: 'اليابانية',
    nativeName: '日本語',
    iso639_2: 'jpn',
    defaultSuffix: '.jpn',
    direction: 'ltr',
    scriptFamily: 'japanese',
  },
  {
    id: 'ko',
    englishName: 'Korean',
    arabicName: 'الكورية',
    nativeName: '한국어',
    iso639_2: 'kor',
    defaultSuffix: '.kor',
    direction: 'ltr',
    scriptFamily: 'korean',
  },
  {
    id: 'zh',
    englishName: 'Chinese',
    arabicName: 'الصينية',
    nativeName: '中文',
    iso639_2: 'zho',
    defaultSuffix: '.zho',
    direction: 'ltr',
    scriptFamily: 'chinese',
  },
  {
    id: 'es',
    englishName: 'Spanish',
    arabicName: 'الإسبانية',
    nativeName: 'Español',
    iso639_2: 'spa',
    defaultSuffix: '.spa',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
  {
    id: 'fr',
    englishName: 'French',
    arabicName: 'الفرنسية',
    nativeName: 'Français',
    iso639_2: 'fra',
    defaultSuffix: '.fra',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
  {
    id: 'de',
    englishName: 'German',
    arabicName: 'الألمانية',
    nativeName: 'Deutsch',
    iso639_2: 'deu',
    defaultSuffix: '.deu',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
  {
    id: 'it',
    englishName: 'Italian',
    arabicName: 'الإيطالية',
    nativeName: 'Italiano',
    iso639_2: 'ita',
    defaultSuffix: '.ita',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
  {
    id: 'pt',
    englishName: 'Portuguese',
    arabicName: 'البرتغالية',
    nativeName: 'Português',
    iso639_2: 'por',
    defaultSuffix: '.por',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
  {
    id: 'ru',
    englishName: 'Russian',
    arabicName: 'الروسية',
    nativeName: 'Русский',
    iso639_2: 'rus',
    defaultSuffix: '.rus',
    direction: 'ltr',
    scriptFamily: 'cyrillic',
  },
  {
    id: 'tr',
    englishName: 'Turkish',
    arabicName: 'التركية',
    nativeName: 'Türkçe',
    iso639_2: 'tur',
    defaultSuffix: '.tur',
    direction: 'ltr',
    scriptFamily: 'latin',
  },
] as const;

const BY_ID = new Map<CanonicalLanguageId, LanguageSpec>(
  SUPPORTED_LANGUAGES.map((spec) => [spec.id, spec])
);

const TOKEN_TO_ID: Record<string, CanonicalLanguageId> = {
  en: 'en',
  eng: 'en',
  english: 'en',
  ar: 'ar',
  ara: 'ar',
  arb: 'ar',
  arabic: 'ar',
  ja: 'ja',
  jp: 'ja',
  jpn: 'ja',
  japanese: 'ja',
  ko: 'ko',
  kr: 'ko',
  kor: 'ko',
  korean: 'ko',
  zh: 'zh',
  cn: 'zh',
  zho: 'zh',
  chi: 'zh',
  cmn: 'zh',
  chinese: 'zh',
  mandarin: 'zh',
  cantonese: 'zh',
  es: 'es',
  spa: 'es',
  spanish: 'es',
  espanol: 'es',
  castilian: 'es',
  fr: 'fr',
  fra: 'fr',
  fre: 'fr',
  french: 'fr',
  francais: 'fr',
  de: 'de',
  deu: 'de',
  ger: 'de',
  german: 'de',
  deutsch: 'de',
  it: 'it',
  ita: 'it',
  italian: 'it',
  italiano: 'it',
  pt: 'pt',
  por: 'pt',
  portuguese: 'pt',
  portugues: 'pt',
  ru: 'ru',
  rus: 'ru',
  russian: 'ru',
  tr: 'tr',
  tur: 'tr',
  turkish: 'tr',
  turkce: 'tr',
};

const NATIVE_TO_ID: Record<string, CanonicalLanguageId> = {
  الإنجليزية: 'en',
  الانجليزية: 'en',
  إنجليزي: 'en',
  انجليزي: 'en',
  العربية: 'ar',
  عربي: 'ar',
  عربية: 'ar',
  اليابانية: 'ja',
  ياباني: 'ja',
  日本語: 'ja',
  الكورية: 'ko',
  كوري: 'ko',
  한국어: 'ko',
  الصينية: 'zh',
  صيني: 'zh',
  中文: 'zh',
  汉语: 'zh',
  漢語: 'zh',
  الإسبانية: 'es',
  الاسبانية: 'es',
  إسباني: 'es',
  اسباني: 'es',
  Español: 'es',
  español: 'es',
  الفرنسية: 'fr',
  فرنسي: 'fr',
  Français: 'fr',
  français: 'fr',
  الألمانية: 'de',
  الالمانية: 'de',
  ألماني: 'de',
  الماني: 'de',
  الإيطالية: 'it',
  الايطالية: 'it',
  إيطالي: 'it',
  ايطالي: 'it',
  البرتغالية: 'pt',
  برتغالي: 'pt',
  Português: 'pt',
  português: 'pt',
  الروسية: 'ru',
  روسي: 'ru',
  Русский: 'ru',
  русский: 'ru',
  التركية: 'tr',
  تركي: 'tr',
  Türkçe: 'tr',
  türkçe: 'tr',
};

const RTL_EXTRA_PRIMARY = new Set([
  'he',
  'heb',
  'hebrew',
  'iw',
  'fa',
  'fas',
  'per',
  'persian',
  'farsi',
  'ur',
  'urd',
  'urdu',
]);

export function isAutoLanguage(raw: string | null | undefined): boolean {
  const trimmed = (raw || '').trim();
  if (!trimmed) return true;
  const lower = trimmed.toLowerCase();
  return (
    lower === 'auto' ||
    lower === 'auto-detect' ||
    lower === 'autodetect' ||
    lower === 'und' ||
    lower === 'unknown' ||
    trimmed === 'تلقائي' ||
    trimmed === 'كشف تلقائي'
  );
}

export function resolveLanguage(raw: string | null | undefined): LanguageSpec | null {
  const trimmed = (raw || '').trim();
  if (!trimmed || isAutoLanguage(trimmed)) return null;

  const nativeMatch = NATIVE_TO_ID[trimmed];
  if (nativeMatch) return BY_ID.get(nativeMatch) ?? null;

  const lower = trimmed.toLowerCase();
  const exact = TOKEN_TO_ID[lower];
  if (exact) return BY_ID.get(exact) ?? null;

  const primary = lower.split(/[-_]/)[0];
  if (primary && TOKEN_TO_ID[primary]) {
    return BY_ID.get(TOKEN_TO_ID[primary]) ?? null;
  }

  if (
    lower.includes('arabic') ||
    trimmed.includes('عرب') ||
    trimmed.includes('مصري') ||
    trimmed.includes('شامي') ||
    trimmed.includes('خليجي') ||
    trimmed.includes('مغربي') ||
    lower.startsWith('ar ')
  ) {
    return BY_ID.get('ar') ?? null;
  }
  if (lower.includes('chinese') || lower.includes('mandarin') || lower.includes('cantonese')) {
    return BY_ID.get('zh') ?? null;
  }
  if (lower.includes('portuguese')) return BY_ID.get('pt') ?? null;
  if (lower.includes('spanish') || lower.includes('castilian') || lower.includes('español')) {
    return BY_ID.get('es') ?? null;
  }
  if (lower.includes('english')) return BY_ID.get('en') ?? null;
  if (lower.includes('japanese')) return BY_ID.get('ja') ?? null;
  if (lower.includes('korean')) return BY_ID.get('ko') ?? null;
  if (lower.includes('french') || lower.includes('français')) return BY_ID.get('fr') ?? null;
  if (lower.includes('german') || lower.includes('deutsch')) return BY_ID.get('de') ?? null;
  if (lower.includes('italian') || lower.includes('italiano')) return BY_ID.get('it') ?? null;
  if (lower.includes('russian')) return BY_ID.get('ru') ?? null;
  if (lower.includes('turkish') || lower.includes('türkçe')) return BY_ID.get('tr') ?? null;

  return null;
}

export function canonicalLangId(
  raw: string | null | undefined,
  fallback: CanonicalLanguageId = 'en'
): CanonicalLanguageId {
  return resolveLanguage(raw)?.id ?? fallback;
}

export function isArabicLanguage(raw: string | null | undefined): boolean {
  return resolveLanguage(raw)?.id === 'ar';
}

export function isRtlLanguage(raw: string | null | undefined): boolean {
  const spec = resolveLanguage(raw);
  if (spec) return spec.direction === 'rtl';
  const lower = (raw || '').trim().toLowerCase();
  const primary = lower.split(/[-_\s]/)[0] || '';
  return (
    RTL_EXTRA_PRIMARY.has(primary) ||
    lower.includes('hebrew') ||
    lower.includes('persian') ||
    lower.includes('farsi') ||
    lower.includes('urdu')
  );
}

export function getLanguageDirection(raw: string | null | undefined): TextDirection {
  return isRtlLanguage(raw) ? 'rtl' : 'ltr';
}

export function isCjkOrJapaneseSource(raw: string | null | undefined): boolean {
  const id = resolveLanguage(raw)?.id;
  return id === 'ja' || id === 'zh' || id === 'ko';
}

export function getLanguageLabel(
  raw: string | null | undefined,
  uiLocale: 'ar' | 'en'
): string {
  if (isAutoLanguage(raw)) {
    return uiLocale === 'ar' ? 'كشف تلقائي' : 'Auto-detect';
  }
  const spec = resolveLanguage(raw);
  if (!spec) return (raw || '').trim();
  return uiLocale === 'ar' ? spec.arabicName : spec.englishName;
}

export function resolveNonSelfTargetLang(
  sourceLang: string | null | undefined,
  targetLang: string | null | undefined
): string | null {
  const src = resolveLanguage(sourceLang);
  const tgt = resolveLanguage(targetLang);
  if (!src || !tgt || src.id !== tgt.id) return null;
  return src.id === 'ar' ? 'English' : 'Arabic';
}

export function textMatchesTargetScript(
  text: string,
  targetLang: string | null | undefined
): boolean {
  const spec = resolveLanguage(targetLang);
  if (!spec) {
    if (isRtlLanguage(targetLang)) {
      return /[\u0590-\u05FF\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\uFB1D-\uFDFF\uFE70-\uFEFF]/.test(
        text
      );
    }
    return /\p{L}/u.test(text);
  }
  switch (spec.scriptFamily) {
    case 'arabic':
      return /[\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\uFB50-\uFDFF\uFE70-\uFEFF]/.test(text);
    case 'japanese':
      return /[\u3040-\u30FF\u31F0-\u31FF\uFF66-\uFF9F\u4E00-\u9FFF\u3400-\u4DBF]/.test(text);
    case 'korean':
      return /[\uAC00-\uD7AF\u1100-\u11FF\u3130-\u318F]/.test(text);
    case 'chinese':
      return /[\u4E00-\u9FFF\u3400-\u4DBF]/.test(text);
    case 'cyrillic':
      return /[\u0400-\u04FF]/.test(text);
    case 'latin':
      return /[A-Za-z\u00C0-\u024F\u1E00-\u1EFF]/.test(text);
  }
}
