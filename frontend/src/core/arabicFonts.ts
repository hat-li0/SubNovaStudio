import { translate } from '../store/i18nStore';

export const DEFAULT_ARABIC_FONT = 'Cairo';
export const SOURCE_DEFAULT_FONT = '__source_default__';
export const DEFAULT_SUBTITLE_EXPORT_FONT_SIZE = 54;

export type ArabicFontCategory = 'all' | 'cinema' | 'modern' | 'bold' | 'classic';

export interface ArabicFontOption {
  id: string;
  nameAr: string;
  category: Exclude<ArabicFontCategory, 'all'>;
  tagAr: string;
  descriptionAr: string;
  recommended?: boolean;
  defaultWeight: number;
}

export const ARABIC_FONT_CATEGORIES: Array<{ id: ArabicFontCategory; labelAr: string }> = [
  { id: 'all', get labelAr() { return translate('fontCatAll'); } },
  { id: 'cinema', get labelAr() { return translate('fontCatCinema'); } },
  { id: 'modern', get labelAr() { return translate('fontCatModern'); } },
  { id: 'bold', get labelAr() { return translate('fontCatBold'); } },
  { id: 'classic', get labelAr() { return translate('fontCatClassic'); } },
];

export const ARABIC_FONTS: ArabicFontOption[] = [
  {
    id: 'Cairo',
    get nameAr() { return translate('fontCairoName'); },
    category: 'cinema',
    get tagAr() { return translate('fontCairoTag'); },
    get descriptionAr() { return translate('fontCairoDesc'); },
    recommended: true,
    defaultWeight: 700,
  },
  {
    id: 'Almarai',
    get nameAr() { return translate('fontAlmaraiName'); },
    category: 'cinema',
    get tagAr() { return translate('fontAlmaraiTag'); },
    get descriptionAr() { return translate('fontAlmaraiDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Tajawal',
    get nameAr() { return translate('fontTajawalName'); },
    category: 'cinema',
    get tagAr() { return translate('fontTajawalTag'); },
    get descriptionAr() { return translate('fontTajawalDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Alexandria',
    get nameAr() { return translate('fontAlexandriaName'); },
    category: 'bold',
    get tagAr() { return translate('fontAlexandriaTag'); },
    get descriptionAr() { return translate('fontAlexandriaDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'IBM Plex Sans Arabic',
    get nameAr() { return translate('fontIbmPlexName'); },
    category: 'modern',
    get tagAr() { return translate('fontIbmPlexTag'); },
    get descriptionAr() { return translate('fontIbmPlexDesc'); },
    defaultWeight: 600,
  },
  {
    id: 'Noto Sans Arabic',
    get nameAr() { return translate('fontNotoSansName'); },
    category: 'modern',
    get tagAr() { return translate('fontNotoSansTag'); },
    get descriptionAr() { return translate('fontNotoSansDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Readex Pro',
    get nameAr() { return translate('fontReadexProName'); },
    category: 'modern',
    get tagAr() { return translate('fontReadexProTag'); },
    get descriptionAr() { return translate('fontReadexProDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Vazirmatn',
    get nameAr() { return translate('fontVazirmatnName'); },
    category: 'cinema',
    get tagAr() { return translate('fontVazirmatnTag'); },
    get descriptionAr() { return translate('fontVazirmatnDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Rubik',
    get nameAr() { return translate('fontRubikName'); },
    category: 'modern',
    get tagAr() { return translate('fontRubikTag'); },
    get descriptionAr() { return translate('fontRubikDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Changa',
    get nameAr() { return translate('fontChangaName'); },
    category: 'bold',
    get tagAr() { return translate('fontChangaTag'); },
    get descriptionAr() { return translate('fontChangaDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Noto Kufi Arabic',
    get nameAr() { return translate('fontNotoKufiName'); },
    category: 'bold',
    get tagAr() { return translate('fontNotoKufiTag'); },
    get descriptionAr() { return translate('fontNotoKufiDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Baloo Bhaijaan 2',
    get nameAr() { return translate('fontBalooName'); },
    category: 'bold',
    get tagAr() { return translate('fontBalooTag'); },
    get descriptionAr() { return translate('fontBalooDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'El Messiri',
    get nameAr() { return translate('fontElMessiriName'); },
    category: 'classic',
    get tagAr() { return translate('fontElMessiriTag'); },
    get descriptionAr() { return translate('fontElMessiriDesc'); },
    defaultWeight: 700,
  },
  {
    id: 'Amiri',
    get nameAr() { return translate('fontAmiriName'); },
    category: 'classic',
    get tagAr() { return translate('fontAmiriTag'); },
    get descriptionAr() { return translate('fontAmiriDesc'); },
    defaultWeight: 700,
  },
];

const ARABIC_FONT_MAP = new Map(ARABIC_FONTS.map((f) => [f.id.toLowerCase(), f]));

export const LAZY_GOOGLE_FONT_SPECS: Record<string, string> = {
  alexandria: 'Alexandria:wght@400;600;700;800',
  almarai: 'Almarai:wght@400;700;800',
  amiri: 'Amiri:wght@400;700',
  'baloo bhaijaan 2': 'Baloo+Bhaijaan+2:wght@400;600;700;800',
  changa: 'Changa:wght@400;600;700;800',
  'el messiri': 'El+Messiri:wght@400;600;700',
  'noto kufi arabic': 'Noto+Kufi+Arabic:wght@400;600;700;800',
  'noto sans arabic': 'Noto+Sans+Arabic:wght@400;600;700;800',
  'readex pro': 'Readex+Pro:wght@400;600;700',
  rubik: 'Rubik:wght@400;600;700;800',
  tajawal: 'Tajawal:wght@400;500;700;800',
  vazirmatn: 'Vazirmatn:wght@400;600;700;800',
};

const loadedGoogleFonts = new Set<string>(['cairo', 'ibm plex sans arabic']);

function scheduleHeadMutation(task: () => void): void {
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(task);
  } else {
    task();
  }
}

export function ensureArabicFontLoaded(font?: string | null): void {
  if (typeof document === 'undefined' || !font) return;
  const key = font.trim().toLowerCase();
  if (!key || loadedGoogleFonts.has(key)) return;
  const spec = LAZY_GOOGLE_FONT_SPECS[key];
  if (!spec) return;

  loadedGoogleFonts.add(key);

  scheduleHeadMutation(() => {
    if (typeof document === 'undefined' || !document.head) return;
    if (
      document.head.querySelector(`link[data-subnova-font="${key}"]`) ||
      document.head.querySelector('link[data-subnova-font="all"]')
    ) {
      return;
    }
    const link = document.createElement('link');
    link.rel = 'stylesheet';
    link.setAttribute('data-subnova-font', key);
    link.href = `https://fonts.googleapis.com/css2?family=${spec}&display=swap`;
    document.head.appendChild(link);
  });
}

export function ensureAllArabicFontsLoaded(): void {
  if (typeof document === 'undefined') return;
  const pendingEntries: Array<[string, string]> = [];
  for (const [key, spec] of Object.entries(LAZY_GOOGLE_FONT_SPECS)) {
    if (!loadedGoogleFonts.has(key)) {
      loadedGoogleFonts.add(key);
      pendingEntries.push([key, spec]);
    }
  }
  if (pendingEntries.length === 0) return;

  scheduleHeadMutation(() => {
    if (typeof document === 'undefined' || !document.head) return;
    if (document.head.querySelector('link[data-subnova-font="all"]')) return;
    const specsToLoad = pendingEntries
      .filter(([key]) => !document.head.querySelector(`link[data-subnova-font="${key}"]`))
      .map(([, spec]) => spec);
    if (specsToLoad.length === 0) return;

    const familyQuery = specsToLoad.map((spec) => `family=${spec}`).join('&');
    const link = document.createElement('link');
    link.rel = 'stylesheet';
    link.setAttribute('data-subnova-font', 'all');
    link.href = `https://fonts.googleapis.com/css2?${familyQuery}&display=swap`;
    document.head.appendChild(link);
  });
}

export function isSourceDefaultFont(font?: string | null): boolean {
  if (!font) return true;
  const trimmed = font.trim();
  return trimmed === '' || trimmed === SOURCE_DEFAULT_FONT || trimmed.toLowerCase() === 'source_default';
}

export function getArabicFontOption(font?: string | null): ArabicFontOption | undefined {
  if (!font || isSourceDefaultFont(font)) return undefined;
  return ARABIC_FONT_MAP.get(font.trim().toLowerCase());
}

export function getArabicFontLabel(font?: string | null): string {
  if (isSourceDefaultFont(font)) {
    return translate('fontSourceDefaultLabel');
  }
  const opt = getArabicFontOption(font);
  if (opt) {
    return `${opt.nameAr} (${opt.id})`;
  }
  return font?.trim() || DEFAULT_ARABIC_FONT;
}

export function getArabicFontCssFamily(font?: string | null, sourceFallbackFont?: string | null): string {
  const chosen = isSourceDefaultFont(font)
    ? (sourceFallbackFont?.trim() || DEFAULT_ARABIC_FONT)
    : (font?.trim() || DEFAULT_ARABIC_FONT);

  ensureArabicFontLoaded(chosen);

  const safeChosen = chosen.replace(/['"]/g, '');
  const parts = [`'${safeChosen}'`];
  if (safeChosen.toLowerCase() !== 'cairo') {
    parts.push("'Cairo'");
  }
  if (safeChosen.toLowerCase() !== 'noto sans arabic') {
    parts.push("'Noto Sans Arabic'");
  }
  parts.push('sans-serif');
  return parts.join(', ');
}

export function normalizeStoredArabicFont(font?: string | null): string {
  if (!font) return DEFAULT_ARABIC_FONT;
  const trimmed = font.trim();
  if (!trimmed) return DEFAULT_ARABIC_FONT;
  if (trimmed === SOURCE_DEFAULT_FONT || trimmed.toLowerCase() === 'source_default') {
    return SOURCE_DEFAULT_FONT;
  }
  if (trimmed.toLowerCase() === 'arial') {
    return DEFAULT_ARABIC_FONT;
  }
  const opt = ARABIC_FONT_MAP.get(trimmed.toLowerCase());
  return opt ? opt.id : DEFAULT_ARABIC_FONT;
}
