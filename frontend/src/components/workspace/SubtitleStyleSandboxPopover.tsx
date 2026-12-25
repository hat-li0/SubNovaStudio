import React, { useEffect } from 'react';
import { RotateCcw, SlidersHorizontal, X } from 'lucide-react';
import {
  isSandboxStyleCustomized,
  usePlayerStore,
} from '../../store/playerStore';
import { useI18nStore } from '../../store/i18nStore';

const OUTLINE_SWATCHES = [
  { color: '#000000', labelKey: 'sandboxColorBlack' as const },
  { color: '#1E293B', labelKey: 'sandboxColorSlate' as const },
  { color: '#FFFFFF', labelKey: 'sandboxColorWhite' as const },
];

interface Props {
  isOpen: boolean;
  onClose: () => void;
}

export const SubtitleStyleSandboxPopover: React.FC<Props> = ({ isOpen, onClose }) => {
  const t = useI18nStore((s) => s.t);
  const sandboxStyle = usePlayerStore((s) => s.sandboxStyle);
  const updateSandboxStyle = usePlayerStore((s) => s.updateSandboxStyle);
  const resetSandboxStyle = usePlayerStore((s) => s.resetSandboxStyle);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  const isCustomized = isSandboxStyleCustomized(sandboxStyle);

  return (
    <div
      className="absolute bottom-12 right-3 z-40 w-72 max-w-[calc(100%-1.5rem)] bg-obsidian-card/95 backdrop-blur-md border border-obsidian-border rounded-lg shadow-2xl p-3 text-xs text-slate-200 flex flex-col gap-3"
      onClick={(e) => e.stopPropagation()}
      role="dialog"
      aria-label={t('sandboxTitle')}
    >
      {/* Header */}
      <div className="flex items-center justify-between gap-2 pb-2 border-b border-obsidian-border/70">
        <div className="flex items-center gap-1.5 min-w-0">
          <SlidersHorizontal className="w-3.5 h-3.5 text-indigo-400 shrink-0" />
          <span className="font-semibold text-[11px] text-slate-100 truncate">{t('sandboxTitle')}</span>
          <span className="px-1.5 py-0.5 rounded bg-indigo-950/80 border border-indigo-500/30 text-[9px] text-indigo-300 shrink-0">
            {t('sandboxSyncedExport')}
          </span>
        </div>
        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            onClick={resetSandboxStyle}
            disabled={!isCustomized}
            className="p-1 rounded hover:bg-obsidian-hover text-slate-400 hover:text-slate-100 disabled:opacity-35 disabled:cursor-not-allowed transition-colors"
            title={t('sandboxResetTitle')}
            aria-label={t('sandboxResetTitle')}
          >
            <RotateCcw className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded hover:bg-obsidian-hover text-slate-400 hover:text-slate-100 transition-colors"
            title={t('closeBtn')}
            aria-label={t('closeBtn')}
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Font Size */}
      <div className="flex flex-col gap-1">
        <div className="flex items-center justify-between text-[10px]">
          <span className="text-slate-400">{t('sandboxFontSize')}</span>
          <span className="font-mono text-slate-200">{sandboxStyle.exportFontSize}px</span>
        </div>
        <input
          type="range"
          min={24}
          max={96}
          step={2}
          value={sandboxStyle.exportFontSize}
          onChange={(e) => updateSandboxStyle({ exportFontSize: Number(e.target.value) })}
          aria-label={t('sandboxFontSize')}
          className="w-full accent-indigo-500 cursor-pointer h-1.5"
        />
      </div>

      {/* Outline Width & Color */}
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between text-[10px]">
          <span className="text-slate-400">{t('sandboxOutlineWidthColor')}</span>
          <span className="font-mono text-slate-200">{sandboxStyle.outlineWidth.toFixed(1)}px</span>
        </div>
        <div className="flex items-center gap-2">
          <input
            type="range"
            min={0}
            max={8}
            step={0.5}
            value={sandboxStyle.outlineWidth}
            onChange={(e) => updateSandboxStyle({ outlineWidth: Number(e.target.value) })}
            aria-label={t('sandboxOutlineWidthColor')}
            className="flex-1 accent-indigo-500 cursor-pointer h-1.5"
          />
          <input
            type="color"
            value={sandboxStyle.outlineColor}
            onChange={(e) => updateSandboxStyle({ outlineColor: e.target.value })}
            aria-label={t('sandboxOutlineWidthColor')}
            className="w-5 h-5 rounded border border-obsidian-border bg-transparent cursor-pointer shrink-0 p-0"
          />
          <div className="flex items-center gap-1 shrink-0">
            {OUTLINE_SWATCHES.map((swatch) => {
              const active = sandboxStyle.outlineColor.toLowerCase() === swatch.color.toLowerCase();
              return (
                <button
                  key={swatch.color}
                  type="button"
                  onClick={() => updateSandboxStyle({ outlineColor: swatch.color })}
                  title={t(swatch.labelKey)}
                  aria-label={`${t('sandboxOutlineWidthColor')} ${t(swatch.labelKey)}`}
                  className={`w-4 h-4 rounded-sm border transition-all ${
                    active ? 'ring-1 ring-indigo-400 border-indigo-400 scale-110' : 'border-slate-600/80 hover:border-slate-400'
                  }`}
                  style={{ backgroundColor: swatch.color }}
                />
              );
            })}
          </div>
        </div>
      </div>

      {/* Shadow Depth */}
      <div className="flex flex-col gap-1">
        <div className="flex items-center justify-between text-[10px]">
          <span className="text-slate-400">{t('sandboxShadowDepth')}</span>
          <span className="font-mono text-slate-200">{sandboxStyle.shadowDepth.toFixed(1)}px</span>
        </div>
        <input
          type="range"
          min={0}
          max={8}
          step={0.5}
          value={sandboxStyle.shadowDepth}
          onChange={(e) => updateSandboxStyle({ shadowDepth: Number(e.target.value) })}
          aria-label={t('sandboxShadowDepth')}
          className="w-full accent-indigo-500 cursor-pointer h-1.5"
        />
      </div>

      {/* Vertical Margin */}
      <div className="flex flex-col gap-1">
        <div className="flex items-center justify-between text-[10px]">
          <span className="text-slate-400">{t('sandboxVerticalMargin')}</span>
          <span className="font-mono text-slate-200">{sandboxStyle.marginV}px</span>
        </div>
        <input
          type="range"
          min={0}
          max={160}
          step={4}
          value={sandboxStyle.marginV}
          onChange={(e) => updateSandboxStyle({ marginV: Number(e.target.value) })}
          aria-label={t('sandboxVerticalMargin')}
          className="w-full accent-indigo-500 cursor-pointer h-1.5"
        />
      </div>

      {/* Opaque Box Toggle */}
      <label className="flex items-center justify-between gap-2 pt-2 border-t border-obsidian-border/70 cursor-pointer select-none">
        <span className="text-[10px] text-slate-300" dir="auto">
          {t('sandboxOpaqueBox')}
        </span>
        <input
          type="checkbox"
          checked={sandboxStyle.opaqueBox}
          onChange={(e) => updateSandboxStyle({ opaqueBox: e.target.checked })}
          className="accent-indigo-500 w-3.5 h-3.5 rounded cursor-pointer"
        />
      </label>
    </div>
  );
};
