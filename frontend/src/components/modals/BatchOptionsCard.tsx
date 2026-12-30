import React from 'react';
import { Settings2, FolderOpen, Sliders, BookOpen, RefreshCw, BookMarked, Info } from 'lucide-react';
import { BatchOverrides, useBatchStore } from '../../store/batchStore';
import { useI18nStore } from '../../store/i18nStore';
import { StylePreset, WorkSummary } from '../../core/types';
import { LanguageSelectorBar } from '../common/LanguageSelectorBar';

interface ProjectSummary {
  id: string;
  name: string;
}

interface Props {
  outputMode: 'subtitle_only' | 'soft_mux' | 'both';
  setOutputMode: (mode: 'subtitle_only' | 'soft_mux' | 'both') => void;
  continueOnError: boolean;
  setContinueOnError: (val: boolean) => void;
  subFormat: 'ass' | 'srt';
  setSubFormat: (fmt: 'ass' | 'srt') => void;
  outputDir: string;
  setOutputDir: (dir: string) => void;
  onBrowseOutputDir: () => void;
  outputSuffix: string;
  setOutputSuffix: (suffix: string) => void;
  glossaryProjectId: string | null;
  setGlossaryProjectId: (id: string | null) => void;
  projects: ProjectSummary[];
  workId?: string | null;
  setWorkId?: (id: string | null) => void;
  works?: WorkSummary[];
  preserveSourceStyle: boolean;
  setPreserveSourceStyle: (val: boolean) => void;
  bidiRlmAnchor: boolean;
  setBidiRlmAnchor: (val: boolean) => void;
  overrides: BatchOverrides;
  setOverride: <K extends keyof BatchOverrides>(key: K, value: BatchOverrides[K]) => void;
  onSwapLanguages?: () => void;
  canApplyLive?: boolean;
  onApplyLive?: () => void;
}

const BATCH_SIZE_PRESETS = [1, 5, 8, 15, 25];

