/**
 * Subtitle layout and styling parser for on-screen ASS positioning and visual formatting.
 */

export interface ParsedSubtitleLayout {
  cleanText: string;
  lines: string[];
  alignment: number; // 1-9 (ASS numpad alignment)
  position?: { x: number; y: number }; // Percentage 0-100%
  fontSizeMultiplier: number;
  isItalic: boolean;
  isBold: boolean;
  customColor?: string;
  inlineFont?: string;
  isSignOrTitle: boolean;
}

/**
 * Parses ASS hex color formats:
 * - 6-digit: &HBBGGRR& -> #RRGGBB
 * - 8-digit: &HAABBGGRR& -> rgba(R, G, B, A) (In ASS, AA=00 is opaque, FF is transparent)
 */
export function parseAssColor(assColorStr: string): string | undefined {
  if (!assColorStr) return undefined;
  const cleaned = assColorStr.replace(/^(&H|&h)/i, '').replace(/&$/, '').trim();
  if (!cleaned || !/^[0-9a-fA-F]+$/.test(cleaned)) return undefined;

  if (cleaned.length > 6) {
    const hex8 = cleaned.padStart(8, '0');
    const a = parseInt(hex8.slice(0, 2), 16);
    const b = parseInt(hex8.slice(2, 4), 16);
    const g = parseInt(hex8.slice(4, 6), 16);
    const r = parseInt(hex8.slice(6, 8), 16);
    const opacity = Math.max(0, Math.min(1, 1 - a / 255));
    return `rgba(${r}, ${g}, ${b}, ${opacity.toFixed(2)})`;
  }

  const hex6 = cleaned.padStart(6, '0');
  const b = hex6.slice(0, 2);
  const g = hex6.slice(2, 4);
  const r = hex6.slice(4, 6);
  return `#${r}${g}${b}`;
}

export function parseSubtitleLayout(
  rawText: string,
  styleName?: string | null,
  videoDimensions?: { width: number; height: number }
): ParsedSubtitleLayout {
  const text = rawText || '';
  let alignment = 2; // Default bottom-center
  let position: { x: number; y: number } | undefined = undefined;
  let fontSizeMultiplier = 1.0;
  let isItalic = false;
  let isBold = false;
  let customColor: string | undefined = undefined;
  let inlineFont: string | undefined = undefined;

  // 1. Detect Alignment (\an1 to \an9)
  const anMatch = text.match(/\\an([1-9])/);
  if (anMatch) {
    alignment = parseInt(anMatch[1], 10);
  } else if (styleName && /top|sign|title|an8/i.test(styleName)) {
    alignment = 8; // Default top-center for top/sign styles
  }

  // 2. Detect Coordinate Positioning (\pos(X, Y))
  const posMatch = text.match(/\\pos\(\s*([\d.]+)\s*,\s*([\d.]+)\s*\)/);
  if (posMatch) {
    const rawX = parseFloat(posMatch[1]);
    const rawY = parseFloat(posMatch[2]);
    const refWidth = videoDimensions?.width && videoDimensions.width > 0 ? videoDimensions.width : 1920;
    const refHeight = videoDimensions?.height && videoDimensions.height > 0 ? videoDimensions.height : 1080;
    position = {
      x: Math.max(0, Math.min(100, (rawX / refWidth) * 100)),
      y: Math.max(0, Math.min(100, (rawY / refHeight) * 100)),
    };
  }

  // 3. Detect Font Size (\fs<num>)
  const fsMatch = text.match(/\\fs(\d+)/);
  if (fsMatch) {
    const fs = parseInt(fsMatch[1], 10);
    if (fs > 0) {
      fontSizeMultiplier = Math.max(0.6, Math.min(2.0, fs / 44));
    }
  }

  // 4. Detect Italic & Bold
  if (/\\i1\b/.test(text)) isItalic = true;
  if (/\\b1\b/.test(text)) isBold = true;

  // 5. Detect Colors (\c&HBBGGRR& or \c&HAABBGGRR&, or \1c...)
  const colorTagMatch = text.match(/\\(?:1?c)(&H[0-9a-fA-F]+&?)/i);
  if (colorTagMatch) {
    customColor = parseAssColor(colorTagMatch[1]);
  }

  // 5b. Detect inline font override (\fnFontName)
  const fnMatch = text.match(/\\fn([^\\}]+)/i);
  if (fnMatch) {
    const cleanedFont = fnMatch[1].trim().replace(/^@+/, '').trim();
    if (cleanedFont) {
      inlineFont = cleanedFont;
    }
  }

  // 6. Clean Text from all raw {\...} ASS tags and HTML tags
  const clean = text
    .replace(/\{[^}]*\}?/g, '')
    .replace(/<[^>]+>/g, '')
    .replace(/\\h/g, ' ')
    .trim();

  const lines = clean.split(/\\N|\\n|\r?\n/).map((l) => l.trim()).filter(Boolean);

  const isSignOrTitle =
    alignment >= 7 ||
    Boolean(position) ||
    Boolean(styleName && /sign|title|note|screen|effect/i.test(styleName)) ||
    (clean.startsWith('(') && clean.endsWith(')'));

  return {
    cleanText: clean,
    lines: lines.length > 0 ? lines : [clean],
    alignment,
    position,
    fontSizeMultiplier,
    isItalic,
    isBold,
    customColor,
    inlineFont,
    isSignOrTitle,
  };
}

