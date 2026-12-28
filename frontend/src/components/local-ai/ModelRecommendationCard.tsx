import React, { useId, useState } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Cloud,
  Cpu,
  Gauge,
  HardDriveDownload,
  Sparkles,
} from 'lucide-react';
import type {
  CatalogModel,
  ModelRecommendation,
  ModelTier,
  QualityBadge,
} from '../../core/localAiTypes';
import { useI18nStore } from '../../store/i18nStore';

export interface ModelRecommendationCardProps {
  recommendation: ModelRecommendation | null;
  selectedModelId: string | null;
  onSelectModel: (modelId: string) => void;
  onSwitchToCloud?: () => void;
  loading?: boolean;
  disabled?: boolean;
  compact?: boolean;
}

function formatSizeGb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0.00 GB';
  }
  const gb = bytes / (1024 * 1024 * 1024);
  return `${gb.toFixed(2)} GB`;
}

function getQualityBadgeStyle(
  badge: QualityBadge,
  isAr: boolean
): {
  classes: string;
  fallbackLabel: string;
} {
  switch (badge) {
    case 'top_local':
      return {
        classes:
          'border-signal-emerald/40 bg-signal-emerald/15 text-signal-emerald',
        fallbackLabel: isAr ? 'أعلى جودة محلية' : 'Top local quality',
      };
    case 'balanced_pro':
      return {
        classes: 'border-signal-cyan/40 bg-signal-cyan/15 text-signal-cyan',
        fallbackLabel: isAr ? 'احترافي متوازن' : 'Balanced Pro',
      };
    case 'medium':
      return {
        classes:
          'border-brand-primary/40 bg-brand-primary/15 text-brand-primary',
        fallbackLabel: isAr ? 'جودة متوسطة' : 'Medium quality',
      };
    case 'weak':
    default:
      return {
        classes: 'border-signal-rose/40 bg-signal-rose/15 text-signal-rose',
        fallbackLabel: isAr ? 'أداء محدود' : 'Limited performance',
      };
  }
}

function formatSpeedRange(model: CatalogModel): string {
  const min = model.estimated_tok_s_min;
  const max = model.estimated_tok_s_max;
  if (
    typeof min === 'number' &&
    typeof max === 'number' &&
    Number.isFinite(min) &&
    Number.isFinite(max) &&
    min > 0 &&
    max > 0
  ) {
    const low = Math.round(Math.min(min, max));
    const high = Math.round(Math.max(min, max));
    return low === high ? `${low} tok/s` : `${low}–${high} tok/s`;
  }
  return model.estimated_tok_s_hint || '--';
}

function hasMeasuredSpeed(model: CatalogModel): model is CatalogModel & { measured_tok_s: number } {
  return Boolean(
    model.is_speed_measured &&
      typeof model.measured_tok_s === 'number' &&
      Number.isFinite(model.measured_tok_s) &&
      model.measured_tok_s > 0
  );
}

function getTierLabel(tier: ModelTier, isAr: boolean): string {
  switch (tier) {
    case 'tier3_pro':
      return isAr ? 'الفئة الاحترافية' : 'Pro Tier';
    case 'tier2_balanced':
      return isAr ? 'الفئة المتوازنة' : 'Balanced Tier';
    case 'tier1_compact':
      return isAr ? 'الفئة المدمجة' : 'Compact Tier';
    case 'tier0_cloud_recommended':
    default:
      return isAr ? 'يوصى بالسحابة' : 'Cloud Recommended';
  }
}

export const ModelRecommendationCard: React.FC<
  ModelRecommendationCardProps