export const BatchOptionsCard: React.FC<Props> = ({
  outputMode,
  setOutputMode,
  continueOnError,
  setContinueOnError,
  subFormat,
  setSubFormat,
  outputDir,
  setOutputDir,
  onBrowseOutputDir,
  outputSuffix,
  setOutputSuffix,
  glossaryProjectId,
  setGlossaryProjectId,
  projects,
  workId = null,
  setWorkId,
  works = [],
  preserveSourceStyle,
  setPreserveSourceStyle,
  bidiRlmAnchor,
  setBidiRlmAnchor,
  overrides,
  setOverride,
  onSwapLanguages,
  canApplyLive = false,
  onApplyLive,
}) => {
  const t = useI18nStore((s) => s.t);
  const handleSwapLanguages = onSwapLanguages ?? (() => useBatchStore.getState().swapBatchLanguages());

  return (
    <div className="bg-obsidian-card border border-obsidian-border p-4 rounded-panel flex flex-col gap-4">
      <div className="flex items-center justify-between">
        <span className="text-xs font-bold text-studio-primary flex items-center gap-2">
          <Sliders className="w-4 h-4 text-brand-primary" />
          <span>{t('batchTuningHeader')}</span>
        </span>
        {canApplyLive && onApplyLive && (
          <button
            type="button"
            onClick={onApplyLive}
            className="px-2.5 py-1 rounded-control bg-brand-primary hover:bg-brand-hover text-slate-950 text-[11px] font-bold flex items-center gap-1.5 transition-colors"
          >
            <RefreshCw className="w-3 h-3" />
            <span>{t('batchApplyLive')}</span>
          </button>
        )}
      </div>

      {/* Source & Target Language Selector Bar */}
      <LanguageSelectorBar
        sourceLang={overrides.source_lang}
        targetLang={overrides.target_lang}
        onChangeSource={(lang) => setOverride('source_lang', lang)}
        onChangeTarget={(lang) => setOverride('target_lang', lang)}
        onSwap={handleSwapLanguages}
        showAutoPerEpisodeHint
        compact
      />

      {/* Free Batch Tuning Controls: Batch Size (1-100), Workers (1-10), Temperature */}
      <div className="grid grid-cols-1 md:grid-cols-3 gap-3 bg-obsidian-canvas p-3 rounded-lg border border-obsidian-border">
        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between text-[11px] text-studio-secondary">
            <span>{t('batchFreeSizeLabel')}</span>
            <input
              type="number"
              min={1}
              max={50}
              value={overrides.batch_size}
              onChange={(e) => setOverride('batch_size', Math.max(1, Math.min(50, Number(e.target.value) || 1)))}
              aria-label={t('batchFreeSizeLabel')}
              className="w-16 bg-obsidian-hover border border-obsidian-border rounded px-1.5 py-0.5 text-center font-mono text-xs text-brand-primary outline-none ltr-isolated"
            />
          </div>
          <input
            type="range"
            min={1}
            max={50}
            value={Math.min(50, overrides.batch_size)}
            onChange={(e) => setOverride('batch_size', Number(e.target.value))}
            aria-label={t('batchFreeSizeLabel')}
            className="w-full accent-brand-primary cursor-pointer"
          />
          <div className="flex items-center gap-1 flex-wrap">
            {BATCH_SIZE_PRESETS.map((val) => (
              <button
                key={val}
                type="button"
                onClick={() => setOverride('batch_size', val)}
                className={`px-1.5 py-0.5 rounded text-[10px] font-mono border transition-colors ${
                  overrides.batch_size === val
                    ? 'bg-brand-primary/20 border-brand-primary text-brand-primary font-bold'
                    : 'bg-obsidian-hover border-obsidian-border text-studio-secondary hover:text-studio-primary'
                }`}
              >
                {val}
              </button>
            ))}
          </div>
        </div>

        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between text-[11px] text-studio-secondary">
            <span>{t('batchWorkersLabel')}</span>
            <input
              type="number"
              min={1}
              max={10}
              value={overrides.concurrency}
              onChange={(e) => setOverride('concurrency', Math.max(1, Math.min(10, Number(e.target.value) || 1)))}
              aria-label={t('batchWorkersLabel')}
              className="w-14 bg-obsidian-hover border border-obsidian-border rounded px-1.5 py-0.5 text-center font-mono text-xs text-signal-cyan outline-none ltr-isolated"
            />
          </div>
          <input
            type="range"
            min={1}
            max={10}
            value={overrides.concurrency}
            onChange={(e) => setOverride('concurrency', Number(e.target.value))}
            aria-label={t('batchWorkersLabel')}
            className="w-full accent-signal-cyan cursor-pointer"
          />
        </div>

        <div className="flex flex-col gap-1.5" title={t('modelTemperatureTooltip')}>
          <div className="flex items-center justify-between gap-1 text-[11px] text-studio-secondary">
            <span className="inline-flex items-center gap-1 cursor-help truncate">
              <span className="truncate">{t('modelTemperatureLabel')}</span>
              <Info className="w-3 h-3 text-studio-muted shrink-0" aria-hidden="true" />
            </span>
            <span dir="ltr" className="font-mono text-xs text-brand-primary ltr-isolated">{overrides.temperature.toFixed(2)}</span>
          </div>
          <input
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={overrides.temperature}
            onChange={(e) => setOverride('temperature', parseFloat(e.target.value))}
            aria-label={t('modelTemperatureLabel')}
            className="w-full accent-brand-primary cursor-pointer"
          />
          <div className="flex items-center justify-between pt-1 border-t border-obsidian-border/50 text-[10px] text-studio-secondary">
            <span>{t('batchOptPrevContext')}</span>
            <div className="flex items-center gap-1">
              {[0, 3, 4, 5].map((cnt) => (
                <button
                  key={cnt}
                  type="button"
                  onClick={() => setOverride('context_prev_count', cnt)}
                  className={`px-1.5 py-0.5 rounded font-mono border ${
                    (overrides.context_prev_count ?? 4) === cnt
                      ? 'bg-brand-primary/20 border-brand-primary text-brand-primary font-bold'
                      : 'bg-obsidian-hover border-obsidian-border text-studio-secondary hover:text-studio-primary'
                  }`}
                >
                  {cnt}
                </button>
              ))}
            </div>
          </div>
        </div>
      </div>

      {/* Style Preset, Glossary Scope & Custom Instruction */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
        <div className="flex flex-col gap-1">
          <label className="text-[11px] text-studio-secondary">{t('batchStyleLabel')}</label>
          <select
            value={overrides.style_preset}
            onChange={(e) => setOverride('style_preset', e.target.value as StylePreset)}
            className="bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-xs text-studio-primary outline-none"
          >
            <option value="faithful_source">{t('batchOptStyleFaithful')}</option>
            <option value="modern_standard_arabic">{t('batchOptStyleModern')}</option>
            <option value="cinematic">{t('batchOptStyleCinematic')}</option>
            <option value="anime_casual">{t('batchOptStyleAnime')}</option>
            <option value="documentary">{t('batchOptStyleDoc')}</option>
          </select>
        </div>

        <div className="flex flex-col gap-1">
          <label className="text-[11px] text-studio-secondary flex items-center gap-1.5">
            <BookOpen className="w-3 h-3 text-brand-primary" />
            <span>{t('batchGlossaryLabel')}</span>
          </label>
          <select
            value={glossaryProjectId || ''}
            onChange={(e) => setGlossaryProjectId(e.target.value || null)}
            className="bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-xs text-studio-primary outline-none"
          >
            <option value="">{t('batchGlossaryNone')}</option>
            <option value="__all__">{t('batchGlossaryAll')}</option>
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </div>
      </div>

      {/* Permanent Works Archive Selector */}
      {setWorkId && (
        <div className="flex flex-col gap-1">
          <label className="text-[11px] text-studio-secondary flex items-center gap-1.5">
            <BookMarked className="w-3 h-3 text-brand-primary" />
            <span>{t('batchOptArchiveLabel')}</span>
          </label>
          <select
            value={workId || ''}
            onChange={(e) => setWorkId(e.target.value || null)}
            className="bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-xs text-studio-primary outline-none focus:border-brand-primary"
          >
            <option value="">{t('batchOptArchiveAuto')}</option>
            {works.map((w) => (
              <option key={w.id} value={w.id}>
                {t('batchOptArchiveItem', {
                  title: w.arabic_title ? `${w.arabic_title} (${w.canonical_title})` : w.canonical_title,
                  chars: w.character_count,
                  terms: w.term_count,
                })}
              </option>
            ))}
          </select>
        </div>
      )}

      <div className="flex flex-col gap-1">
        <label className="text-[11px] text-studio-secondary">{t('batchCustomInstLabel')}</label>
        <input
          type="text"
          value={overrides.custom_instruction}
          onChange={(e) => setOverride('custom_instruction', e.target.value)}
          placeholder={t('batchOptCustomInstPlaceholder')}
          className="bg-obsidian-hover border border-obsidian-border rounded-md px-3 py-1.5 text-xs text-studio-primary outline-none focus:border-brand-primary"
        />
      </div>

      {/* Output Mode Selector */}
      <div className="flex flex-col gap-2 pt-2 border-t border-obsidian-border">
        <span className="text-xs font-semibold text-studio-secondary flex items-center gap-2">
          <Settings2 className="w-3.5 h-3.5 text-brand-primary" />
          <span>{t('exportMux')}</span>
        </span>
        <div className="grid grid-cols-3 gap-2">
          {([
            ['both', t('batchOptModeBothTitle'), t('batchOptModeBothDesc')],
            ['soft_mux', t('batchOptModeSoftTitle'), t('batchOptModeSoftDesc')],
            ['subtitle_only', t('batchOptModeSubTitle'), t('batchOptModeSubDesc')],
          ] as const).map(([mode, title, desc]) => (
            <button
              key={mode}
              type="button"
              onClick={() => setOutputMode(mode)}
              className={`p-2.5 rounded-lg border text-start flex flex-col gap-1 transition-all ${
                outputMode === mode
                  ? 'bg-brand-primary/15 border-brand-primary text-studio-primary'
                  : 'bg-obsidian-hover border-obsidian-border text-studio-secondary hover:text-studio-primary'
              }`}
            >
              <span className={`font-semibold text-xs ${outputMode === mode ? 'text-brand-primary' : 'text-studio-primary'}`}>
                {title}
              </span>
              <span className="text-[10px] text-studio-secondary leading-snug">{desc}</span>
            </button>
          ))}
        </div>
      </div>

      {/* Custom Output Directory, Suffix & Format */}
      <div className="grid grid-cols-1 md:grid-cols-[1fr_140px_120px] gap-2.5 items-end">
        <div className="flex flex-col gap-1">
          <label className="text-[11px] text-studio-secondary">{t('batchOutputDirLabel')}</label>
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              value={outputDir}
              onChange={(e) => setOutputDir(e.target.value)}
              placeholder={t('batchOptOutputDirPlaceholder')}
              className="flex-1 bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-[11px] font-mono text-studio-primary outline-none ltr-isolated"
            />
            <button
              type="button"
              onClick={onBrowseOutputDir}
              className="px-2.5 py-1.5 rounded-md bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-brand-primary text-xs"
              aria-label={t('batchBrowseFolder')}
            >
              <FolderOpen className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <div className="flex flex-col gap-1">
          <label className="text-[11px] text-studio-secondary">{t('batchOutputSuffixLabel')}</label>
          <input
            type="text"
            value={outputSuffix}
            onChange={(e) => setOutputSuffix(e.target.value)}
            className="bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-xs font-mono text-studio-primary outline-none ltr-isolated"
          />
        </div>

        <div className="flex flex-col gap-1">
          <label className="text-[11px] text-studio-secondary">{t('batchOptFormatLabel')}</label>
          <select
            value={subFormat}
            onChange={(e) => setSubFormat(e.target.value as 'ass' | 'srt')}
            className="bg-obsidian-hover border border-obsidian-border rounded-md px-2 py-1.5 text-xs font-mono text-studio-primary outline-none ltr-isolated"
          >
            <option value="ass">ASS</option>
            <option value="srt">SRT</option>
          </select>
        </div>
      </div>

      {/* Smart Filtering & Fidelity Toggles */}
      <div className="grid grid-cols-2 md:grid-cols-3 gap-2 pt-2 border-t border-obsidian-border text-[11px] text-studio-secondary">
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={overrides.skip_songs}
            onChange={(e) => setOverride('skip_songs', e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
          />
          <span>{t('batchSkipSongs')}</span>
        </label>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={overrides.skip_signs}
            onChange={(e) => setOverride('skip_signs', e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
          />
          <span>{t('batchSkipSigns')}</span>
        </label>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={preserveSourceStyle}
            onChange={(e) => setPreserveSourceStyle(e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
          />
          <span>{t('batchPreserveStyle')}</span>
        </label>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={bidiRlmAnchor}
            onChange={(e) => setBidiRlmAnchor(e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
          />
          <span>{t('batchBidiRlm')}</span>
        </label>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={overrides.use_translation_cache}
            onChange={(e) => setOverride('use_translation_cache', e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
          />
          <span>{t('batchUseCache')}</span>
        </label>
        <label className="flex items-center gap-2 cursor-pointer">
          <input
            type="checkbox"
            checked={continueOnError}
            onChange={(e) => setContinueOnError(e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
          />
          <span>{t('batchOptContinueOnError')}</span>
        </label>
      </div>
    </div>
  );
};
