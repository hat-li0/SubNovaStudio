/**
 * Pure coordinate mapping and ASS visual override tag utilities
 * for interactive visual typesetting (\pos, \frz, \fscx, \fscy, \an, \fad).
 *
 * All coordinate math is strictly left-to-right (PlayRes origin at top-left),
 * invariant under Arabic RTL UI direction (dir="rtl").
 */

export interface PlayRes {
  width: number;
  height: number;
}

export interface RenderedVideoRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface VisualAssTags {
  pos?: { x: number; y: number };
  frz?: number;
  fscx?: number;
  fscy?: number;
  an?: number;
  fad?: { fadeIn: number; fadeOut: number };
}

export interface VisualAssTagsPatch {
  pos?: { x: number; y: number } | null;
  frz?: number | null;
  fscx?: number | null;
  fscy?: number | null;
  an?: number | null;
  fad?: { fadeIn: number; fadeOut: number } | null;
}

export type AssQuickTemplate = 'sign_top' | 'sign_center' | 'song_fade' | 'reset';

const DEFAULT_PLAY_RES: PlayRes = { width: 1920, height: 1080 };

/**
 * Parses PlayResX and PlayResY from an ASS script header.
 * Defaults to 1920 x 1080 when missing or invalid.
 */
export function parsePlayRes(rawAssHeader?: string | null): PlayRes {
  if (!rawAssHeader) {
    return { ...DEFAULT_PLAY_RES };
  }

  const xMatch = rawAssHeader.match(/^\s*PlayResX\s*:\s*(\d+)/im);
  const yMatch = rawAssHeader.match(/^\s*PlayResY\s*:\s*(\d+)/im);

  const parsedX = xMatch ? parseInt(xMatch[1], 10) : NaN;
  const parsedY = yMatch ? parseInt(yMatch[1], 10) : NaN;

  return {
    width: Number.isFinite(parsedX) && parsedX > 0 ? parsedX : DEFAULT_PLAY_RES.width,
    height: Number.isFinite(parsedY) && parsedY > 0 ? parsedY : DEFAULT_PLAY_RES.height,
  };
}

/**
 * Computes the exact rendered video rectangle inside an `object-contain` container,
 * accounting for letterboxing (top/bottom bars) or pillarboxing (left/right bars).
 */
export function computeRenderedVideoRect(
  containerWidth: number,
  containerHeight: number,
  videoWidth: number,
  videoHeight: number
): RenderedVideoRect {
  if (containerWidth <= 0 || containerHeight <= 0) {
    return { left: 0, top: 0, width: 0, height: 0 };
  }

  if (videoWidth <= 0 || videoHeight <= 0) {
    return { left: 0, top: 0, width: containerWidth, height: containerHeight };
  }

  const containerAspect = containerWidth / containerHeight;
  const videoAspect = videoWidth / videoHeight;

  if (videoAspect > containerAspect) {
    const width = containerWidth;
    const height = containerWidth / videoAspect;
    return {
      left: 0,
      top: (containerHeight - height) / 2,
      width,
      height,
    };
  }

  const height = containerHeight;
  const width = containerHeight * videoAspect;
  return {
    left: (containerWidth - width) / 2,
    top: 0,
    width,
    height,
  };
}

/**
 * Converts a client/viewport pointer coordinate into ASS PlayRes coordinates.
 * Strictly LTR on X-axis (0 = left video edge, playRes.width = right video edge).
 */
export function clientPointToPlayRes(
  clientX: number,
  clientY: number,
  videoRect: RenderedVideoRect,
  playRes: PlayRes
): { x: number; y: number } {
  const safeW = playRes.width > 0 ? playRes.width : DEFAULT_PLAY_RES.width;
  const safeH = playRes.height > 0 ? playRes.height : DEFAULT_PLAY_RES.height;

  if (videoRect.width <= 0 || videoRect.height <= 0) {
    return { x: Math.round(safeW / 2), y: Math.round(safeH / 2) };
  }

  const normX = (clientX - videoRect.left) / videoRect.width;
  const normY = (clientY - videoRect.top) / videoRect.height;

  const clampedX = Math.max(0, Math.min(1, normX));
  const clampedY = Math.max(0, Math.min(1, normY));

  return {
    x: Math.round(clampedX * safeW),
    y: Math.round(clampedY * safeH),
  };
}

