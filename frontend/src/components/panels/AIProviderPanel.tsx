import React, { Suspense, useState, useEffect, useMemo, useRef } from 'react';
import { useSettingsStore } from '../../store/settingsStore';
import { useProjectStore } from '../../store/projectStore';
import { useToastStore } from '../../store/toastStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { formatUserError } from '../../core/errorFormatter';
import { computeTranslationBreakdown } from '../../core/translationStatus';
import { computeCueLabelStats } from '../../core/speakerLabels';
import { AIProviderSelector } from './AIProviderSelector';
import { AIJobProgressCard } from './AIJobProgressCard';
import { useWorksStore } from '../../store/worksStore';
import { usePlayerStore } from '../../store/playerStore';
import { ARABIC_FONTS, DEFAULT_ARABIC_FONT, SOURCE_DEFAULT_FONT } from '../../core/arabicFonts';
import { isAutoLanguage } from '../../core/languages';
import { listAssHeaderFonts } from '../../core/subtitleLayout';
import { LanguageSelectorBar } from '../common/LanguageSelectorBar';
import { RotateCcw, Calculator, Zap, ChevronDown, Sliders, Sparkles, BookMarked, Filter, Type, Eye, Cpu, Users, Info } from 'lucide-react';

const FontBrowserModal = React.lazy(() =>
  import('../modals/FontBrowserModal').then((m) => ({ default: m.FontBrowserModal }))
);

