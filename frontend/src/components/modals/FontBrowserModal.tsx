import React, { useEffect, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, Film, RotateCcw, Search, Sparkles, Type, X } from 'lucide-react';
import { useI18nStore } from '../../store/i18nStore';
import {
  ARABIC_FONT_CATEGORIES,
  ARABIC_FONTS,
  ArabicFontCategory,
  DEFAULT_ARABIC_FONT,
  SOURCE_DEFAULT_FONT,
  getArabicFontCssFamily,
  getArabicFontOption,
  isSourceDefaultFont,
} from '../../core/arabicFonts';

const DEFAULT_PREVIEW_TEXT =
  'هذا هو المصير الذي اخترناه، ولن نتراجع عنه أبداً!\nهل أنت مستعد لمواجهة الحقيقة؟';

type PreviewScene = 'dark' | 'bright' | 'black';

interface FontBrowserModalProps {
  isOpen: boolean;
  onClose: () => void;
  currentFont: string;
  onApply: (fontId: string) => void;
  previewText?: string;
  sourceHeaderFonts?: string[];
}

export const FontBrowserModal: React.FC<FontBrowserModalProps> = ({
  isOpen,
  onClose,
  currentFont,
  onApply,
  previewText,
  sourceHeaderFonts = [],
}) => {
  const { t, dir, locale } = useI18nStore();
  const [selectedFont, setSelectedFont] = useState<string>(currentFont || DEFAULT_ARABIC_FONT);
  const [searchQuery, setSearchQuery] = useState('');
  const [category, setCategory] = useState<ArabicFontCategory>('all');
  const [sampleText, setSampleText] = useState(DEFAULT_PREVIEW_TEXT);
  const [previewSize, setPreviewSize] = useState(30);
  const [scene, setScene] = useState<PreviewScene>('dark');

  useEffect(() => {
    if (!isOpen) return;
    setSelectedFont(currentFont || DEFAULT_ARABIC_FONT);
    setSampleText(previewText?.trim() || DEFAULT_PREVIEW_TEXT);
  }, [isOpen, currentFont, previewText]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, onClose]);

  const filteredFonts = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return ARABIC_FONTS.filter((font) => {
      if (category !== 'all' && font.category !== category) return false;
      if (!q) return true;
      return (
        font.nameAr.toLowerCase().includes(q) ||
        font.id.toLowerCase().includes(q) ||
        font.tagAr.toLowerCase().includes(q) ||
        font.descriptionAr.toLowerCase().includes(q)
      );
    });
  }, [searchQuery, category, locale]);

  if (!isOpen || typeof document === 'undefined') return null;

  const isSelectedSourceDefault = isSourceDefaultFont(selectedFont);
  const selectedOption = getArabicFontOption(selectedFont);
  const sourceFallback = sourceHeaderFonts[0] || DEFAULT_ARABIC_FONT;
  const previewFontFamily = isSelectedSourceDefault
    ? getArabicFontCssFamily(SOURCE_DEFAULT_FONT, sourceFallback)
    : getArabicFontCssFamily(selectedFont);

  const previewLines = (sampleText.trim() || DEFAULT_PREVIEW_TEXT).split(/\r?\n/).slice(0, 3);

  const sceneClass =
    scene === 'bright'
      ? 'bg-gradient-to-b from-sky-200 via-sky-100 to-amber-100'
      : scene === 'black'
        ? 'bg-black'
        : 'bg-gradient-to-br from-slate-900 via-indigo-950/80 to-slate-950';

  const handleApply = (fontId?: string) => {
    onApply(fontId ?? selectedFont);
    onClose();
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[70] bg-black/80 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={onClose}
      dir={dir}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-4xl max-h-[90vh] shadow-2xl overflow-hidden flex flex-col"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2.5 text-studio-primary">
            <div className="w-8 h-8 rounded-lg bg-indigo-500/15 border border-indigo-500/30 flex items-center justify-center text-indigo-300">
              <Type className="w-4 h-4" />
            </div>
            <div>
              <h2 className="text-sm font-bold leading-tight">{t('fontBrowserTitle')}</h2>
              <p className="text-[11px] text-studio-secondary">
                {t('fontBrowserSubtitle')}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated transition-colors"
            title={t('fontBrowserClose')}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-5 flex flex-col gap-4">
          {/* Live Cinema Preview Stage */}
          <div className="rounded-xl border border-obsidian-border overflow-hidden bg-obsidian-canvas">
            <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-b border-obsidian-border/80 bg-obsidian-hover/40 text-[11px]">
              <div className="flex items-center gap-2">
                <Film className="w-3.5 h-3.5 text-amber-400" />
                <span className="font-semibold text-studio-primary">
                  {isSelectedSourceDefault
                    ? t('fontBrowserSourceDefault')
                    : `${selectedOption?.nameAr || selectedFont}`}
                </span>
                {selectedOption?.recommended && (
                  <span className="px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 border border-amber-500/30 text-[10px] font-semibold">
                    {t('fontBrowserBestDefault')}
                  </span>
                )}
                {!isSelectedSourceDefault && selectedOption?.tagAr && !selectedOption.recommended && (
                  <span className="px-1.5 py-0.5 rounded bg-indigo-500/15 text-indigo-300 border border-indigo-500/30 text-[10px]">
                    {selectedOption.tagAr}
                  </span>
                )}
              </div>

              <div className="flex items-center gap-2">
                <div className="flex items-center bg-obsidian-canvas rounded-md p-0.5 border border-obsidian-border">
                  {(
                    [
                      { id: 'dark', label: t('fontBrowserSceneDark') },
                      { id: 'bright', label: t('fontBrowserSceneBright') },
                      { id: 'black', label: t('fontBrowserSceneBlack') },
                    ] as const
                  ).map((opt) => (
                    <button
                      key={opt.id}
                      type="button"
                      onClick={() => setScene(opt.id)}
                      className={`px-2 py-0.5 rounded text-[10px] transition-colors ${
                        scene === opt.id
                          ? 'bg-indigo-600 text-white font-semibold'
                          : 'text-studio-secondary hover:text-studio-primary'
                      }`}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>

                <div className="flex items-center gap-1.5 text-[10px] text-studio-secondary">
                  <span>{t('fontBrowserSize')}</span>
                  <input
                    type="range"
                    min={18}
                    max={44}
                    step={1}
                    value={previewSize}
                    onChange={(e) => setPreviewSize(parseInt(e.target.value, 10) || 30)}
                    className="w-20 accent-indigo-500 cursor-pointer"
                    aria-label={t('fontBrowserSizeAria')}
                  />
                  <span className="font-mono text-studio-primary w-7 text-center ltr-isolated">{previewSize}</span>
                </div>
              </div>
            </div>

            <div className={`relative min-h-[150px] px-6 py-7 flex flex-col items-center justify-center transition-colors ${sceneClass}`}>
              <div
                className="max-w-[92%] text-center px-4 py-1.5 rounded-md bg-black/65"
                style={{
                  fontFamily: previewFontFamily,
                  fontSize: `${previewSize}px`,
                  fontWeight: selectedOption?.defaultWeight ?? 700,
                  lineHeight: 1.45,
                  color: '#FFFFFF',
                  paintOrder: 'stroke fill',
                  WebkitTextStroke: '3.5px rgba(0, 0, 0, 0.92)',
                  textShadow: '0px 2px 6px rgba(0,0,0,0.95), 0px 0px 3px rgba(0,0,0,0.95)',
                  textRendering: 'optimizeLegibility',
                }}
              >
                {previewLines.map((line, idx) => (
                  <React.Fragment key={idx}>
                    {idx > 0 && <br />}
                    {line}
                  </React.Fragment>
                ))}
              </div>
            </div>

            <div className="px-3.5 py-2 border-t border-obsidian-border/80 bg-obsidian-card/70 flex flex-col sm:flex-row sm:items-center gap-2">
              <span className="text-[11px] text-studio-secondary shrink-0">{t('fontBrowserPreviewLabel')}</span>
              <textarea
                rows={1}
                value={sampleText}
                onChange={(e) => setSampleText(e.target.value)}
                placeholder={t('fontBrowserPreviewPlaceholder')}
                className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2.5 py-1 text-xs text-studio-primary outline-none focus:border-indigo-500 resize-none"
              />
              <span className="text-[10px] text-studio-muted shrink-0">
                {isSelectedSourceDefault
                  ? sourceHeaderFonts.length > 0
                    ? t('fontBrowserDetectedFont', { fonts: sourceHeaderFonts.join(', ') })
                    : t('fontBrowserKeepOriginalShort')
                  : selectedOption?.descriptionAr}
              </span>
            </div>
          </div>

          {/* Special Option: Use Default Font from Clip / Subtitle File */}
          <button
            type="button"
            onClick={() => setSelectedFont(SOURCE_DEFAULT_FONT)}
            onDoubleClick={() => handleApply(SOURCE_DEFAULT_FONT)}
            className={`w-full text-right p-3.5 rounded-xl border transition-all flex items-center justify-between gap-3 ${
              isSelectedSourceDefault
                ? 'bg-indigo-950/50 border-indigo-500 ring-1 ring-indigo-500/40'
                : 'bg-obsidian-canvas border-obsidian-border hover:border-studio-border-strong'
            }`}
          >
            <div className="flex flex-col gap-1">
              <div className="flex items-center gap-2 flex-wrap">
                <Sparkles className="w-4 h-4 text-amber-400 shrink-0" />
                <span className="text-xs font-bold text-studio-primary">
                  {t('fontBrowserUseSourceDefault')}
                </span>
                {isSourceDefaultFont(currentFont) && (
                  <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 text-[10px]">
                    {t('fontBrowserAppliedNow')}
                  </span>
                )}
              </div>
              <p className="text-[11px] text-studio-secondary">
                {t('fontBrowserKeepOriginalDesc')}
              </p>
              {sourceHeaderFonts.length > 0 && (
                <p className="text-[10px] text-amber-300/90">
                  {t('fontBrowserDetectedInFile', { fonts: sourceHeaderFonts.join(', ') })}
                </p>
              )}
            </div>
            <div
              className={`w-6 h-6 rounded-full border flex items-center justify-center shrink-0 ${
                isSelectedSourceDefault
                  ? 'bg-indigo-600 border-indigo-400 text-white'
                  : 'border-studio-border-strong text-transparent'
              }`}
            >
              <Check className="w-3.5 h-3.5" />
            </div>
          </button>

          {/* Search & Category Filters */}
          <div className="flex flex-col sm:flex-row sm:items-center gap-2.5">
            <div className="relative flex-1">
              <Search className="w-3.5 h-3.5 text-studio-muted absolute right-3 top-1/2 -translate-y-1/2 pointer-events-none" />
              <input
                type="text"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder={t('fontBrowserSearchPlaceholder')}
                className="w-full bg-obsidian-canvas border border-obsidian-border rounded-lg pr-8 pl-3 py-1.5 text-xs text-studio-primary outline-none focus:border-indigo-500"
              />
            </div>

            <div className="flex items-center gap-1.5 flex-wrap">
              {ARABIC_FONT_CATEGORIES.map((cat) => (
                <button
                  key={cat.id}
                  type="button"
                  onClick={() => setCategory(cat.id)}
                  className={`px-2.5 py-1 rounded-lg text-[11px] border transition-colors ${
                    category === cat.id
                      ? 'bg-indigo-600 border-indigo-500 text-white font-semibold'
                      : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:text-studio-primary hover:border-studio-border-strong'
                  }`}
                >
                  {cat.labelAr}
                </button>
              ))}
            </div>
          </div>

          {/* Font Cards Grid */}
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            {filteredFonts.map((font) => {
              const isSelected = !isSelectedSourceDefault && selectedFont.toLowerCase() === font.id.toLowerCase();
              const isCurrent = !isSourceDefaultFont(currentFont) && currentFont.toLowerCase() === font.id.toLowerCase();

              return (
                <button
                  key={font.id}
                  type="button"
                  onClick={() => setSelectedFont(font.id)}
                  onDoubleClick={() => handleApply(font.id)}
                  className={`text-right rounded-xl border overflow-hidden transition-all flex flex-col ${
                    isSelected
                      ? 'bg-indigo-950/35 border-indigo-500 ring-1 ring-indigo-500/40'
                      : 'bg-obsidian-canvas border-obsidian-border hover:border-studio-border-strong'
                  }`}
                >
                  <div className="px-3.5 py-2.5 border-b border-obsidian-border/60 flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="text-xs font-bold text-studio-primary truncate">{font.nameAr}</span>
                      {font.recommended && (
                        <span className="px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 border border-amber-500/30 text-[10px] font-semibold shrink-0">
                          {t('fontBrowserBestDefault')}
                        </span>
                      )}
                      {isCurrent && (
                        <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 text-[10px] shrink-0">
                          {t('fontBrowserAppliedNow')}
                        </span>
                      )}
                    </div>
                    <span className="text-[10px] text-studio-muted shrink-0">{font.tagAr}</span>
                  </div>

                  <div className="px-3.5 py-3 bg-black/55 flex items-center justify-center min-h-[64px]">
                    <span
                      style={{
                        fontFamily: getArabicFontCssFamily(font.id),
                        fontWeight: font.defaultWeight,
                        fontSize: '20px',
                        lineHeight: 1.4,
                        color: '#FFFFFF',
                        paintOrder: 'stroke fill',
                        WebkitTextStroke: '2.5px rgba(0, 0, 0, 0.9)',
                        textShadow: '0px 2px 5px rgba(0,0,0,0.95)',
                      }}
                      className="text-center line-clamp-1"
                    >
                      لن نتوقف حتى نصل إلى الحقيقة!
                    </span>
                  </div>

                  <div className="px-3.5 py-2 flex items-center justify-between gap-2 text-[10px] text-studio-secondary">
                    <span className="truncate">{font.descriptionAr}</span>
                    {isSelected && (
                      <span className="text-indigo-300 font-semibold shrink-0 flex items-center gap-1">
                        <Check className="w-3 h-3" />
                        {t('fontBrowserSelected')}
                      </span>
                    )}
                  </div>
                </button>
              );
            })}
          </div>

          {filteredFonts.length === 0 && (
            <div className="py-8 text-center text-xs text-studio-muted border border-dashed border-obsidian-border rounded-xl">
              {t('fontBrowserNoMatches')}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-between gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/40">
          <button
            type="button"
            onClick={() => setSelectedFont(DEFAULT_ARABIC_FONT)}
            className="px-3 py-1.5 rounded-lg bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-studio-secondary text-xs flex items-center gap-1.5 transition-colors"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            <span>{t('fontBrowserRestoreDefault')}</span>
          </button>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-1.5 rounded-lg bg-obsidian-canvas hover:bg-obsidian-hover border border-obsidian-border text-studio-secondary text-xs transition-colors"
            >
              {t('fontBrowserCancel')}
            </button>
            <button
              type="button"
              onClick={() => handleApply(selectedFont)}
              className="px-5 py-1.5 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-bold flex items-center gap-1.5 shadow-lg shadow-indigo-500/20 transition-colors"
            >
              <Check className="w-3.5 h-3.5" />
              <span>{t('fontBrowserApply')}</span>
            </button>
          </div>
        </div>
      </div>
    </div>,
    document.body
  );
};