/**
 * Inverse mapping: converts ASS PlayRes coordinates to overlay pixel coordinates
 * relative to `videoRect`. Strictly LTR on X-axis.
 */
export function playResToOverlayPoint(
  x: number,
  y: number,
  videoRect: RenderedVideoRect,
  playRes: PlayRes
): { left: number; top: number } {
  const safeW = playRes.width > 0 ? playRes.width : DEFAULT_PLAY_RES.width;
  const safeH = playRes.height > 0 ? playRes.height : DEFAULT_PLAY_RES.height;

  return {
    left: videoRect.left + (x / safeW) * videoRect.width,
    top: videoRect.top + (y / safeH) * videoRect.height,
  };
}

/**
 * Returns a sensible default PlayRes anchor position for a cue that does not yet have `\pos`.
 */
export function getDefaultAnchorPlayRes(alignment: number, playRes: PlayRes): { x: number; y: number } {
  const col = ((alignment - 1) % 3 + 3) % 3; // 0 = left, 1 = center, 2 = right
  const row = Math.floor((alignment - 1) / 3); // 0 = bottom (1-3), 1 = middle (4-6), 2 = top (7-9)

  const xRatio = col === 0 ? 0.12 : col === 2 ? 0.88 : 0.5;
  const yRatio = row === 2 ? 0.12 : row === 1 ? 0.5 : 0.88;

  return {
    x: Math.round(playRes.width * xRatio),
    y: Math.round(playRes.height * yRatio),
  };
}

const LEADING_BLOCK_RE = /^(\s*)\{([^}]*)\}([\s\S]*)$/;
const POS_RE = /\\pos\(\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\)/;
const FRZ_RE = /\\frz(-?\d+(?:\.\d+)?)/;
const FSCX_RE = /\\fscx(\d+(?:\.\d+)?)/;
const FSCY_RE = /\\fscy(\d+(?:\.\d+)?)/;
const AN_RE = /\\an([1-9])(?!\d)/;
const FAD_RE = /\\fad\(\s*(\d+)\s*,\s*(\d+)\s*\)/;

const POS_STRIP_RE = /\\pos\(\s*-?\d+(?:\.\d+)?\s*,\s*-?\d+(?:\.\d+)?\s*\)/g;
const FRZ_STRIP_RE = /\\frz-?\d+(?:\.\d+)?/g;
const FSCX_STRIP_RE = /\\fscx\d+(?:\.\d+)?/g;
const FSCY_STRIP_RE = /\\fscy\d+(?:\.\d+)?/g;
const AN_STRIP_RE = /\\an[1-9](?!\d)/g;
const FAD_STRIP_RE = /\\fad\(\s*\d+\s*,\s*\d+\s*\)/g;

/**
 * Parses visual ASS override tags from the leading `{...}` override block of a cue.
 */
export function parseVisualAssTags(text: string): VisualAssTags {
  const result: VisualAssTags = {};
  if (!text) return result;

  const match = text.match(LEADING_BLOCK_RE);
  if (!match) return result;

  const block = match[2];

  const posMatch = block.match(POS_RE);
  if (posMatch) {
    result.pos = {
      x: parseFloat(posMatch[1]),
      y: parseFloat(posMatch[2]),
    };
  }

  const frzMatch = block.match(FRZ_RE);
  if (frzMatch) {
    result.frz = parseFloat(frzMatch[1]);
  }

  const fscxMatch = block.match(FSCX_RE);
  if (fscxMatch) {
    result.fscx = parseFloat(fscxMatch[1]);
  }

  const fscyMatch = block.match(FSCY_RE);
  if (fscyMatch) {
    result.fscy = parseFloat(fscyMatch[1]);
  }

  const anMatch = block.match(AN_RE);
  if (anMatch) {
    result.an = parseInt(anMatch[1], 10);
  }

  const fadMatch = block.match(FAD_RE);
  if (fadMatch) {
    result.fad = {
      fadeIn: parseInt(fadMatch[1], 10),
      fadeOut: parseInt(fadMatch[2], 10),
    };
  }

  return result;
}

