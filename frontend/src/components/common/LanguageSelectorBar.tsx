import React from 'react';
import { ArrowLeftRight, Languages, Sparkles } from 'lucide-react';
import {
  AUTO_LANG_ID,
  SUPPORTED_LANGUAGES,
  getLanguageLabel,
  isAutoLanguage,
  resolveLanguage,
} from '../../core/languages';
import { useI18nStore } from '../../store/i18nStore';

export interface LanguageSelectorBarProps {
  sourceLang: string;
  targetLang: string;
  onChangeSource: (lang: string) => void;
  onChangeTarget: (lang: string) => void;
  onSwap: () => void;
  detectedLang?: string | null;
  showAutoPerEpisodeHint?: boolean;
  disabled?: boolean;
  compact?: boolean;
}

function resolveSelectOptionValue(raw: string, allowAuto: boolean): { value: string; customOption: string | null } {
  const trimmed = (raw || '').trim();
  if (allowAuto && isAutoLanguage(trimmed)) {
    return { value: AUTO_LANG_ID, customOption: null };
  }
  const spec = resolveLanguage(trimmed);
  if (!spec) {
    if (!trimmed) {
      return { value: allowAuto ? AUTO_LANG_ID : 'Arabic', customOption: null };
    }
    return { value: trimmed, customOption: trimmed };
  }
  const lower = trimmed.toLowerCase();
  const isStandardToken =
    lower === spec.id ||
    lower === spec.iso639_2 ||
    lower === spec.englishName.toLowerCase() ||
    trimmed === spec.arabicName ||
    trimmed === spec.nativeName;
  if (!isStandardToken) {
    return { value: trimmed, customOption: trimmed };
  }
  return { value: spec.englishName, customOption: null };
}

export const LanguageSelectorBar: React.FC<LanguageSelectorBarProps> = ({
  sourceLang,
  targetLang,
  onChangeSource,
  onChangeTarget,
  onSwap,
  detectedLang = null,
  showAutoPerEpisodeHint = false,
  disabled = false,
  compact = false,
}) => {
  const { locale, t } = useI18nStore();

  const srcResolved = resolveSelectOptionValue(sourceLang, true);
  const tgtResolved = resolveSelectOptionValue(targetLang, false);
  const cleanDetected = detectedLang?.trim() || null;

  return (
    <div
      className={`flex flex-col gap-2 bg-studio-canvas border border-studio-border rounded-panel ${
        compact ? 'p-2.5' : 'p-3'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs font-semibold text-studio-primary flex items-center gap-1.5">
          <Languages className="w-3.5 h-3.5 text-accent-primary shrink-0" aria-hidden="true" />
          <span>{t('langPairTitle')}</span>
        </span>
        {cleanDetected ? (
          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-badge bg-accent-soft border border-accent-primary/35 text-accent-primary text-[11px] font-medium">
            <Sparkles className="w-3 h-3 shrink-0" aria-hidden="true" />
            <span>{t('langDetectedBadge', { lang: getLanguageLabel(cleanDetected, locale) })}</span>
          </span>
        ) : showAutoPerEpisodeHint && isAutoLanguage(sourceLang) ? (
          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-badge bg-studio-elevated border border-studio-border text-studio-secondary text-[11px] font-medium">
            <span>{t('langAutoPerEpisodeBadge')}</span>
          </span>
        ) : null}
      </div>

      <div className="grid grid-cols-[1fr_auto_1fr] items-end gap-2">
        <div className="flex flex-col gap-1 min-w-0">
          <label className="text-[11px] text-studio-secondary truncate">
            {t('langSourceLabel')}
          </label>
          <select
            aria-label={t('langSourceLabel')}
            disabled={disabled}
            value={srcResolved.value}
            onChange={(e) => onChangeSource(e.target.value)}
            className="w-full min-h-[44px] sm:min-h-[34px] bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-accent-primary focus-visible:ring-1 focus-visible:ring-accent-primary disabled:opacity-50 disabled:cursor-not-allowed transition-colors"
          >
            <option value={AUTO_LANG_ID}>{t('langAutoDetect')}</option>
            {srcResolved.customOption && (
              <option value={srcResolved.customOption}>{srcResolved.customOption}</option>
            )}
            {SUPPORTED_LANGUAGES.map((spec) => (
              <option key={`src-${spec.id}`} value={spec.englishName}>
                {locale === 'ar' ? spec.arabicName : spec.englishName}
              </option>
            ))}
          </select>
        </div>

        <button
          type="button"
          disabled={disabled}
          onClick={onSwap}
          title={t('langSwapBtn')}
          aria-label={t('langSwapBtn')}
          className="min-h-[44px] min-w-[44px] sm:min-h-[34px] sm:min-w-[34px] flex items-center justify-center rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border hover:border-accent-primary/50 text-studio-secondary hover:text-accent-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-primary disabled:opacity-50 disabled:cursor-not-allowed transition-colors shrink-0"
        >
          <ArrowLeftRight className="w-3.5 h-3.5" aria-hidden="true" />
        </button>

        <div className="flex flex-col gap-1 min-w-0">
          <label className="text-[11px] text-studio-secondary truncate">
            {t('langTargetLabel')}
          </label>
          <select
            aria-label={t('langTargetLabel')}
            disabled={disabled}
            value={tgtResolved.value}
            onChange={(e) => onChangeTarget(e.target.value)}
            className="w-full min-h-[44px] sm:min-h-[34px] bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-accent-primary focus-visible:ring-1 focus-visible:ring-accent-primary disabled:opacity-50 disabled:cursor-not-allowed transition-colors"
          >
            {tgtResolved.customOption && (
              <option value={tgtResolved.customOption}>{tgtResolved.customOption}</option>
            )}
            {SUPPORTED_LANGUAGES.map((spec) => (
              <option key={`tgt-${spec.id}`} value={spec.englishName}>
                {locale === 'ar' ? spec.arabicName : spec.englishName}
              </option>
            ))}
          </select>
        </div>
      </div>
    </div>
  );
};