> = ({
  recommendation,
  selectedModelId,
  onSelectModel,
  onSwitchToCloud,
  loading = false,
  disabled = false,
  compact = false,
}) => {
  const { t, locale } = useI18nStore();
  const isAr = locale === 'ar';
  const [drawerOpen, setDrawerOpen] = useState(false);
  const drawerId = useId();

  const activeModel: CatalogModel | null = (() => {
    if (!recommendation) return null;
    if (selectedModelId) {
      const found = recommendation.all_models.find(
        (m) => m.id === selectedModelId
      );
      if (found) return found;
    }
    return (
      recommendation.recommended_model ?? recommendation.all_models[0] ?? null
    );
  })();

  const effectiveBadge: QualityBadge =
    activeModel?.quality_badge ?? recommendation?.quality_badge ?? 'medium';
  const badgeStyle = getQualityBadgeStyle(effectiveBadge, isAr);
  const qualityLabel =
    (locale === 'en'
      ? recommendation?.quality_label_en || activeModel?.quality_label_en
      : '') ||
    recommendation?.quality_label_ar ||
    activeModel?.quality_label_ar ||
    badgeStyle.fallbackLabel;

  const showCloudFallback = Boolean(
    recommendation &&
      (recommendation.tier === 'tier0_cloud_recommended' ||
        recommendation.recommend_cloud_fallback)
  );

  const verdictText =
    (locale === 'en'
      ? recommendation?.verdict_en || activeModel?.verdict_en
      : '') ||
    recommendation?.verdict_ar ||
    activeModel?.verdict_ar ||
    '';
  const upgradeHintText =
    (locale === 'en'
      ? recommendation?.upgrade_hint_en || activeModel?.upgrade_hint_en
      : '') ||
    recommendation?.upgrade_hint_ar ||
    activeModel?.upgrade_hint_ar ||
    '';
  const hybridWarningText =
    (locale === 'en' && recommendation?.hybrid_warning_en
      ? recommendation.hybrid_warning_en
      : recommendation?.hybrid_warning_ar) ||
    (isAr
      ? 'هذا النموذج أكبر من ذاكرة البطاقة الرسومية المتاحة. سيعمل في الوضع الهجين بتقسيم الطبقات بين البطاقة والمعالج مما قد يقلل السرعة.'
      : 'This model exceeds available GPU memory. It will run in hybrid mode by splitting layers between GPU and CPU, which may reduce speed.');
  const activeSpeedTier = activeModel
    ? locale === 'en' && activeModel.speed_tier_en
      ? activeModel.speed_tier_en
      : activeModel.speed_tier_ar
    : undefined;

  return (
    <section
      aria-label={isAr ? 'توصية النموذج المحلي' : 'Local model recommendation'}
      className={`rounded-xl border border-obsidian-border bg-obsidian-card ${
        compact ? 'p-4' : 'p-5'
      }`}
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-obsidian-hover text-brand-primary">
            <Sparkles className="h-5 w-5" aria-hidden="true" />
          </div>
          <div>
            <h3 className="text-base font-semibold text-studio-primary">
              {isAr
                ? 'النموذج الموصى به لجهازك'
                : 'Recommended Model for Your PC'}
            </h3>
            <p className="text-xs text-studio-secondary">
              {isAr
                ? 'اختيار محسوب بناءً على سعة الذاكرة الفعلية لتجنب البطء أو الانهيار'
                : 'Calculated from available memory to avoid slowdowns or crashes'}
            </p>
          </div>
        </div>

        {recommendation && (
          <span
            className={`inline-flex items-center rounded-md border px-2.5 py-1 text-xs font-semibold ${badgeStyle.classes}`}
          >
            {qualityLabel}
          </span>
        )}
      </div>

      {loading && !recommendation ? (
        <div className="mt-4 space-y-3" aria-busy="true">
          <div className="h-16 rounded-lg bg-obsidian-hover/80 animate-pulse" />
          <div className="h-12 rounded-lg bg-obsidian-hover/60 animate-pulse" />
        </div>
      ) : recommendation ? (
        <div className="mt-4 space-y-4">
          {/* Hybrid override amber warning banner */}
          {recommendation.is_hybrid_override && (
            <div
              role="alert"
              className="flex items-start gap-2.5 rounded-lg border border-brand-primary/50 bg-brand-primary/10 px-3.5 py-3 text-sm text-status-warning"
            >
              <AlertTriangle
                className="mt-0.5 h-4 w-4 shrink-0 text-brand-primary"
                aria-hidden="true"
              />
              <p className={`${isAr ? 'arabic-text ' : ''}text-xs leading-relaxed text-status-warning`}>
                {hybridWarningText}
              </p>
            </div>
          )}

          {/* Selected / Recommended Model Summary */}
          {activeModel ? (
            <div className="border-y border-obsidian-border py-3.5">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="ltr-isolated text-base font-bold text-studio-primary">
                      {activeModel.display_name}
                    </span>
                    {recommendation.recommended_model?.id ===
                      activeModel.id && (
                      <span className="rounded bg-brand-primary/15 px-2 py-0.5 text-xs font-medium text-brand-primary">
                        {isAr ? 'الأنسب تلقائياً' : 'Best auto match'}
                      </span>
                    )}
                  </div>
                  <div className="ltr-isolated mt-1 truncate text-xs text-studio-secondary">
                    {activeModel.filename}
                  </div>
                </div>

                <span className="text-xs font-medium text-studio-secondary">
                  {getTierLabel(activeModel.tier, isAr)}
                </span>
              </div>

              {/* Key specs row */}
              <div className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-2 text-xs text-studio-secondary">
                <div className="flex items-center gap-1.5">
                  <HardDriveDownload
                    className="h-3.5 w-3.5 text-studio-secondary"
                    aria-hidden="true"
                  />
                  <span className="text-studio-secondary">
                    {isAr ? 'حجم التنزيل:' : 'Download size:'}
                  </span>
                  <span className="ltr-isolated tabular-nums font-semibold text-studio-primary">
                    {formatSizeGb(activeModel.size_bytes)}
                  </span>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  <Gauge
                    className="h-3.5 w-3.5 text-studio-secondary"
                    aria-hidden="true"
                  />
                  {hasMeasuredSpeed(activeModel) ? (
                    <span className="inline-flex items-center gap-1.5 rounded-md border border-signal-emerald/45 bg-signal-emerald/15 px-2 py-0.5 text-xs font-semibold text-status-success">
                      <CheckCircle2 className="h-3.5 w-3.5 text-signal-emerald" aria-hidden="true" />
                      <span>{t('localAiSpeedMeasured')}:</span>
                      <span className="ltr-isolated tabular-nums font-bold text-status-success">
                        ~{Math.round(activeModel.measured_tok_s)} tok/s
                      </span>
                    </span>
                  ) : (
                    <>
                      <span className="text-studio-secondary">
                        {isAr ? 'السرعة:' : 'Speed:'}
                      </span>
                      {activeSpeedTier && (
                        <span className="font-semibold text-studio-primary">
                          {activeSpeedTier}
                        </span>
                      )}
                      <span className="ltr-isolated tabular-nums font-semibold text-studio-primary">
                        {formatSpeedRange(activeModel)}
                      </span>
                      <span className="rounded border border-obsidian-subtle bg-obsidian-hover px-1.5 py-0.5 text-[11px] font-medium text-studio-secondary">
                        {t('localAiSpeedEstimated')}
                      </span>
                      {(recommendation.is_hybrid_override || recommendation.suggested_ngl <= 0) && (
                        <span className="text-[11px] font-medium text-amber-300">
                          {recommendation.suggested_ngl <= 0
                            ? isAr
                              ? '(أبطأ على المعالج فقط)'
                              : '(slower on CPU only)'
                            : isAr
                              ? '(أبطأ في الوضع الهجين)'
                              : '(slower in hybrid mode)'}
                        </span>
                      )}
                    </>
                  )}
                </div>

                <div className="flex items-center gap-1.5">
                  <Cpu
                    className="h-3.5 w-3.5 text-studio-secondary"
                    aria-hidden="true"
                  />
                  <span className="text-studio-secondary">
                    {isAr ? 'طبقات البطاقة:' : 'GPU layers:'}
                  </span>
                  <span className="ltr-isolated tabular-nums font-semibold text-studio-primary">
                    {recommendation.suggested_ngl === 99
                      ? `GPU (${activeModel.total_layers}/${activeModel.total_layers})`
                      : recommendation.suggested_ngl <= 0
                        ? 'CPU (0)'
                        : `${recommendation.suggested_ngl}/${activeModel.total_layers}`}
                  </span>
                </div>
              </div>
            </div>
          ) : (
            <div className="rounded-lg border border-signal-rose/35 bg-signal-rose/10 px-3.5 py-3 text-xs text-status-danger">
              {isAr
                ? 'موارد الجهاز الحالية غير كافية لتشغيل نموذج محلي بجودة مقبولة.'
                : 'Current hardware resources are insufficient to run a local model at acceptable quality.'}
            </div>
          )}

          {/* Honest Verdict & Upgrade Hint */}
          {(verdictText || upgradeHintText) && (
            <div className="space-y-1.5">
              {verdictText && (
                <p className={`${isAr ? 'arabic-text ' : ''}text-sm text-studio-primary`}>
                  {verdictText}
                </p>
              )}
              {upgradeHintText && (
                <p className={`${isAr ? 'arabic-text ' : ''}text-xs text-studio-secondary`}>
                  {upgradeHintText}
                </p>
              )}
            </div>
          )}

          {/* Direct Cloud Fallback CTA when Tier 0 or recommend_cloud_fallback */}
          {showCloudFallback && onSwitchToCloud && (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-signal-cyan/40 bg-signal-cyan/10 px-3.5 py-3">
              <p className={`${isAr ? 'arabic-text ' : ''}text-xs text-accent-primary`}>
                {isAr
                  ? 'للحصول على ترجمة أسرع ودقة أعلى دون الضغط على جهازك، يمكنك العمل مباشرة عبر السحابة.'
                  : 'For faster translation and higher accuracy without straining your PC, switch directly to the cloud.'}
              </p>
              <button
                type="button"
                onClick={onSwitchToCloud}
                className="inline-flex shrink-0 items-center gap-2 rounded-lg bg-signal-cyan px-3.5 py-2 text-xs font-bold text-obsidian-canvas transition-colors duration-150 hover:bg-cyan-400"
              >
                <Cloud className="h-4 w-4" aria-hidden="true" />
                <span>{t('localAiSwitchToCloudBtn')}</span>
              </button>
            </div>
          )}

          {/* Expandable Drawer Toggle */}
          {recommendation.all_models.length > 0 && (
            <div className="border-t border-obsidian-border pt-3">
              <button
                type="button"
                aria-expanded={drawerOpen}
                aria-controls={drawerId}
                onClick={() => setDrawerOpen((prev) => !prev)}
                className="flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-sm font-medium text-studio-primary transition-colors duration-150 hover:bg-obsidian-hover"
              >
                <span className="flex items-center gap-2">
                  <span>
                    {drawerOpen
                      ? t('localAiHideAllModels')
                      : t('localAiShowAllModels')}
                  </span>
                  <span className="ltr-isolated tabular-nums text-xs text-studio-secondary">
                    ({recommendation.all_models.length})
                  </span>
                </span>
                {drawerOpen ? (
                  <ChevronUp
                    className="h-4 w-4 text-studio-secondary"
                    aria-hidden="true"
                  />
                ) : (
                  <ChevronDown
                    className="h-4 w-4 text-studio-secondary"
                    aria-hidden="true"
                  />
                )}
              </button>

              {drawerOpen && (
                <div
                  id={drawerId}
                  role="radiogroup"
                  aria-label={
                    isAr ? 'قائمة جميع النماذج المتاحة' : 'All available models'
                  }
                  className="mt-2.5 divide-y divide-obsidian-border overflow-hidden rounded-lg border border-obsidian-border bg-obsidian-canvas/60"
                >
                  {recommendation.all_models.map((model) => {
                    const isSelected = activeModel?.id === model.id;
                    const isRecommended =
                      recommendation.recommended_model?.id === model.id;
                    const modelBadge = getQualityBadgeStyle(
                      model.quality_badge,
                      isAr
                    );
                    const modelSpeedTier =
                      locale === 'en' && model.speed_tier_en
                        ? model.speed_tier_en
                        : model.speed_tier_ar;
                    const modelQualityLabel =
                      (locale === 'en' && model.quality_label_en
                        ? model.quality_label_en
                        : model.quality_label_ar) || modelBadge.fallbackLabel;

                    return (
                      <button
                        key={model.id}
                        type="button"
                        role="radio"
                        aria-checked={isSelected}
                        disabled={disabled}
                        onClick={() => onSelectModel(model.id)}
                        className={`flex w-full items-start justify-between gap-3 px-3.5 py-3 text-start transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-60 ${
                          isSelected
                            ? 'bg-obsidian-hover'
                            : 'hover:bg-obsidian-hover/60'
                        }`}
                      >
                        <div className="flex min-w-0 items-start gap-2.5">
                          <span
                            aria-hidden="true"
                            className={`mt-1 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border ${
                              isSelected
                                ? 'border-brand-primary bg-brand-primary text-obsidian-canvas'
                                : 'border-obsidian-subtle bg-transparent'
                            }`}
                          >
                            {isSelected && <Check className="h-3 w-3" />}
                          </span>

                          <div className="min-w-0">
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="ltr-isolated text-sm font-semibold text-studio-primary">
                                {model.display_name}
                              </span>
                              {isRecommended && (
                                <span className="rounded bg-brand-primary/15 px-1.5 py-0.5 text-xs font-medium text-brand-primary">
                                  {isAr ? 'موصى به' : 'Recommended'}
                                </span>
                              )}
                            </div>

                            <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-studio-secondary">
                              <span>{getTierLabel(model.tier, isAr)}</span>
                              <span className="ltr-isolated tabular-nums text-studio-secondary">
                                {formatSizeGb(model.size_bytes)}
                              </span>
                              {hasMeasuredSpeed(model) ? (
                                <span className="inline-flex items-center gap-1 rounded border border-signal-emerald/40 bg-signal-emerald/15 px-1.5 py-0.5 text-[11px] font-semibold text-status-success">
                                  <CheckCircle2 className="h-3 w-3 text-signal-emerald" aria-hidden="true" />
                                  <span>{t('localAiSpeedMeasured')}:</span>
                                  <span className="ltr-isolated tabular-nums font-bold">
                                    ~{Math.round(model.measured_tok_s)} tok/s
                                  </span>
                                </span>
                              ) : (
                                <span className="inline-flex flex-wrap items-center gap-1.5">
                                  {modelSpeedTier && (
                                    <span className="font-medium text-studio-primary">
                                      {modelSpeedTier}
                                    </span>
                                  )}
                                  <span className="ltr-isolated tabular-nums text-studio-secondary">
                                    {formatSpeedRange(model)}
                                  </span>
                                  <span className="text-[11px] text-studio-secondary">
                                    {t('localAiSpeedEstimated')}
                                  </span>
                                </span>
                              )}
                            </div>
                          </div>
                        </div>

                        <span
                          className={`shrink-0 rounded-md border px-2 py-0.5 text-xs font-medium ${modelBadge.classes}`}
                        >
                          {modelQualityLabel}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}
        </div>
      ) : (
        <p className={`${isAr ? 'arabic-text ' : ''}mt-4 text-sm text-studio-secondary`}>
          {isAr
            ? 'لا تتوفر توصية نموذج حالياً.'
            : 'No model recommendation available right now.'}
        </p>
      )}
    </section>
  );
};