function formatNumber(n: number, decimals = 0): string {
  if (!Number.isFinite(n)) return '0';
  if (decimals <= 0) return String(Math.round(n));
  const rounded = Number(n.toFixed(decimals));
  return Object.is(rounded, -0) ? '0' : String(rounded);
}

/**
 * Upserts or removes visual ASS tags inside the leading `{...}` override block
 * without corrupting unrelated tags (\fn, \c, \move, \bord, \shad, \org, etc.)
 * or dialogue text (including Arabic RTL text).
 */
export function upsertVisualAssTags(text: string, patch: VisualAssTagsPatch): string {
  const safeText = text || '';
  const match = safeText.match(LEADING_BLOCK_RE);

  const leadingSpace = match ? match[1] : '';
  let block = match ? match[2] : '';
  const rest = match ? match[3] : safeText;

  if (patch.an !== undefined) {
    block = block.replace(AN_STRIP_RE, '');
    if (patch.an !== null) {
      const clampedAn = Math.max(1, Math.min(9, Math.round(patch.an)));
      block += `\\an${clampedAn}`;
    }
  }

  if (patch.pos !== undefined) {
    block = block.replace(POS_STRIP_RE, '');
    if (patch.pos !== null) {
      block += `\\pos(${formatNumber(patch.pos.x)},${formatNumber(patch.pos.y)})`;
    }
  }

  if (patch.frz !== undefined) {
    block = block.replace(FRZ_STRIP_RE, '');
    if (patch.frz !== null) {
      block += `\\frz${formatNumber(patch.frz, 1)}`;
    }
  }

  if (patch.fscx !== undefined) {
    block = block.replace(FSCX_STRIP_RE, '');
    if (patch.fscx !== null) {
      const clamped = Math.max(10, Math.min(500, Math.round(patch.fscx)));
      block += `\\fscx${clamped}`;
    }
  }

  if (patch.fscy !== undefined) {
    block = block.replace(FSCY_STRIP_RE, '');
    if (patch.fscy !== null) {
      const clamped = Math.max(10, Math.min(500, Math.round(patch.fscy)));
      block += `\\fscy${clamped}`;
    }
  }

  if (patch.fad !== undefined) {
    block = block.replace(FAD_STRIP_RE, '');
    if (patch.fad !== null) {
      const fadeIn = Math.max(0, Math.round(patch.fad.fadeIn));
      const fadeOut = Math.max(0, Math.round(patch.fad.fadeOut));
      block += `\\fad(${fadeIn},${fadeOut})`;
    }
  }

  if (!block) {
    return `${leadingSpace}${rest}`;
  }

  return `${leadingSpace}{${block}}${rest}`;
}

/**
 * Applies a quick ASS typesetting preset or resets visual override tags
 * while keeping dialogue text and unrelated tags intact.
 */
export function applyAssQuickTemplate(
  text: string,
  template: AssQuickTemplate,
  playRes: PlayRes = DEFAULT_PLAY_RES
): string {
  const safeW = playRes.width > 0 ? playRes.width : DEFAULT_PLAY_RES.width;
  const safeH = playRes.height > 0 ? playRes.height : DEFAULT_PLAY_RES.height;
  const cx = Math.round(safeW / 2);
  const cy = Math.round(safeH / 2);
  const top = Math.round(safeH * 0.12);

  switch (template) {
    case 'sign_top':
      return upsertVisualAssTags(text, {
        an: 8,
        pos: { x: cx, y: top },
        fad: { fadeIn: 150, fadeOut: 150 },
      });
    case 'sign_center':
      return upsertVisualAssTags(text, {
        an: 5,
        pos: { x: cx, y: cy },
        fad: { fadeIn: 150, fadeOut: 150 },
      });
    case 'song_fade':
      return upsertVisualAssTags(text, {
        an: 8,
        fad: { fadeIn: 300, fadeOut: 300 },
      });
    case 'reset':
      return upsertVisualAssTags(text, {
        pos: null,
        frz: null,
        fscx: null,
        fscy: null,
        an: null,
        fad: null,
      });
  }
}