export const AIProviderPanel: React.FC = () => {
  const config = useSettingsStore((s) => s.config);
  const presets = useSettingsStore((s) => s.presets);
  const setModel = useSettingsStore((s) => s.setModel);
  const setSourceLang = useSettingsStore((s) => s.setSourceLang);
  const setTargetLang = useSettingsStore((s) => s.setTargetLang);
  const swapLanguages = useSettingsStore((s) => s.swapLanguages);
  const setTranslationPreset = useSettingsStore((s) => s.setTranslationPreset);
  const hydratePresetsAndSettings = useSettingsStore((s) => s.hydratePresetsAndSettings);
  const setBatchSize = useSettingsStore((s) => s.setBatchSize);
  const setConcurrency = useSettingsStore((s) => s.setConcurrency);
  const setTemperature = useSettingsStore((s) => s.setTemperature);
  const setRepeatPenalty = useSettingsStore((s) => s.setRepeatPenalty);
  const setTopP = useSettingsStore((s) => s.setTopP);
  const setMinP = useSettingsStore((s) => s.setMinP);
  const setLocalNumBatch = useSettingsStore((s) => s.setLocalNumBatch);
  const setLocalNumCtx = useSettingsStore((s) => s.setLocalNumCtx);
  const setContextPrevCount = useSettingsStore((s) => s.setContextPrevCount);
  const setTranslateGemmaFastProfile = useSettingsStore((s) => s.setTranslateGemmaFastProfile);
  const setGemma4FastProfile = useSettingsStore((s) => s.setGemma4FastProfile);
  const [isFontBrowserOpen, setIsFontBrowserOpen] = useState(false);
  const setStylePreset = useSettingsStore((s) => s.setStylePreset);
  const setCustomSystemPrompt = useSettingsStore((s) => s.setCustomSystemPrompt);
  const isLocalProvider = ['ollama', 'lmstudio', 'llamacpp', 'vllm', 'embedded'].includes(config.provider);
  const setCustomInstruction = useSettingsStore((s) => s.setCustomInstruction);
  const setSkipSongs = useSettingsStore((s) => s.setSkipSongs);
  const setSkipSigns = useSettingsStore((s) => s.setSkipSigns);
  const setBidiRlmAnchor = useSettingsStore((s) => s.setBidiRlmAnchor);
  const setUseTranslationCache = useSettingsStore((s) => s.setUseTranslationCache);
  const setEnableVlmContext = useSettingsStore((s) => s.setEnableVlmContext);
  const setVlmMaxCueChars = useSettingsStore((s) => s.setVlmMaxCueChars);
  const setSecondPassReview = useSettingsStore((s) => s.setSecondPassReview);
  const setSpeakerPrepass = useSettingsStore((s) => s.setSpeakerPrepass);
  const storedEndpoints = useSettingsStore((s) => s.endpoints);
  const storedApiKeys = useSettingsStore((s) => s.apiKeys);
  const setArabicFontName = useSettingsStore((s) => s.setArabicFontName);
  const linkedWork = useWorksStore((s) => s.linkedWork);
  const openStudio = useWorksStore((s) => s.openStudio);
  const openResearch = useWorksStore((s) => s.openResearch);
  const setAvailableModels = useSettingsStore((s) => s.setAvailableModels);
  const setAvailableModelDetails = useSettingsStore((s) => s.setAvailableModelDetails);
  const setIsLoadingModels = useSettingsStore((s) => s.setIsLoadingModels);
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);

  const currentProject = useProjectStore((s) => s.currentProject);
  const detectedSourceLang = useProjectStore((s) => s.detectedSourceLang);
  const cues = useProjectStore((s) => s.cues);
  const selectedCueIds = useProjectStore((s) => s.selectedCueIds);
  const activeJob = useProjectStore((s) => s.activeJob);
  const setActiveJob = useProjectStore((s) => s.setActiveJob);
  const setGridFilterMode = useProjectStore((s) => s.setGridFilterMode);
  const speakerClassifyProgress = useProjectStore((s) => s.speakerClassifyProgress);
  const openSpeakerReviewModal = useProjectStore((s) => s.openSpeakerReviewModal);
  const lastPrepassSummary = useProjectStore((s) => s.lastPrepassSummary);
  const lastReviewSummary = useProjectStore((s) => s.lastReviewSummary);
  const setReviewDiffModalOpen = useProjectStore((s) => s.setReviewDiffModalOpen);
  const speakerStats = useMemo(() => computeCueLabelStats(cues), [cues]);
  const isSpeakerClassifyRunning = Boolean(
    currentProject &&
      speakerClassifyProgress?.project_id === currentProject.id &&
      (speakerClassifyProgress.status === 'started' || speakerClassifyProgress.status === 'running')
  );
  const isTranslating = activeJob?.status === 'running';
  const isTranslateGemma = /translategemma|translate-gemma/i.test(config.model || '');
  const activePresetId = (config.translation_preset && config.translation_preset !== 'auto'
    ? config.translation_preset
    : 'custom');
  const isCustomPreset = activePresetId === 'custom';
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [showLocalOptions, setShowLocalOptions] = useState(false);

  useEffect(() => {
    hydratePresetsAndSettings();
  }, []);

  const [estimate, setEstimate] = useState<{
    cues_count: number;
    total_tokens: number;
    estimated_cost_usd: number;
    is_free: boolean;
  } | null>(null);

  const [isEstimating, setIsEstimating] = useState(false);
  const requestSeqRef = useRef(0);

  const refreshModels = async (showErrorToast = false) => {
    const seq = ++requestSeqRef.current;
    setIsLoadingModels(true);
    const taskId = showErrorToast ? createTaskId('models') : null;
    if (taskId) {
      useTaskStore.getState().startTask({
        id: taskId,
        kind: 'ai_models',
        title: t('aiFetchingModelsTitle'),
        stage: t('aiConnectingTo', { provider: config.provider }),
        percent: null,
        mode: 'background',
        cancellable: false,
      });
    }
    try {
      const res = await api.getModels(config.provider, config.endpoint_url, config.api_key);
      if (seq !== requestSeqRef.current) return;
      if (res.models && res.models.length > 0) {
        setAvailableModels(res.models);
        setAvailableModelDetails(res.model_details || []);
        if (!res.models.includes(config.model)) {
          const loadedFirst = res.model_details?.find((d) => d.loaded && d.id)?.id;
          setModel(loadedFirst || res.models[0]);
        }
        if (taskId) useTaskStore.getState().completeTask(taskId, t('aiModelsFound', { count: res.models.length }), 900);
      } else {
        setAvailableModels([]);
        setAvailableModelDetails([]);
        if (taskId) useTaskStore.getState().dismissTask(taskId);
        const hasConfiguredKey = Boolean(config.api_key?.trim());
        if (res.error && (showErrorToast || (hasConfiguredKey && /401|403|token|auth/i.test(res.error)))) {
          useToastStore.getState().addToast('warning', res.error);
        }
      }
    } catch (err: any) {
      if (seq !== requestSeqRef.current) return;
      setAvailableModels([]);
      setAvailableModelDetails([]);
      if (taskId) useTaskStore.getState().failTask(taskId, formatUserError(err));
      if (showErrorToast) {
        useToastStore.getState().addToast('warning', formatUserError(err));
      }
    } finally {
      if (seq === requestSeqRef.current) {
        setIsLoadingModels(false);
      }
    }
  };

  useEffect(() => {
    refreshModels(false);
  }, [config.provider, config.endpoint_url, config.api_key]);

  useEffect(() => {
    setEstimate(null);
  }, [config.provider, config.model, selectedCueIds]);

  const handleEstimate = async () => {
    if (!currentProject) return;
    setIsEstimating(true);
    try {
      const est = await api.estimateTokensCost(currentProject.id, {
        ...config,
        selected_cue_ids: selectedCueIds.length > 0 ? selectedCueIds : undefined,
      });
      setEstimate(est);
    } catch (e: any) {
      useToastStore.getState().addToast('error', formatUserError(e));
    } finally {
      setIsEstimating(false);
    }
  };

  const rawBreakdownSourceLang =
    currentProject?.source_lang || config.source_lang || 'English';
  const resolvedBreakdownSourceLang =
    isAutoLanguage(rawBreakdownSourceLang) && detectedSourceLang
      ? detectedSourceLang
      : rawBreakdownSourceLang;
  const effectiveBreakdownSourceLang = isAutoLanguage(resolvedBreakdownSourceLang)
    ? 'English'
    : resolvedBreakdownSourceLang;
  const effectiveBreakdownTargetLang =
    currentProject?.target_lang || config.target_lang || 'Arabic';

  const breakdown = useMemo(
    () =>
      computeTranslationBreakdown(
        cues,
        currentProject?.glossary,
        config.skip_songs ?? true,
        Boolean(config.skip_signs),
        effectiveBreakdownTargetLang,
        effectiveBreakdownSourceLang
      ),
    [
      cues,
      currentProject?.glossary,
      config.skip_songs,
      config.skip_signs,
      effectiveBreakdownTargetLang,
      effectiveBreakdownSourceLang,
      detectedSourceLang,
    ]
  );

  const incompleteCueIds = breakdown.untranslatedIds;

  const handleRetryIncomplete = async () => {
    if (!currentProject || incompleteCueIds.length === 0) return;
    try {
      const job = await api.startTranslation(currentProject.id, {
        ...config,
        selected_cue_ids: incompleteCueIds,
      });
      setActiveJob(job);
    } catch (e: any) {
      useToastStore.getState().addToast('error', t('aiRetryRemainingFailed', { error: formatUserError(e) }));
    }
  };

  const handleStart = async (selectedOnly = false) => {
    if (!currentProject) return;
    try {
      const job = await api.startTranslation(currentProject.id, {
        ...config,
        selected_cue_ids: selectedOnly && selectedCueIds.length > 0 ? selectedCueIds : undefined,
      });
      setActiveJob(job);
    } catch (e: any) {
      useToastStore.getState().addToast('error', t('aiStartTranslationFailed', { error: formatUserError(e) }));
    }
  };

  return (
    <div className="flex flex-col h-full bg-studio-surface p-4 text-xs text-studio-primary gap-4 overflow-y-auto overflow-x-hidden select-none">
      {/* Linked Permanent Work Archive Badge */}
      <div className="bg-studio-canvas border border-accent-primary/35 rounded-panel p-2.5 flex items-center justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-1.5 text-xs font-semibold text-studio-primary">
            <BookMarked className="w-3.5 h-3.5 text-accent-primary shrink-0" />
            <span className="truncate">
              {linkedWork
                ? (linkedWork.arabic_title || linkedWork.canonical_title)
                : t('aiNoLinkedWork')}
            </span>
          </div>
          {linkedWork && (
            <p className="text-[11px] text-studio-secondary mt-0.5 tabular-nums">
              {t('aiLinkedWorkSummary', { chars: linkedWork.characters.length, terms: linkedWork.terms.length })}
            </p>
          )}
        </div>
        <button
          type="button"
          onClick={() => (linkedWork ? openStudio(linkedWork.id) : openResearch(null))}
          className="px-2.5 py-1.5 min-h-[44px] sm:min-h-0 rounded-control bg-accent-soft hover:bg-accent-primary/25 border border-accent-primary/40 text-accent-primary text-[11px] font-bold shrink-0 transition-colors"
        >
          {linkedWork ? t('aiEditWork') : t('aiSearchLinkWork')}
        </button>
      </div>

      {/* Provider Selector Module */}
      <AIProviderSelector onRefreshModels={() => refreshModels(true)} />

      {/* Source & Target Language Selector Bar */}
      <LanguageSelectorBar
        sourceLang={config.source_lang}
        targetLang={config.target_lang}
        onChangeSource={setSourceLang}
        onChangeTarget={setTargetLang}
        onSwap={swapLanguages}
        detectedLang={detectedSourceLang}
        disabled={isTranslating}
        compact
      />

      {/* Translation Preset Selector */}
      <div className="flex flex-col gap-2 bg-studio-canvas p-2.5 rounded-panel border border-studio-border">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-semibold text-studio-primary flex items-center gap-1.5">
            <Sparkles className="w-3.5 h-3.5 text-accent-primary" />
            <span>{t('translationPresetLabel')}</span>
          </span>
          {isTranslating && (
            <span className="text-[11px] px-1.5 py-0.5 rounded-badge bg-status-warning/15 border border-status-warning/40 text-status-warning">
              {t('presetLockedRunning')}
            </span>
          )}
        </div>
        <div className="grid grid-cols-2 gap-1.5">
          {presets.map((p) => {
            const isActive = activePresetId === p.id;
            const label = locale === 'ar' ? p.label_ar : p.label_en;
            const badgeSize = p.id === 'custom' ? config.batch_size : (p.batch_size ?? config.batch_size);
            return (
              <button
                key={p.id}
                type="button"
                disabled={isTranslating}
                onClick={() => setTranslationPreset(p.id)}
                title={locale === 'ar' ? p.description_ar : p.description_en}
                className={`flex items-center justify-between gap-1 px-2 py-1.5 min-h-[44px] sm:min-h-0 rounded-control border text-[11px] transition-colors disabled:opacity-50 disabled:cursor-not-allowed ${
                  isActive
                    ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                    : 'bg-studio-elevated border-studio-border text-studio-primary hover:bg-studio-hover'
                } ${p.id === 'custom' ? 'col-span-2' : ''}`}
              >
                <span className="truncate">{label}</span>
                <span dir="ltr" className="text-[11px] font-mono tabular-nums px-1.5 py-0.5 rounded-badge bg-studio-canvas/80 text-studio-secondary shrink-0 ltr-isolated">
                  {t('batchBadgePrefix')} {badgeSize}
                </span>
              </button>
            );
          })}
        </div>
        {!isCustomPreset && (
          <div className="flex flex-wrap items-center justify-between gap-2 pt-1.5 mt-0.5 border-t border-studio-border-subtle">
            <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[11px] text-studio-secondary tabular-nums min-w-0">
              <span>
                {t('presetSummaryBatch')}{' '}
                <span dir="ltr" className="font-mono text-studio-primary font-semibold ltr-isolated">
                  {config.batch_size}
                </span>
              </span>
              <span className="text-studio-muted">·</span>
              <span>
                {t('presetSummaryCtx')}{' '}
                <span dir="ltr" className="font-mono text-studio-primary font-semibold ltr-isolated">
                  {config.context_prev_count ?? 0}/{config.context_next_count ?? 0}
                </span>
              </span>
              <span className="text-studio-muted">·</span>
              <span>
                {t('presetSummaryTemp')}{' '}
                <span dir="ltr" className="font-mono text-studio-primary font-semibold ltr-isolated">
                  {config.temperature}
                </span>
              </span>
            </div>
            <button
              type="button"
              disabled={isTranslating}
              onClick={() => setTranslationPreset('custom')}
              className="px-2 py-0.5 rounded-badge bg-accent-indigo-soft hover:bg-accent-indigo/25 border border-accent-indigo/35 text-accent-indigo text-[11px] font-semibold shrink-0 transition-colors disabled:opacity-50"
            >
              {t('presetCustomizeBtn')}
            </button>
          </div>
        )}
      </div>

      {/* Custom Manual Controls (Revealed only when Custom preset is active) */}
      {isCustomPreset && (
        <div className="flex flex-col gap-3 bg-studio-canvas p-3 rounded-panel border border-accent-primary/30 transition-all duration-200">
          {/* Batch Size Quick Pills + Input */}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-xs font-semibold text-studio-primary">{t('batchSizeLabel')}</span>
            <div className="flex flex-wrap items-center gap-1">
              {[1, 5, 8, 15, 25].map((preset) => (
                <button
                  key={preset}
                  type="button"
                  dir="ltr"
                  disabled={isTranslating}
                  onClick={() => setBatchSize(preset)}
                  className={`px-2 py-1 min-h-[36px] sm:min-h-0 rounded-control text-[11px] font-mono tabular-nums ltr-isolated border transition-colors disabled:opacity-50 ${
                    config.batch_size === preset
                      ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                      : 'bg-studio-elevated border-studio-border text-studio-secondary hover:bg-studio-hover hover:text-studio-primary'
                  }`}
                >
                  {preset}
                </button>
              ))}
              <input
                type="number"
                dir="ltr"
                min={1}
                max={50}
                step={1}
                disabled={isTranslating}
                value={config.batch_size}
                onChange={(e) => setBatchSize(Math.max(1, Math.min(50, parseInt(e.target.value, 10) || 1)))}
                aria-label={t('batchSizeLabel')}
                className="w-14 bg-studio-elevated border border-studio-border rounded-control px-1.5 py-1 text-center font-mono tabular-nums text-xs text-accent-primary outline-none focus:border-accent-primary ltr-isolated disabled:opacity-50"
              />
            </div>
          </div>
          {isTranslateGemma && config.batch_size > 3 && (
            <div className="text-[11px] text-status-warning bg-status-warning/10 border border-status-warning/35 rounded-control px-2.5 py-1.5 leading-relaxed">
              💡 {t('translateGemmaBatchTip')}
            </div>
          )}

          {/* Concurrency & Temperature */}
          <div className="grid grid-cols-2 gap-3 pt-2 border-t border-studio-border-subtle">
            <div>
              <div className="flex justify-between text-[11px] text-studio-secondary mb-1">
                <span>{t('aiWorkersLabel')}</span>
                <span dir="ltr" className="font-mono tabular-nums text-accent-primary ltr-isolated">{config.concurrency}</span>
              </div>
              <input
                type="range"
                min={1}
                max={10}
                disabled={isTranslating}
                value={config.concurrency}
                onChange={(e) => setConcurrency(parseInt(e.target.value, 10))}
                aria-label={t('aiWorkersLabel')}
                className="w-full accent-accent-primary cursor-pointer disabled:opacity-50"
              />
            </div>
            <div title={t('modelTemperatureTooltip')}>
              <div className="flex justify-between items-center gap-1 text-[11px] text-studio-secondary mb-1">
                <span className="inline-flex items-center gap-1 cursor-help truncate">
                  <span className="truncate">{t('modelTemperatureLabel')}</span>
                  <Info className="w-3 h-3 text-studio-muted shrink-0" aria-hidden="true" />
                </span>
                <span dir="ltr" className="font-mono tabular-nums text-accent-primary ltr-isolated">{config.temperature}</span>
              </div>
              <input
                type="range"
                min={0.0}
                max={1.0}
                step={0.05}
                disabled={isTranslating}
                value={config.temperature}
                onChange={(e) => setTemperature(parseFloat(e.target.value))}
                aria-label={t('modelTemperatureLabel')}
                className="w-full accent-accent-primary cursor-pointer disabled:opacity-50"
              />
            </div>
          </div>

          {/* Sliding Context Window Control */}
          <div className="flex flex-col gap-1.5 pt-2 border-t border-studio-border-subtle">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-semibold text-studio-primary">{t('aiPrevContextLines')}</span>
              <div className="flex items-center gap-1">
                {[0, 3, 4, 5].map((cnt) => (
                  <button
                    key={cnt}
                    type="button"
                    dir="ltr"
                    disabled={isTranslating}
                    onClick={() => setContextPrevCount(cnt)}
                    className={`px-2 py-1 min-h-[36px] sm:min-h-0 rounded-control text-[11px] font-mono tabular-nums ltr-isolated border transition-colors disabled:opacity-50 ${
                      (config.context_prev_count ?? 4) === cnt
                        ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                        : 'bg-studio-elevated border-studio-border text-studio-secondary hover:bg-studio-hover hover:text-studio-primary'
                    }`}
                  >
                    {cnt}
                  </button>
                ))}
              </div>
            </div>
            <input
              type="range"
              min={0}
              max={8}
              step={1}
              disabled={isTranslating}
              value={Math.min(8, config.context_prev_count ?? 4)}
              onChange={(e) => setContextPrevCount(parseInt(e.target.value, 10))}
              className="w-full accent-accent-primary cursor-pointer disabled:opacity-50"
            />
            <span className="text-[11px] text-studio-secondary">
              {t('aiPrevContextHint', { count: config.context_prev_count ?? 4 })}
            </span>
          </div>

          {/* Advanced Sampling Controls (Collapsible inside Custom card) */}
          <div className="border border-studio-border rounded-control overflow-hidden bg-studio-surface/60">
            <button
              type="button"
              onClick={() => setShowAdvanced(!showAdvanced)}
              aria-expanded={showAdvanced}
              className="w-full flex items-center justify-between px-2.5 py-2 min-h-[40px] sm:min-h-0 text-start hover:bg-studio-hover transition-colors"
            >
              <div className="flex items-center gap-1.5 text-xs font-medium text-studio-primary">
                <Sliders className="w-3.5 h-3.5 text-accent-indigo" />
                <span>{t('aiAdvancedSampling')}</span>
              </div>
              <ChevronDown
                className={`w-3.5 h-3.5 text-studio-secondary transition-transform duration-150 ${
                  showAdvanced ? '' : '-rotate-90 rtl:rotate-90'
                }`}
              />
            </button>

            {showAdvanced && (
              <div className="p-2.5 pt-2 flex flex-col gap-2 border-t border-studio-border-subtle">
                <div className="grid grid-cols-3 gap-2">
                  <div>
                    <div className="flex justify-between text-[11px] text-studio-secondary mb-0.5">
                      <span>{t('aiRepeatPenaltyLabel')}</span>
                      <span dir="ltr" className="font-mono tabular-nums text-accent-primary ltr-isolated">{config.repeat_penalty ?? 1.18}</span>
                    </div>
                    <input
                      type="range"
                      min={1.0}
                      max={1.5}
                      step={0.02}
                      value={config.repeat_penalty ?? 1.18}
                      onChange={(e) => setRepeatPenalty(parseFloat(e.target.value))}
                      aria-label={t('aiRepeatPenaltyLabel')}
                      className="w-full accent-accent-primary cursor-pointer"
                    />
                  </div>
                  <div>
                    <div className="flex justify-between text-[11px] text-studio-secondary mb-0.5">
                      <span>{t('aiTopPLabel')}</span>
                      <span dir="ltr" className="font-mono tabular-nums text-accent-primary ltr-isolated">{config.top_p ?? 0.85}</span>
                    </div>
                    <input
                      type="range"
                      min={0.1}
                      max={1.0}
                      step={0.05}
                      value={config.top_p ?? 0.85}
                      onChange={(e) => setTopP(parseFloat(e.target.value))}
                      aria-label={t('aiTopPLabel')}
                      className="w-full accent-accent-primary cursor-pointer"
                    />
                  </div>
                  <div>
                    <div className="flex justify-between text-[11px] text-studio-secondary mb-0.5">
                      <span>{t('aiMinPLabel')}</span>
                      <span dir="ltr" className="font-mono tabular-nums text-accent-primary ltr-isolated">{config.min_p ?? 0.05}</span>
                    </div>
                    <input
                      type="range"
                      min={0.01}
                      max={0.2}
                      step={0.01}
                      value={config.min_p ?? 0.05}
                      onChange={(e) => setMinP(parseFloat(e.target.value))}
                      aria-label={t('aiMinPLabel')}
                      className="w-full accent-accent-primary cursor-pointer"
                    />
                  </div>
                </div>

                <div className="text-[11px] text-status-success bg-status-success/10 border border-status-success/25 rounded-control p-2 leading-relaxed">
                  {t('aiQuantTip')}
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Style Preset */}
      <div>
        <label className="text-xs text-studio-secondary mb-1 block">{t('aiStylePresetLabel')}</label>
        <select
          value={config.style_preset}
          onChange={(e) => setStylePreset(e.target.value as any)}
          className="w-full bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-studio-primary outline-none focus:border-accent-primary"
        >
          <option value="faithful_source">{t('aiStyleFaithful')}</option>
          <option value="modern_standard_arabic">{t('aiStyleModernStandard')}</option>
          <option value="cinematic">{t('aiStyleCinematic')}</option>
          <option value="anime_casual">{t('aiStyleAnimeCasual')}</option>
          <option value="documentary">{t('aiStyleDocumentary')}</option>
          <option value="custom">{t('aiStyleCustom')}</option>
        </select>
        {config.style_preset === 'custom' && (
          <textarea
            rows={3}
            value={config.custom_system_prompt || ''}
            onChange={(e) => setCustomSystemPrompt(e.target.value)}
            placeholder={t('aiStyleCustomPlaceholder')}
            className="mt-2 w-full bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-accent-primary"
          />
        )}
      </div>

      {/* Single-Project Filtering & BiDi Toggles */}
      <div className="grid grid-cols-2 gap-1.5 bg-studio-canvas p-2.5 rounded-panel border border-studio-border text-xs">
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={Boolean(config.skip_signs)}
            onChange={(e) => setSkipSigns(e.target.checked)}
            className="accent-accent-primary"
          />
          <span>{t('aiSkipSigns')}</span>
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer" title={t('aiSkipSongsTitle')}>
          <input
            type="checkbox"
            checked={config.skip_songs ?? true}
            onChange={(e) => setSkipSongs(e.target.checked)}
            className="accent-accent-primary"
          />
          <span>{t('aiSkipSongs')}</span>
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={Boolean(config.bidi_rlm_anchor)}
            onChange={(e) => setBidiRlmAnchor(e.target.checked)}
            className="accent-accent-primary"
          />
          <span>{t('aiBidiRlm')}</span>
        </label>
        <label className="flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            checked={config.use_translation_cache ?? true}
            onChange={(e) => setUseTranslationCache(e.target.checked)}
            className="accent-accent-primary"
          />
          <span>{t('aiUseTm')}</span>
        </label>
        <div className="col-span-2 flex items-center justify-between gap-2 pt-1.5 mt-0.5 border-t border-studio-border-subtle">
          <span className="text-studio-secondary shrink-0">{t('aiArabicFontLabel')}</span>
          <div className="flex items-center gap-1 min-w-0">
            <select
              value={config.arabic_font_name || DEFAULT_ARABIC_FONT}
              onChange={(e) => {
                setArabicFontName(e.target.value);
                usePlayerStore.getState().setArabicFont(e.target.value);
              }}
              className="bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-[11px] text-studio-primary outline-none focus:border-accent-primary max-w-[165px]"
            >
              <option value={SOURCE_DEFAULT_FONT}>{t('aiSourceDefaultFontOption')}</option>
              {ARABIC_FONTS.map((f) => (
                <option key={f.id} value={f.id}>
                  {locale === 'ar' ? f.nameAr : f.id}{f.recommended ? t('aiDefaultBadge') : ''}
                </option>
              ))}
            </select>
            <button
              type="button"
              onClick={() => setIsFontBrowserOpen(true)}
              className="p-1.5 min-h-[36px] min-w-[36px] sm:min-h-0 sm:min-w-0 flex items-center justify-center rounded-control bg-accent-soft hover:bg-accent-primary/25 border border-accent-primary/40 text-accent-primary shrink-0 transition-colors"
              title={t('aiOpenFontBrowserTitle')}
            >
              <Type className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
        {isFontBrowserOpen && (
          <Suspense fallback={null}>
            <FontBrowserModal
              isOpen={isFontBrowserOpen}
              onClose={() => setIsFontBrowserOpen(false)}
              currentFont={config.arabic_font_name || DEFAULT_ARABIC_FONT}
              onApply={(fontId) => {
                setArabicFontName(fontId);
                usePlayerStore.getState().setArabicFont(fontId);
              }}
              sourceHeaderFonts={listAssHeaderFonts(currentProject?.raw_ass_header)}
            />
          </Suspense>
        )}
      </div>

      {/* Speaker Pre-Pass Before Translation (Off by Default) */}
      <div className="flex flex-col gap-2 bg-studio-canvas p-2.5 rounded-panel border border-studio-border">
        <label className="flex items-center justify-between gap-2 cursor-pointer">
          <div className="flex items-center gap-1.5 min-w-0">
            <Users className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
            <span className="text-xs font-semibold text-studio-primary truncate">
              {t('prepassBeforeTranslateTitle')}
            </span>
          </div>
          <input
            type="checkbox"
            disabled={isTranslating}
            checked={Boolean(config.speaker_prepass?.enabled)}
            onChange={(e) => setSpeakerPrepass({ enabled: e.target.checked })}
            className="rounded border-studio-border bg-studio-elevated accent-cyan-500 cursor-pointer w-4 h-4 shrink-0 disabled:opacity-50"
          />
        </label>
        <p className="text-[11px] text-studio-secondary leading-relaxed">
          {t('prepassBeforeTranslateDesc')}
        </p>
        {config.speaker_prepass?.enabled && (
          <div className="flex flex-col gap-2 pt-1.5 border-t border-studio-border-subtle text-xs">
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                disabled={isTranslating}
                checked={Boolean(config.speaker_prepass.pause_on_low_confidence)}
                onChange={(e) => setSpeakerPrepass({ pause_on_low_confidence: e.target.checked })}
                className="accent-cyan-500"
              />
              <span className="text-studio-primary">{t('prepassPauseLowConfidence')}</span>
            </label>
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                disabled={isTranslating}
                checked={Boolean(config.speaker_prepass.overwrite_existing)}
                onChange={(e) => setSpeakerPrepass({ overwrite_existing: e.target.checked })}
                className="accent-cyan-500"
              />
              <span className="text-studio-primary">{t('prepassOverwriteExisting')}</span>
            </label>
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                disabled={isTranslating}
                checked={Boolean(config.speaker_prepass.model_override)}
                onChange={(e) => {
                  if (e.target.checked) {
                    const p = config.provider;
                    setSpeakerPrepass({
                      model_override: {
                        provider: p,
                        model: config.model,
                        endpoint_url: (storedEndpoints[p] || config.endpoint_url || '').trim() || undefined,
                        api_key: (storedApiKeys[p] || config.api_key || '').trim() || undefined,
                      },
                    });
                  } else {
                    setSpeakerPrepass({ model_override: null });
                  }
                }}
                className="accent-cyan-500"
              />
              <span className="text-studio-primary">{t('prepassSeparateModel')}</span>
            </label>
            {config.speaker_prepass.model_override && (
              <div className="grid grid-cols-1 gap-1.5 pt-1">
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-studio-secondary">{t('prepassProvider')}</span>
                  <select
                    disabled={isTranslating}
                    value={config.speaker_prepass.model_override.provider || config.provider}
                    onChange={(e) => {
                      const nextProvider = e.target.value as typeof config.provider;
                      setSpeakerPrepass({
                        model_override: {
                          ...config.speaker_prepass?.model_override,
                          provider: nextProvider,
                          endpoint_url: (storedEndpoints[nextProvider] || '').trim() || undefined,
                          api_key: (storedApiKeys[nextProvider] || '').trim() || undefined,
                        },
                      });
                    }}
                    className="bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-xs text-studio-primary outline-none focus:border-cyan-500"
                  >
                    <option value="ollama">Ollama</option>
                    <option value="lmstudio">LM Studio</option>
                    <option value="llamacpp">llama.cpp</option>
                    <option value="vllm">vLLM</option>
                    <option value="embedded">{t('providerEmbeddedShort')}</option>
                    <option value="openai">OpenAI</option>
                    <option value="gemini">Gemini</option>
                    <option value="claude">Claude</option>
                    <option value="deepseek">DeepSeek</option>
                    <option value="groq">Groq</option>
                    <option value="openrouter">OpenRouter</option>
                  </select>
                </label>
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-studio-secondary">{t('prepassModel')}</span>
                  <input
                    type="text"
                    disabled={isTranslating}
                    value={config.speaker_prepass.model_override.model || ''}
                    onChange={(e) =>
                      setSpeakerPrepass({
                        model_override: {
                          ...config.speaker_prepass?.model_override,
                          model: e.target.value,
                        },
                      })
                    }
                    placeholder={config.model}
                    className="bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-xs text-studio-primary font-mono outline-none focus:border-cyan-500"
                  />
                </label>
              </div>
            )}
          </div>
        )}
        {lastPrepassSummary && lastPrepassSummary.low_confidence_cues > 0 && (
          <div className="flex items-center gap-1.5 pt-1">
            <button
              type="button"
              onClick={() => openSpeakerReviewModal('unknown')}
              className="flex-1 py-1.5 rounded-control text-xs font-medium border border-amber-700/60 bg-amber-950/40 text-amber-200 hover:bg-amber-900/50 transition-colors"
            >
              {t('prepassReviewLowConfidenceBtn', { count: lastPrepassSummary.low_confidence_cues })}
            </button>
            {activeJob?.status === 'paused' && activeJob.prepass_summary?.paused_for_review && (
              <button
                type="button"
                onClick={() => {
                  api.resumeTranslation(activeJob.id).catch(() => {});
                }}
                className="px-2.5 py-1.5 rounded-control text-xs font-semibold bg-cyan-600 hover:bg-cyan-500 text-white transition-colors"
              >
                {t('prepassProceedBtn')}
              </button>
            )}
          </div>
        )}
      </div>

      {/* Second-Pass Review (Off by Default) */}
      <div className="flex flex-col gap-2 bg-studio-canvas p-2.5 rounded-panel border border-studio-border">
        <label className="flex items-center justify-between gap-2 cursor-pointer">
          <div className="flex items-center gap-1.5 min-w-0">
            <Sparkles className="w-3.5 h-3.5 text-violet-400 shrink-0" />
            <span className="text-xs font-semibold text-studio-primary truncate">
              {t('reviewPassTitle')}
            </span>
          </div>
          <input
            type="checkbox"
            disabled={isTranslating}
            checked={Boolean(config.second_pass_review?.enabled)}
            onChange={(e) => setSecondPassReview({ enabled: e.target.checked })}
            className="rounded border-studio-border bg-studio-elevated accent-violet-500 cursor-pointer w-4 h-4 shrink-0 disabled:opacity-50"
          />
        </label>
        <p className="text-[11px] text-studio-secondary leading-relaxed">
          {t('reviewPassDesc')}
        </p>
        {config.second_pass_review?.enabled && (
          <div className="flex flex-col gap-2 pt-1.5 border-t border-studio-border-subtle text-xs">
            <label className="flex items-center justify-between gap-2">
              <span className="text-studio-secondary">{t('reviewPassChunkSize')}</span>
              <input
                type="number"
                min={20}
                max={30}
                disabled={isTranslating}
                value={config.second_pass_review.chunk_size ?? 25}
                onChange={(e) => setSecondPassReview({ chunk_size: Number(e.target.value) })}
                className="w-20 bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-xs text-studio-primary font-mono text-center outline-none focus:border-violet-500"
              />
            </label>
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                disabled={isTranslating}
                checked={Boolean(config.second_pass_review.flagged_only)}
                onChange={(e) => setSecondPassReview({ flagged_only: e.target.checked })}
                className="accent-violet-500"
              />
              <span className="text-studio-primary">{t('reviewPassFlaggedOnly')}</span>
            </label>
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                disabled={isTranslating}
                checked={Boolean(config.second_pass_review.model_override)}
                onChange={(e) => {
                  if (e.target.checked) {
                    const p = config.provider;
                    setSecondPassReview({
                      model_override: {
                        provider: p,
                        model: config.model,
                        endpoint_url: (storedEndpoints[p] || config.endpoint_url || '').trim() || undefined,
                        api_key: (storedApiKeys[p] || config.api_key || '').trim() || undefined,
                      },
                    });
                  } else {
                    setSecondPassReview({ model_override: null });
                  }
                }}
                className="accent-violet-500"
              />
              <span className="text-studio-primary">{t('reviewPassSeparateModel')}</span>
            </label>
            {config.second_pass_review.model_override && (
              <div className="grid grid-cols-1 gap-1.5 pt-1">
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-studio-secondary">{t('reviewPassProvider')}</span>
                  <select
                    disabled={isTranslating}
                    value={config.second_pass_review.model_override.provider || config.provider}
                    onChange={(e) => {
                      const nextProvider = e.target.value as typeof config.provider;
                      setSecondPassReview({
                        model_override: {
                          ...config.second_pass_review?.model_override,
                          provider: nextProvider,
                          endpoint_url: (storedEndpoints[nextProvider] || '').trim() || undefined,
                          api_key: (storedApiKeys[nextProvider] || '').trim() || undefined,
                        },
                      });
                    }}
                    className="bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-xs text-studio-primary outline-none focus:border-violet-500"
                  >
                    <option value="ollama">Ollama</option>
                    <option value="lmstudio">LM Studio</option>
                    <option value="llamacpp">llama.cpp</option>
                    <option value="vllm">vLLM</option>
                    <option value="embedded">{t('providerEmbeddedShort')}</option>
                    <option value="openai">OpenAI</option>
                    <option value="gemini">Gemini</option>
                    <option value="claude">Claude</option>
                    <option value="deepseek">DeepSeek</option>
                    <option value="groq">Groq</option>
                    <option value="openrouter">OpenRouter</option>
                  </select>
                </label>
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] text-studio-secondary">{t('reviewPassModel')}</span>
                  <input
                    type="text"
                    disabled={isTranslating}
                    value={config.second_pass_review.model_override.model || ''}
                    onChange={(e) =>
                      setSecondPassReview({
                        model_override: {
                          ...config.second_pass_review?.model_override,
                          model: e.target.value,
                        },
                      })
                    }
                    placeholder={config.model}
                    className="bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-xs text-studio-primary font-mono outline-none focus:border-violet-500"
                  />
                </label>
              </div>
            )}
          </div>
        )}
        {lastReviewSummary && lastReviewSummary.patched_cues > 0 && (
          <button
            type="button"
            onClick={() => setReviewDiffModalOpen(true)}
            className="w-full py-1.5 rounded-control text-xs font-medium border border-violet-700/60 bg-violet-950/40 text-violet-200 hover:bg-violet-900/50 transition-colors"
          >
            {t('reviewPassOpenDiff', { count: lastReviewSummary.patched_cues })}
          </button>
        )}
      </div>

      {/* Visual Frame Context (VLM) */}
      <div className="flex flex-col gap-2 bg-studio-canvas p-2.5 rounded-panel border border-studio-border">
        <label className="flex items-center justify-between gap-2 cursor-pointer">
          <div className="flex items-center gap-1.5 min-w-0">
            <Eye className="w-3.5 h-3.5 text-accent-primary shrink-0" />
            <span className="text-xs font-semibold text-studio-primary truncate">
              {t('vlmContextToggle')}
            </span>
          </div>
          <input
            type="checkbox"
            disabled={isTranslating}
            checked={Boolean(config.enable_vlm_context)}
            onChange={(e) => setEnableVlmContext(e.target.checked)}
            className="rounded border-studio-border bg-studio-elevated accent-accent-primary cursor-pointer w-4 h-4 shrink-0 disabled:opacity-50"
          />
        </label>
        <p className="text-[11px] text-studio-secondary leading-relaxed">
          {t('vlmContextHint')}
        </p>
        <div className="flex items-center justify-between gap-2 pt-1.5 border-t border-studio-border-subtle">
          <label
            htmlFor="vlm-max-cue-chars"
            className="text-[11px] text-studio-secondary"
          >
            {t('vlmMaxCueCharsLabel')}
          </label>
          <input
            id="vlm-max-cue-chars"
            type="number"
            dir="ltr"
            min={4}
            max={120}
            step={1}
            disabled={isTranslating || !config.enable_vlm_context}
            value={config.vlm_max_cue_chars ?? 32}
            onChange={(e) => {
              const parsed = parseInt(e.target.value, 10);
              setVlmMaxCueChars(Number.isFinite(parsed) ? parsed : 32);
            }}
            className="w-16 bg-studio-elevated border border-studio-border rounded-control px-1.5 py-1 text-center font-mono tabular-nums text-xs text-accent-primary outline-none focus:border-accent-primary ltr-isolated disabled:opacity-45"
          />
        </div>
      </div>

      {/* Local Model Profiles & Ollama Options (Collapsible to keep sidebar uncluttered) */}
      {isLocalProvider && (
        <div className="shrink-0 border border-studio-border rounded-panel overflow-hidden bg-studio-canvas">
          <button
            type="button"
            onClick={() => setShowLocalOptions(!showLocalOptions)}
            aria-expanded={showLocalOptions}
            className="w-full flex items-center justify-between p-2.5 min-h-[40px] sm:min-h-0 text-start hover:bg-studio-hover transition-colors"
          >
            <div className="flex items-center gap-1.5 text-xs font-medium text-studio-primary">
              <Cpu className="w-3.5 h-3.5 text-accent-indigo" />
              <span>{t('aiLocalModelOptions')}</span>
            </div>
            <ChevronDown
              className={`w-3.5 h-3.5 text-studio-secondary transition-transform duration-150 ${
                showLocalOptions ? '' : '-rotate-90 rtl:rotate-90'
              }`}
            />
          </button>

          {showLocalOptions && (
            <div className="p-2.5 pt-2 flex flex-col gap-2.5 border-t border-studio-border-subtle">
              {/* Ollama-specific num_batch & num_ctx controls */}
              {config.provider === 'ollama' && (
                <div className="grid grid-cols-2 gap-2">
                  <div>
                    <label className="text-[11px] text-studio-secondary mb-0.5 block">{t('aiNumBatchLabel')}</label>
                    <select
                      dir="ltr"
                      value={config.local_num_batch ?? 256}
                      onChange={(e) => setLocalNumBatch(parseInt(e.target.value))}
                      className="w-full bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-[11px] font-mono tabular-nums ltr-isolated text-studio-primary outline-none focus:border-accent-primary"
                    >
                      <option value={128}>{t('aiNumBatch128')}</option>
                      <option value={256}>{t('aiNumBatch256')}</option>
                      <option value={512}>{t('aiNumBatch512')}</option>
                      <option value={1024}>{t('aiNumBatch1024')}</option>
                    </select>
                  </div>
                  <div>
                    <label className="text-[11px] text-studio-secondary mb-0.5 block">{t('aiNumCtxLabel')}</label>
                    <select
                      dir="ltr"
                      value={config.local_num_ctx === null || config.local_num_ctx === undefined ? 'auto' : String(config.local_num_ctx)}
                      onChange={(e) => setLocalNumCtx(e.target.value === 'auto' ? null : parseInt(e.target.value))}
                      className="w-full bg-studio-elevated border border-studio-border rounded-control px-2 py-1 text-[11px] font-mono tabular-nums ltr-isolated text-studio-primary outline-none focus:border-accent-primary"
                    >
                      <option value="auto">{t('aiNumCtxAuto')}</option>
                      <option value="2048">{t('aiNumCtx2048')}</option>
                      <option value="4096">{t('aiNumCtx4096')}</option>
                      <option value="8192">{t('aiNumCtx8192')}</option>
                    </select>
                  </div>
                </div>
              )}

              {/* Isolated TranslateGemma Per-Model Profile Selector */}
              <div className={`flex flex-col gap-1.5 ${config.provider === 'ollama' ? 'pt-2 border-t border-studio-border-subtle' : ''}`}>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-[11px] font-medium text-studio-primary">
                    {t('aiTranslateGemmaProfile')}
                  </span>
                  <div className="flex items-center gap-1">
                    {(
                      [
                        { id: 'auto', label: t('aiProfileAuto') },
                        { id: 'enabled', label: t('aiProfileEnabled') },
                        { id: 'disabled', label: t('aiProfileDisabled') },
                      ] as const
                    ).map((opt) => {
                      const activeMode = config.translategemma_fast_profile ?? 'auto';
                      const isActive = activeMode === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          disabled={isTranslating}
                          onClick={() => setTranslateGemmaFastProfile(opt.id)}
                          className={`px-2 py-1 min-h-[36px] sm:min-h-0 rounded-control text-[11px] border transition-colors disabled:opacity-50 ${
                            isActive
                              ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                              : 'bg-studio-elevated border-studio-border text-studio-secondary hover:bg-studio-hover hover:text-studio-primary'
                          }`}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>
                <span className="text-[11px] text-studio-secondary leading-relaxed">
                  {t('aiTranslateGemmaNote')}
                </span>
              </div>

              {/* Isolated Gemma 4 Per-Model Profile Selector */}
              <div className="flex flex-col gap-1.5 pt-2 border-t border-studio-border-subtle">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-[11px] font-medium text-studio-primary">
                    {t('aiGemma4Profile')}
                  </span>
                  <div className="flex items-center gap-1">
                    {(
                      [
                        { id: 'auto', label: t('aiProfileAuto') },
                        { id: 'enabled', label: t('aiProfileEnabled') },
                        { id: 'disabled', label: t('aiProfileDisabled') },
                      ] as const
                    ).map((opt) => {
                      const activeMode = config.gemma4_fast_profile ?? 'auto';
                      const isActive = activeMode === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          disabled={isTranslating}
                          onClick={() => setGemma4FastProfile(opt.id)}
                          className={`px-2 py-1 min-h-[36px] sm:min-h-0 rounded-control text-[11px] border transition-colors disabled:opacity-50 ${
                            isActive
                              ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                              : 'bg-studio-elevated border-studio-border text-studio-secondary hover:bg-studio-hover hover:text-studio-primary'
                          }`}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>
                <span className="text-[11px] text-studio-secondary leading-relaxed">
                  {t('aiGemma4Note')}
                </span>
              </div>

              <div className="text-[11px] text-accent-primary bg-accent-soft border border-accent-primary/30 rounded-control px-2.5 py-1.5 leading-relaxed">
                {t('aiLocalBatchTip')}
              </div>
              {config.concurrency > 1 && (
                <div className="text-[11px] text-status-warning bg-status-warning/10 border border-status-warning/35 rounded-control px-2.5 py-1.5 leading-relaxed">
                  {t('aiConcurrencyWarn', { count: config.concurrency })}
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {/* Custom Batch Instruction */}
      <div>
        <label className="text-xs text-studio-secondary mb-1 block">{t('aiCustomBatchInstLabel')}</label>
        <input
          type="text"
          value={config.custom_instruction || ''}
          onChange={(e) => setCustomInstruction(e.target.value)}
          placeholder={t('aiCustomInstPlaceholder')}
          className="w-full bg-studio-elevated border border-studio-border rounded-control px-2.5 py-1.5 text-studio-primary text-xs outline-none focus:border-accent-primary"
        />
      </div>

      {/* Token & Cost Estimator Card */}
      <div className="bg-studio-canvas p-2.5 rounded-panel border border-studio-border flex flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2">
          <span className="font-semibold text-studio-primary flex items-center gap-1.5">
            <Calculator className="w-3.5 h-3.5 text-accent-primary" />
            <span>{t('aiCostEstimatorTitle')}</span>
          </span>
          <button
            type="button"
            onClick={handleEstimate}
            disabled={isEstimating || !currentProject}
            className="text-[11px] px-2.5 py-1 min-h-[36px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-accent-primary font-medium transition-colors disabled:opacity-50"
          >
            {isEstimating ? t('aiEstimatingBtn') : t('aiCalculateBtn')}
          </button>
        </div>
        {estimate && (
          <div className="grid grid-cols-2 gap-1.5 text-[11px] pt-1.5 border-t border-studio-border-subtle">
            <div>
              <span className="text-studio-secondary">{t('aiTokensColon')}</span>{' '}
              <span dir="ltr" className="font-mono tabular-nums ltr-isolated text-studio-primary">{estimate.total_tokens.toLocaleString()}</span>
            </div>
            <div>
              <span className="text-studio-secondary">{t('aiCostColon')}</span>{' '}
              <span dir="ltr" className="font-mono tabular-nums ltr-isolated text-status-success font-semibold">
                {estimate.is_free ? t('aiFreeLocalCost') : `$${estimate.estimated_cost_usd}`}
              </span>
            </div>
          </div>
        )}
      </div>

      {/* Active Job Progress Card */}
      {activeJob && (
        <AIJobProgressCard
          activeJob={activeJob}
          onPause={async () => {
            try {
              await api.pauseTranslation(activeJob.id);
              setActiveJob({ ...activeJob, status: 'paused' });
            } catch (e: any) {
              useToastStore.getState().addToast('error', formatUserError(e));
            }
          }}
          onResume={async () => {
            try {
              await api.resumeTranslation(activeJob.id);
              setActiveJob({ ...activeJob, status: 'running' });
            } catch (e: any) {
              useToastStore.getState().addToast('error', formatUserError(e));
            }
          }}
          onCancel={async () => {
            try {
              await api.cancelTranslation(activeJob.id);
              setActiveJob({ ...activeJob, status: 'cancelled' });
              useProjectStore.getState().setTranslatingCueIds([], 'clear');
            } catch (e: any) {
              useToastStore.getState().addToast('error', formatUserError(e));
            }
          }}
          onDismiss={() => setActiveJob(null)}
          onRetryUntranslated={handleRetryIncomplete}
          onFilterUntranslated={() => setGridFilterMode('untranslated')}
        />
      )}

      {/* Live Project Translation Breakdown */}
      {currentProject && cues.length > 0 && (
        <div className="grid grid-cols-3 gap-1.5 bg-studio-canvas p-2 rounded-panel border border-studio-border text-center">
          <div className="px-1.5 py-1.5 rounded-control bg-status-success/10 border border-status-success/30 text-status-success">
            <div className="text-[11px] text-studio-secondary">{t('jobActuallyTranslated')}</div>
            <div dir="ltr" className="font-mono font-bold tabular-nums ltr-isolated text-xs">{breakdown.translated}</div>
          </div>
          <div className="px-1.5 py-1.5 rounded-control bg-studio-elevated border border-studio-border text-studio-primary">
            <div className="text-[11px] text-studio-secondary">{t('jobIntentionallySkipped')}</div>
            <div dir="ltr" className="font-mono font-bold tabular-nums ltr-isolated text-xs">{breakdown.skipped}</div>
          </div>
          <button
            type="button"
            onClick={() => setGridFilterMode(breakdown.untranslated > 0 ? 'untranslated' : 'all')}
            title={t('jobShowUntranslatedTitle')}
            className={`px-1.5 py-1.5 rounded-control border transition-colors ${
              breakdown.untranslated > 0
                ? 'bg-status-danger/15 border-status-danger/40 text-status-danger hover:bg-status-danger/20'
                : 'bg-studio-elevated border-studio-border text-studio-secondary'
            }`}
          >
            <div className="text-[11px] text-studio-secondary">{t('jobRemainingUntranslated')}</div>
            <div dir="ltr" className="font-mono font-bold tabular-nums ltr-isolated text-xs">{breakdown.untranslated}</div>
          </button>
        </div>
      )}

      {/* Action Buttons */}
      <div className="flex flex-col gap-2 mt-auto pt-2">
        {/* Compact 1-line Speaker Pre-Pass Status Strip */}
        <div className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-control bg-studio-canvas border border-studio-border text-[11px] min-w-0">
          <div className="flex items-center gap-1.5 min-w-0">
            <Users className="w-3.5 h-3.5 text-accent-primary shrink-0" />
            <span className="font-medium text-studio-primary truncate">
              {t('aiPrePassStripLabel')}
            </span>
            <span
              dir="ltr"
              className={`font-mono tabular-nums ltr-isolated truncate text-[10px] ${
                isSpeakerClassifyRunning
                  ? 'text-accent-primary'
                  : speakerStats.labeled > 0
                    ? 'text-status-success'
                    : 'text-studio-muted'
              }`}
            >
              {isSpeakerClassifyRunning && speakerClassifyProgress
                ? t('aiPrePassRunningStatus', {
                    done: speakerClassifyProgress.completed_chunks,
                    total: speakerClassifyProgress.total_chunks,
                  })
                : speakerStats.labeled > 0
                  ? t('aiPrePassLabeledStatus', {
                      labeled: speakerStats.labeled,
                      total: speakerStats.total,
                    })
                  : t('aiPrePassOptional')}
            </span>
          </div>
          <button
            type="button"
            disabled={!currentProject || cues.length === 0}
            onClick={() => openSpeakerReviewModal('all')}
            className="px-2 py-0.5 rounded-badge bg-studio-elevated hover:bg-studio-hover border border-studio-border text-accent-primary font-semibold text-[11px] shrink-0 transition-colors disabled:opacity-40"
          >
            {t('aiPrePassReviewBtn')}
          </button>
        </div>

        <button
          type="button"
          onClick={() => handleStart(false)}
          disabled={!currentProject || cues.length === 0 || activeJob?.status === 'running'}
          className="w-full py-2.5 min-h-[44px] sm:min-h-0 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-50 text-accent-ink font-bold flex items-center justify-center gap-2 transition-colors text-xs"
        >
          <Zap className="w-4 h-4 fill-current" />
          <span>{t('aiTranslateAllCues', { count: cues.length })}</span>
        </button>

        {selectedCueIds.length > 0 && (
          <button
            type="button"
            onClick={() => handleStart(true)}
            disabled={activeJob?.status === 'running'}
            className="w-full py-2 min-h-[44px] sm:min-h-0 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-accent-primary font-medium flex items-center justify-center gap-2 transition-colors text-xs"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            <span>{t('aiRetranslateSelectedCount', { count: selectedCueIds.length })}</span>
          </button>
        )}

        {incompleteCueIds.length > 0 && incompleteCueIds.length < cues.length && (
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={handleRetryIncomplete}
              disabled={activeJob?.status === 'running'}
              className="flex-1 py-2 min-h-[44px] sm:min-h-0 rounded-control bg-status-warning/15 hover:bg-status-warning/25 disabled:opacity-50 border border-status-warning/40 text-status-warning font-medium flex items-center justify-center gap-2 transition-colors text-xs"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span>{t('aiRetryRemainingCount', { count: incompleteCueIds.length })}</span>
            </button>
            <button
              type="button"
              onClick={() => setGridFilterMode('untranslated')}
              title={t('aiShowRemainingInGridTitle')}
              className="p-2.5 min-h-[44px] min-w-[44px] sm:min-h-0 sm:min-w-0 flex items-center justify-center rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-status-warning transition-colors"
            >
              <Filter className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
      </div>
    </div>
  );
};
