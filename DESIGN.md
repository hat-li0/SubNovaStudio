# SubNova Studio — Design System (`DESIGN.md`)

## 1. Visual Direction & Mood
- **Style:** Precision Dark Media Studio (inspired by Linear, Raycast, and DaVinci Resolve).
- **Goal:** Zero eye strain during long subtitle editing sessions, zero color cast around 10-bit anime playback (`libmpv`), high information density with crisp visual hierarchy.
- **Strict Bans (Never Use):**
  - NO generic AI purple/violet/magenta gradients or neon glow shadows.
  - NO heavy glassmorphism/blur behind readable subtitle tables.
  - NO oversized marketing hero paddings or bouncy decorative animations.

## 2. Color Tokens (Dark-First, WCAG AA >= 4.5:1)
- **Surfaces (Elevation by subtle lightness, not heavy drop shadows):**
  - `--bg-canvas`: `#0A0B0E` (App frame & video player surround)
  - `--bg-surface`: `#111318` (Sidebars, subtitle table panel, primary containers)
  - `--bg-elevated`: `#181B22` (Toolbars, modals, popovers, selected subtitle row)
  - `--bg-hover`: `#1F242D` (Interactive row/button hover state)
- **Borders (Hairline precision):**
  - `--border-subtle`: `rgba(255, 255, 255, 0.07)`
  - `--border-default`: `rgba(255, 255, 255, 0.12)`
  - `--border-strong`: `rgba(255, 255, 255, 0.20)`
- **Text:**
  - `--text-primary`: `#F3F4F6` (Primary Arabic/English labels & active cue text)
  - `--text-secondary`: `#9CA3AF` (Metadata, secondary columns, inactive tabs)
  - `--text-muted`: `#6B7280` (Placeholders, disabled states)
- **Brand & Semantic Accents:**
  - `--accent-primary`: `#38BDF8` (Primary CTA, active playhead, focus ring — use `#06131C` text on solid primary buttons)
  - `--accent-hover`: `#0EA5E9`
  - `--accent-soft`: `rgba(56, 189, 248, 0.14)` (Selected tab/badge tint)
  - `--status-success`: `#22C55E` (Translated / verified cue)
  - `--status-warning`: `#F59E0B` (High CPS, long line, timing overlap, AI batch running)
  - `--status-danger`: `#EF4444` (Error, API/GGUF failure, destructive action)

## 3. Typography & Arabic RTL Rules
- **UI Font (Arabic + Latin):** `'IBM Plex Sans Arabic', 'Segoe UI', system-ui, sans-serif`
- **Monospace Font (Timecodes, ASS tags, CPS, Model IDs):** `'JetBrains Mono', 'Cascadia Code', monospace` with `font-variant-numeric: tabular-nums`.
- **Mandatory BiDi Isolation:**
  - Root layout is Arabic `dir="rtl"`. Use CSS logical properties (`ms-*`, `me-*`, `ps-*`, `pe-*`, `start`, `end`) instead of `left`/`right`.
  - Force `dir="ltr"` and `unicode-bidi: isolate` on all timecodes (`00:01:23.450`), ASS override tags (`{\an8}`), file paths, shortcut keys, and numeric counters.
- **Type Scale:**
  - Window/Section Title: `15px`–`16px`, weight `600`, tight tracking.
  - Subtitle Cue Text: `14px`, line-height `1.6` (comfortable Arabic diacritic & multi-line legibility).
  - Table Headers / Metadata / Badges: `12px`, weight `500`.

## 4. Layout, Density & Component Geometry
- **Radii:** Panels/Modals `10px`, Buttons/Inputs `6px`, Status Badges/Pills `4px`.
- **Spacing Scale:** `4px` base unit (`4, 8, 12, 16, 20, 24`). Keep studio toolbars compact (`36px`–`40px` height).
- **Subtitle Editor Rows:** Clear 2px start-edge indicator bar (`border-inline-start`) for active/selected cue; distinct visual separation between Original Source and Arabic Translation columns.
- **Interactive States:** Every clickable control must define `:hover`, `:focus-visible` (`2px solid var(--accent-primary)`), `:disabled`, and loading/empty states.
- **Responsive Breakpoints:**
  - **Desktop (`>= 1024px`):** Split studio workspace (video preview + inspector + dense subtitle grid).
  - **Android / Compact (`<= 640px`):** Stacked layout with bottom action bar, `44px` minimum touch targets, zero horizontal scroll overflow.