/**
 * Extracts a map of lowercased ASS style name -> original font name from [V4+ Styles] header.
 */
export function extractAssStyleFonts(rawAssHeader?: string | null): Record<string, string> {
  const result: Record<string, string> = {};
  if (!rawAssHeader) return result;

  let inStyles = false;
  let fontColIdx = 1;
  const lines = rawAssHeader.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');

  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
      const lower = trimmed.toLowerCase();
      inStyles = lower === '[v4+ styles]' || lower === '[v4 styles]';
      continue;
    }
    if (!inStyles) continue;

    if (trimmed.startsWith('Format:')) {
      const cols = trimmed.slice('Format:'.length).split(',');
      for (let i = 0; i < cols.length; i++) {
        if (cols[i].trim().toLowerCase() === 'fontname') {
          fontColIdx = i;
          break;
        }
      }
      continue;
    }

    if (trimmed.startsWith('Style:')) {
      const cols = trimmed.slice('Style:'.length).split(',');
      const styleName = (cols[0] || '').trim();
      if (!styleName || styleName === 'SubNova_Source') continue;
      const rawFont = (cols[fontColIdx] || '').trim().replace(/^@+/, '').trim();
      if (rawFont) {
        result[styleName.toLowerCase()] = rawFont;
      }
    }
  }

  return result;
}

/**
 * Returns deduplicated original font names detected in an ASS header (excluding SubNova_Source).
 */
export function listAssHeaderFonts(rawAssHeader?: string | null): string[] {
  const map = extractAssStyleFonts(rawAssHeader);
  const seen = new Set<string>();
  const out: string[] = [];
  for (const font of Object.values(map)) {
    const key = font.toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      out.push(font);
    }
  }
  return out;
}

/**
 * Returns Tailwind CSS placement classes corresponding to ASS alignment (1-9).
 */
export function getAlignmentPlacement(alignment: number): {
  wrapperClass: string;
  textAlignClass: string;
} {
  switch (alignment) {
    case 7: // Top-Left
      return { wrapperClass: 'top-8 left-8 items-start', textAlignClass: 'text-left' };
    case 8: // Top-Center
      return { wrapperClass: 'top-8 left-1/2 -translate-x-1/2 items-center', textAlignClass: 'text-center' };
    case 9: // Top-Right
      return { wrapperClass: 'top-8 right-8 items-end', textAlignClass: 'text-right' };
    case 4: // Mid-Left
      return { wrapperClass: 'top-1/2 -translate-y-1/2 left-8 items-start', textAlignClass: 'text-left' };
    case 5: // Mid-Center
      return { wrapperClass: 'top-1/2 -translate-y-1/2 left-1/2 -translate-x-1/2 items-center', textAlignClass: 'text-center' };
    case 6: // Mid-Right
      return { wrapperClass: 'top-1/2 -translate-y-1/2 right-8 items-end', textAlignClass: 'text-right' };
    case 1: // Bottom-Left
      return { wrapperClass: 'bottom-8 left-8 items-start', textAlignClass: 'text-left' };
    case 3: // Bottom-Right
      return { wrapperClass: 'bottom-8 right-8 items-end', textAlignClass: 'text-right' };
    case 2: // Bottom-Center (Default Dialogue)
    default:
      return { wrapperClass: 'bottom-8 left-1/2 -translate-x-1/2 items-center', textAlignClass: 'text-center' };
  }
}
