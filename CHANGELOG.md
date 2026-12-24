# Changelog

All notable changes to SubNova Studio are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.1.0] - 2026-12-24

### Added

#### Wave 1 — Core Arabic Subtitle Quality & Bundle Portability
- **Arabic orphan-safe line breaking & Smart BiDi**: Prevents dangling single-word orphans and improves bidirectional punctuation handling in Arabic subtitle lines.
- **Scene cut detection & subtitle snap-to-scene**: Detects video scene boundaries (`GET /media/scene-cuts` / `POST /qa-sync/snap-scenes`) and snaps cue timings cleanly to nearby cuts.
- **Portable `.subnova-pack` bundles**: Exports and imports Series Bible and work metadata as SHA-256 verified `.subnova-pack` archives with integrity checks.
- **Keyboard-First QA review mode**: Expanded QA Inspector workflows for rapid keyboard-driven subtitle review and fixing.

#### Wave 2 — Audio Auto-Sync, GPU Hardsub & Font Subsetting
- **Built-in Rust audio auto-sync**: Aligns subtitle cues against reference audio using FFT/RMS envelope correlation (`POST /qa-sync/audio-auto-sync`).
- **Automatic GPU hardsub encoder detection**: Probes available hardware encoders (`GET /media/encoders`: `h264_nvenc`, `h264_amf`, `h264_qsv`) with automatic `libx264` software fallback.
- **ASS font subsetting**: Subsets embedded fonts during muxing and hardsub export to keep output packages lean.

#### Wave 3 — Subtitle Research & Visual Context
- **OpenSubtitles 64-bit hash subtitle fetcher**: Searches and downloads matching reference subtitles via `/research/subtitles/*` using OpenSubtitles API keys configured through Settings / `SecretVault` or `OPENSUBTITLES_API_KEY`.
- **Bounded VLM visual context frame extraction**: Extracts bounded preview frames (`POST /media/frame-preview`) to provide visual context for translation and review.

#### Wave 4 — Shorts Karaoke, Diarization & Visual Typesetting
- **Whisper word-level Shorts/Reels ASS karaoke export**: Exports word-timed vertical ASS karaoke subtitles (`POST /projects/:project_id/export-shorts-ass`) alongside optional vocal isolation support.
- **Speaker diarization mapped to Series Bible**: Runs optional ONNX-based speaker diarization (`POST /media/diarize/:project_id`) with graceful fallback when `data/models/*` is absent, and maps detected speakers to Series Bible character cards (`speaker_map` API).
- **Interactive visual ASS typesetting canvas overlay**: Adds live canvas manipulation for ASS positioning, scaling, fading, and override tags (`AssCanvasOverlay` and `assVisualTags.ts`).

#### Startup & Reliability
- **`GET /api/ready` readiness endpoint**: Returns static `{"status":"ready"}` with zero DB queries, process spawns, or network probes for fast desktop startup handshakes.
- **SQLite schema v3 migration**: Extends schema to v3 (`cues.word_timings_json` and `projects.speaker_map_json`) with automatic timestamped pre-migration backup (`*.sqlite3.bak`, retaining the latest 5 backups).

### Changed
- **Desktop performance defaults (`crates/subnova-core/src/desktop_prefs.rs`)**: Changed defaults to `disable_webview_gpu: false` and `lower_backend_priority: false` for hardware-accelerated WebView2 rendering while preserving saved user overrides and automatic RTSS (`RTSS.exe`) GPU-disable protection.
- **Offline-first local typography**: Removed external Google Fonts stylesheet requests from `frontend/index.html` and registered bundled `/fonts/Cairo.ttf` with `font-display: swap` and system Arabic/Latin/monospace fallbacks in `frontend/src/index.css`.
- **Boot screen shell**: Replaced the blank `null` gate during `bootstrapTauriSession()` in `frontend/src/App.tsx` with a zero-dependency dark studio boot shell (`#090B0E`).
- **Tauri version & build cleanup**: Aligned `src-tauri/tauri.conf.json` and workspace version to `2.1.0`; removed the unused `vendor-wavesurfer` manualChunk rule from `frontend/vite.config.ts`.

