import { create } from 'zustand';
import { Locale, translations, TranslationKey } from '../core/locales';

const STORAGE_KEY = 'subnova_locale_v2';

function loadInitialLocale(): Locale {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === 'en' || saved === 'ar') return saved;
  } catch {}
  return 'ar';
}

function applyDocumentDirection(locale: Locale) {
  if (typeof document === 'undefined') return;
  document.documentElement.lang = locale;
  document.documentElement.dir = locale === 'ar' ? 'rtl' : 'ltr';
}

const initialLocale = loadInitialLocale();
applyDocumentDirection(initialLocale);

export type TranslationParams = Record<string, string | number>;

function interpolate(template: string, params?: TranslationParams): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, key: string) =>
    Object.prototype.hasOwnProperty.call(params, key) ? String(params[key]) : match
  );
}

interface I18nState {
  locale: Locale;
  dir: 'rtl' | 'ltr';
  setLocale: (locale: Locale) => void;
  toggleLocale: () => void;
  t: (key: TranslationKey, params?: TranslationParams) => string;
}

export const useI18nStore = create<I18nState>((set, get) => ({
  locale: initialLocale,
  dir: initialLocale === 'ar' ? 'rtl' : 'ltr',

  setLocale: (locale) => {
    try {
      localStorage.setItem(STORAGE_KEY, locale);
    } catch {}
    applyDocumentDirection(locale);
    set({ locale, dir: locale === 'ar' ? 'rtl' : 'ltr' });
  },

  toggleLocale: () => {
    const next: Locale = get().locale === 'ar' ? 'en' : 'ar';
    get().setLocale(next);
  },

  t: (key, params) => {
    const template = translations[get().locale][key] || translations.en[key] || key;
    return interpolate(template, params);
  },
}));

export function translate(key: TranslationKey, params?: TranslationParams): string {
  return useI18nStore.getState().t(key, params);
}