### Performance
- **Startup readiness handshake**: Switched `wait_for_health_ready(port)` in `src-tauri/src/main.rs` from `/api/health` to `GET /api/ready` with 20 ms polling, cutting readiness wait from ~600+ ms (blocked by local Ollama probe timeout) to `< 5 ms`.
- **Eager JS bundle reduction**: Reduced eager JavaScript payload from **953.24 KB raw / 243.33 KB gzip** to **673.48 KB raw / 184.62 KB gzip** (-279.76 KB raw / -58.71 KB gzip).
- **Total eager JS + CSS reduction**: Reduced total eager JS + CSS payload from **1,005.40 KB raw / 253.19 KB gzip** to **727.12 KB raw / 194.71 KB gzip** (-278.28 KB raw / -58.48 KB gzip).
- **Lazy code splitting**: Split 15 modal chunks (`CommandPalette`, `ProjectsHub`, `TrackExtractorModal`, `ExportMuxModal`, `ProviderSettingsModal`, `SupportProjectModal`, `OnboardingWizardModal`, `SeriesBibleModal`, `WhisperModal`, `UpdateBannerModal`, `SnapshotDiffModal`, `BatchQueueModal`, `WorkStudioModal`, `DeepResearchModal`, and `FontBrowserModal`) plus lazy `AssCanvasOverlay` behind `React.lazy` + `Suspense`, mounting each only when open or active.
- **Deferred update check**: Moved the 4,000 ms startup update check trigger out of `UpdateBannerModal` into a dynamic `import('../../services/updater')` in `AppShell.tsx` so startup never pulls modal bundles eagerly.
- **Zero render-blocking external fonts**: Eliminated external Google Fonts network requests on startup.
- **Database open fast-path**: Short-circuited `init_schema()` in `crates/subnova-db/src/lib.rs` to return early when `user_version == CURRENT_SCHEMA_VERSION` and the `projects` table exists.

### Security
- **M1 — Schema v3 version bump guard (`crates/subnova-db/src/lib.rs`)**: Prevented `apply_v2_series_bible` from prematurely bumping `user_version` to `3` before `apply_v3_multimodal` completes; added a regression test covering v2 -> v3 upgrade and fast-path reopening.
- **M2 — Subtitle download path & extension validation (`crates/subnova-server/src/routes/research_subs.rs`)**: Rejected UNC network paths (`\\` / `//`) and enforced a strict subtitle extension allowlist (`.srt`, `.ass`, `.ssa`, `.vtt`, `.sub`, defaulting extensionless names to `.srt`) before atomic write.
- **M3 — Media route canonicalization & error redaction (`crates/subnova-server/src/routes/media.rs`, `crates/subnova-server/src/routes/diarization.rs`)**: Enforced `is_allowed_media_extension` and `std::fs::canonicalize` on `preview_video_frame` and `diarize_project`, and removed raw filesystem paths from 400 error responses.
- **M4 — Subprocess timeouts in Whisper pipeline (`crates/subnova-media/src/whisper.rs`)**: Added explicit timeout handling with process-tree termination on timeout to `run_command_with_cancel` (300 s for FFmpeg audio extraction, 3,600 s for `whisper-cli` and GPU-to-CPU fallback).
- **L1 — Tightened Tauri CSP (`src-tauri/tauri.conf.json`)**: Removed `https://fonts.googleapis.com` and `https://fonts.gstatic.com` from `style-src` and `font-src` after switching to bundled local fonts.
- **L2 — Trusted-host allowlist scoping (`crates/subnova-server/src/middleware.rs`)**: Gated `"testserver"` and `"test"` host entries behind `#[cfg(test)]` so release builds only accept loopback hosts (`127.0.0.1`, `localhost`, `::1`, `*.localhost`).

## [2.0.1] - 2026-12-20

### Changed
- Maintenance patch following the initial v2.0.0 open-source release, preparing packaging, updater metadata, and stability fixes.

## [2.0.0] - 2026-12-18

### Added
- Initial open-source release (**GNU GPLv3**) of SubNova Studio built on Rust, Tauri v2, and React + TypeScript.
- Live `.ass` WebAssembly preview (`jassub`) with HarfBuzz Arabic shaping and bundled `Cairo.ttf`.
- 60 FPS interactive HTML5 Canvas audio waveform timeline with direct cue edge dragging and undo.
- Optional on-demand `whisper.cpp` download and transcription with SHA-256 verification and GPU/CPU fallback.
- Local (LM Studio, Ollama) and cloud AI translation workflows with Tag Guardian, Auto-QC, Series Bible, Works Archive bridge, and Batch Season Queue.
- SQLite WAL crash recovery, atomic file writes, constant-time session token authentication, and 1:1 English/Arabic UI with Windows `.srt` / `.ass` file associations.

[2.1.0]: https://github.com/hat-li0/SubNovaStudio/compare/v2.0.1...v2.1.0
[2.0.1]: https://github.com/hat-li0/SubNovaStudio/compare/v2.0.0...v2.0.1
[2.0.0]: https://github.com/hat-li0/SubNovaStudio/releases/tag/v2.0.0
