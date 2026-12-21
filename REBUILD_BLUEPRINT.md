# SubNova Studio 2.0 — Exhaustive Rust-First Polyglot Rebuild Blueprint

**Document Purpose:** Self-contained architectural, data, API, engine, UI, and behavioral specification reverse-engineered directly from the SubNova Studio 2.0 codebase. Designed to be dropped into a brand-new empty repository so an engineering agent can rebuild the entire application with 100% feature parity using a Rust-first polyglot architecture.

---

## 1. Target Polyglot Architecture (Rust-First Strategy)

### 1.1 System Overview
SubNova Studio 2.0 is a local-first, bilingual (English-to-Arabic / multilingual) AI subtitle translation, media extraction/muxing, QA linting, timing synchronization, and series knowledge-base ("Works Archive & Deep Research") workstation.

The rebuilt system supports two runtime modes:
1. **Primary Mode — Native Desktop App (Tauri v2):** Single native binary bundling the Rust core, Tauri WebView2 (Windows) / WebKit (macOS/Linux) host, embedded Axum localhost server (ephemeral port `127.0.0.1:0` with per-launch `X-SubNova-Token`), and static React/TypeScript frontend. Includes native Win32/OS file/folder/save dialogs, native file drag-and-drop path resolution, Windows DPAPI secret vault, RTSS/GPU WebView2 safety detection, and optional process priority lowering.
2. **Secondary Mode — Headless / Local Server Mode:** Standalone `subnova-server` binary (or `--headless` flag) running the same Axum HTTP + WebSocket server for browser-based access or automated integration testing, serving `frontend/dist` and exposing `/api/*`, `/media/*`, and `/ws`.

**Performance & Footprint Goals:**
- Eliminate Python 3.x + PyInstaller (`~120MB+` bundle, slow cold start, GIL contention).
- Target `< 15MB` core binary (excluding optional bundled FFmpeg/FFprobe sidecars), `< 300ms` cold startup, zero-copy subtitle parsing, lock-free/bounded async concurrency via `tokio`, and sub-millisecond SQLite reads via `rusqlite` WAL mode.

### 1.2 Language Allocation Matrix

| Layer / Capability | Chosen Language & Runtime | Rationale |
|---|---|---|
| Desktop Host & Windowing | **Rust (Tauri v2)** | Native WebView2/WebKit lifecycle, tiny binary, native file drag-drop (`tauri::DragDropEvent`), native OS dialogs (`tauri-plugin-dialog`), shell/explorer reveal (`tauri-plugin-opener`), single-instance & clean shutdown hooks. |
| Embedded HTTP + Range Media + WS | **Rust (Axum + Tokio + Tower-HTTP)** | `<video>` HTML5 playback and `wavesurfer.js` require HTTP `206 Partial Content` byte-range streaming; binary blob downloads and WebSocket `/ws` live progress push map cleanly to Axum on `127.0.0.1:<ephemeral_port>`. |
| SQLite Persistence & Migrations | **Rust (`rusqlite` bundled + `r2d2` or dedicated actor/pool)** | Eliminates Python `aiosqlite` thread overhead; enables synchronous compiled queries with WAL mode, `busy_timeout=5000`, and deterministic schema migrations. |
| Subtitle Parsers & Serializers | **Rust (`subnova-subtitles` crate)** | Replaces `pysubs2`. Pure Rust parsers/serializers for `.ass`/`.ssa`, `.srt`, `.vtt`, `.sbv`, `.sub` with exact header/style/event/override-tag preservation and zero-allocation line scanning. |
| Formatting Tag Isolation & Post-Processing | **Rust (`subnova-subtitles` + `subnova-ai`)** | Regex/state-machine isolation of ASS `{...}` override tags, `\N`/`\n`/`\h`, HTML tags (`<i>`, `<b>`, `<u>`, `<font>`), RTL/BiDi punctuation normalization, and untranslated/leakage verification. |
| AI / LLM Clients & Streaming | **Rust (`reqwest` + `serde_json` + `eventsource-stream`)** | Replaces `httpx`, `openai`, `anthropic` SDKs. Unified async streaming/non-streaming clients for Local (LM Studio, Ollama, llama.cpp, vLLM) and Cloud (OpenAI, Anthropic Claude, Google Gemini, DeepSeek, Groq, OpenRouter). |
| Prompt Building, Profiles & Session Cache | **Rust (`subnova-ai` crate)** | Exact Gemma 4, TranslateGemma, and preset prompt builders, KV-cache prefix stabilization (`session_cache`), JSON repairer (`json_repairer`), context overflow halving, and ID remapping. |
| Media Pipeline (FFmpeg / FFprobe) | **Rust (`tokio::process`) + External FFmpeg/FFprobe Binaries** | External `ffmpeg` and `ffprobe` binaries remain the industry standard for MKV/MP4 demuxing, audio waveform extraction, and soft/hard subtitle muxing. Rust orchestrates subprocesses, parses stderr progress, enforces timeouts, and kills process trees cleanly on cancel/exit. |
| Security & Secret Vault | **Rust (`windows-sys` DPAPI + `subtle`/`rand` + `url`/`ipnet`)** | Constant-time `X-SubNova-Token` comparison, SSRF IP/host validation, path traversal containment, and native Windows DPAPI `CryptProtectData` / `CryptUnprotectData` for `provider_keys.vault` (with OS keyring fallback on non-Windows). |
| Works Archive & Deep Research | **Rust (`subnova-research` crate)** | Wikipedia, AniList GraphQL, Jikan/MAL, TVMaze, and DuckDuckGo HTML scraping via `reqwest` + `scraper`, compiled into deterministic episode translation context. |
| Frontend UI | **TypeScript + React 18 + Tailwind CSS + Zustand** | Preserves 100% visual, RTL/LTR BiDi, virtualized grid (`@tanstack/react-virtual`), and waveform (`wavesurfer.js`) parity inside Tauri v2 WebView. |

**Explicitly Eliminated from New Repository:**
- Python 3.x runtime, `venv`, `requirements.txt`, `requirements-dev.txt`, `pytest.ini`
- FastAPI, Starlette, Uvicorn, Pydantic, `aiosqlite`, `httpx`, `openai` Python SDK, `anthropic` Python SDK, `pysubs2`, `python-multipart`, `python-dotenv`, `rich`
- `pywebview`, PySide6 QtWebEngine fallback, Microsoft Edge `--app` fallback, `desktop_launcher.py`
- PyInstaller (`subnova_studio.spec`, `build_exe.ps1`, `version_info.txt`), `run_desktop.bat`

### 1.3 Recommended New Repository Directory Structure

```text
subnova-studio-v2/
├── Cargo.toml                          # Cargo workspace manifest
├── Cargo.lock
├── crates/
│   ├── subnova-core/                   # Config, paths, security (DPAPI, SSRF, tokens), desktop_prefs, task_registry, presets
│   ├── subnova-db/                     # SQLite init, migrations, projects/lines/glossary/history/batch/works tables
│   ├── subnova-subtitles/              # ASS/SSA, SRT, VTT, SBV, SUB parsers/serializers, formatting_manager, qa_linter, sync_engine
│   ├── subnova-media/                  # FFprobe inspector, FFmpeg extractor & muxer, process tree killer, folder_scanner
│   ├── subnova-ai/                     # LLM adapters (local, openai, claude, gemini), prompt_builder, gemma4/translategemma profiles,
│   │                                   # json_repairer, context_translator, translation_postprocessor, translation_verifier,
│   │                                   # session_cache, translation_queue, batch_runner
│   ├── subnova-research/               # media_recognizer, web_research_sources, work_research_service, work_context_compiler
│   └── subnova-server/                 # Axum router, middleware (token, CORS, trusted host), /ws WebSocket manager, /media/stream Range handler
├── src-tauri/
│   ├── Cargo.toml                      # Tauri v2 desktop binary crate
│   ├── tauri.conf.json                 # Window config (1380x880, min 1080x680, #090B0E), CSP, bundle settings
│   ├── capabilities/
│   │   └── default.json                # Tauri v2 dialog, opener, drag-drop permissions
│   ├── icons/                          # SubNovaStudio.ico & PNG icon set
│   └── src/
│       ├── main.rs                     # Entrypoint, WebView2 GPU/RTSS guard, process priority, Axum spawn, Tauri setup
│       └── commands.rs                 # Tauri IPC commands (pick_folder, pick_file, pick_save_file, reveal_in_explorer, get_session_bootstrap)
├── frontend/
│   ├── package.json
│   ├── index.html
│   ├── vite.config.ts
│   ├── tailwind.config.js
│   ├── postcss.config.js
│   ├── tsconfig.json
│   ├── tsconfig.node.json
│   ├── public/
│   │   └── favicon.svg
│   └── src/                            # Copied directly from subnova-studio/frontend/src (authoritative UI contract; see Sec 7)
├── tests/
│   ├── fixtures/                       # Copied directly: arabic_sub.ass, test_sub.srt, sample payloads
│   └── integration_tests.rs            # End-to-end API, DB, parser, AI mock, and batch tests
└── README.md
```

**Frontend Carry-Over Rule:** `subnova-studio/frontend/` and `tests/fixtures/` (`arabic_sub.ass`, `test_sub.srt`) are copied directly into the new repository as the authoritative UI contract. The Rust Axum backend MUST match `frontend/src/services/api.ts` and `frontend/src/services/batchApi.ts` wire-for-wire, requiring only minimal Tauri v2 integration hooks (session token bootstrap, native drag-drop `subnova:native-drop` event bridge, and native OS file/folder/save dialogs) wired into the copied frontend.

### 1.4 Concrete Crate & Package Mapping

| Old Python / Build Dependency | New Rust Crate / Frontend Package | Role in Rebuild |
|---|---|---|
| `fastapi` + `uvicorn` + `websockets` | `axum` (`0.7`+, `ws` feature) + `tokio` (`full`) + `tower-http` (`fs`, `cors`, `trace`) | Embedded HTTP server, Range media streaming, WebSocket `/ws` |
| `pydantic` + `pydantic-settings` | `serde` + `serde_json` + `dotenvy` + `validator` (or custom validation) | Typed API contracts, config, `.env` loading |
| `aiosqlite` | `rusqlite` (`bundled` feature) + `r2d2_sqlite` (or single-writer + read pool) | Embedded SQLite with WAL mode & zero external DLLs |
| `httpx` + `openai` + `anthropic` | `reqwest` (`json`, `stream`, `rustls-tls`) + `eventsource-stream` + `futures-util` | Async HTTP, SSE streaming, local/cloud LLM calls, web research |
| `pysubs2` | Custom `subnova-subtitles` crate (`nom` or hand-written state machine + `encoding_rs` + `chardetng`) | `.ass`/`.ssa`/`.srt`/`.vtt`/`.sbv`/`.sub` parsing, encoding detection, exact round-trip |
| `python-multipart` | `axum::extract::Multipart` | File upload handling |
| `pywebview` / `PySide6` | `tauri` (`2.x`) + `tauri-plugin-dialog` + `tauri-plugin-opener` | Native desktop WebView2 window, drag-drop, OS dialogs |
| `ctypes` DPAPI / `secrets` | `windows-sys` (`Win32_Security_Cryptography`, `Win32_System_Threading`, `Win32_System_Memory`) + `rand` + `subtle` + `base64` | DPAPI `provider_keys.vault`, RTSS detection, process priority, constant-time token auth |
| `urllib.parse` + `ipaddress` | `url` + `ipnet` | SSRF `validate_endpoint_url` and origin checks |
| `re` + `difflib` | `regex` + `strsim` | Formatting tag isolation, QA linting, fuzzy title matching |
| `BeautifulSoup` / regex HTML | `scraper` | Web research HTML extraction (DuckDuckGo / Wikipedia) |
| `pytest` + `pytest-asyncio` | `cargo test` + `tokio::test` + `wiremock` / `axum::test` + `tempfile` | Unit and integration testing |
| Frontend (`package.json`) | `react@^18.3.1`, `react-dom@^18.3.1`, `zustand@^4.5.5`, `@tanstack/react-virtual@^3.14.26`, `wavesurfer.js@^7.8.14`, `lucide-react@^1.16.0`, `clsx`, `tailwind-merge`, `tailwindcss@^3.4.17`, `vite@^5.4.21`, `typescript@~5.6.2` | Identical UI stack inside Tauri WebView |

---

## 2. Complete Source-to-Blueprint Coverage Matrix

Every source, configuration, desktop, build, test asset, and test file in the repository is accounted for below.

| Original Repository File | Original Responsibility | Target Language & Module in New Repo | Blueprint Section |
|---|---|---|---|
| `.gitignore` | Git ignore rules for venv, build, data, node_modules | Root `.gitignore` (adapted for `target/`, `dist/`) | Sec 1.3 |
| `pytest.ini` | Pytest configuration and asyncio mode | Eliminated (replaced by `Cargo.toml` test config) | Sec 1.2, Sec 8 |
| `run_desktop.bat` | Root Windows batch launcher | Eliminated (replaced by native Tauri executable) | Sec 1.2 |
| `subnova-studio/run_desktop.bat` | Studio Windows batch launcher | Eliminated (replaced by native Tauri executable) | Sec 1.2 |
| `subnova-studio/build_exe.ps1` | PyInstaller + frontend build script | Eliminated (replaced by `cargo tauri build`) | Sec 1.2, Sec 9 |
| `subnova-studio/subnova_studio.spec` | PyInstaller bundle spec | Eliminated (replaced by `src-tauri/tauri.conf.json`) | Sec 1.2 |
| `subnova-studio/version_info.txt` | Windows PE version metadata | `src-tauri/tauri.conf.json` & `Cargo.toml` metadata | Sec 1.3 |
| `subnova-studio/desktop/desktop_launcher.py` | Crash hooks, RTSS/GPU check, uvicorn thread, pywebview/Edge/PySide6 window, native drop | `src-tauri/src/main.rs` + `src-tauri/src/commands.rs` | Sec 1, Sec 3, Sec 5 |
| `subnova-studio/backend/requirements.txt` | Python runtime dependencies | `Cargo.toml` workspace dependencies | Sec 1.4 |
| `subnova-studio/backend/requirements-dev.txt` | Python dev/test dependencies | `[dev-dependencies]` in `Cargo.toml` | Sec 1.4 |
| `subnova-studio/backend/app/main.py` | FastAPI app, lifespan, middleware (TrustedHost, token, CORS), `/media/stream`, `/ws`, SPA static | `crates/subnova-server/src/lib.rs` | Sec 4, Sec 5 |
| `subnova-studio/backend/app/core/config.py` | Env settings, writable DATA_DIR fallback, default local AI URLs, API key env vars | `crates/subnova-core/src/config.rs` | Sec 4, Sec 5 |
| `subnova-studio/backend/app/core/security.py` | SSRF validator, WS origin check, session token verify, Windows DPAPI `SecretVault` | `crates/subnova-core/src/security.rs` | Sec 5 |
| `subnova-studio/backend/app/core/desktop_prefs.py` | `desktop_prefs.json` load/save, Windows process priority, GPU disable env | `crates/subnova-core/src/desktop_prefs.rs` | Sec 3, Sec 4, Sec 5 |
| `subnova-studio/backend/app/core/path_utils.py` | Stem cleaning, `.ara.` naming, internal dir guard, dest resolution, Win32 native dialogs, Explorer reveal | `crates/subnova-core/src/path_utils.rs` + `src-tauri/src/commands.rs` | Sec 3, Sec 4, Sec 6 |
| `subnova-studio/backend/app/core/task_registry.py` | In-memory cancellation token registry (`asyncio.Event` by `task_id`) | `crates/subnova-core/src/task_registry.rs` (`CancellationToken` map) | Sec 4, Sec 6 |
| `subnova-studio/backend/app/core/interfaces.py` | Abstract base classes `ISubtitleParser`, `ITranslator`, `IMediaAdapter` | Rust traits in `subnova-subtitles`, `subnova-ai`, `subnova-media` | Sec 6 |
| `subnova-studio/backend/app/core/models.py` | Core Pydantic models for projects, lines, glossary, QA, sync, translation, media | `crates/subnova-core/src/models.rs` | Sec 5, Sec 6 |
| `subnova-studio/backend/app/core/batch_models.py` | Batch job, episode item, folder scan models | `crates/subnova-core/src/batch_models.rs` | Sec 5, Sec 6 |
| `subnova-studio/backend/app/core/work_models.py` | Works Archive, Character, Glossary, Alias, Research models | `crates/subnova-core/src/work_models.rs` | Sec 4, Sec 5 |
| `subnova-studio/backend/app/core/presets.py` | Translation presets (`best_quality`, `balanced`, `best_performance`, `anime_context`, `custom`), `translation_settings.json` | `crates/subnova-core/src/presets.rs` | Sec 4, Sec 5, Sec 6, App A |
| `subnova-studio/backend/data/desktop_prefs.json` | Default desktop GPU/priority prefs | Runtime seed in `DATA_DIR/desktop_prefs.json` | Sec 4 |
| `subnova-studio/backend/data/translation_settings.json` | Default preset & batch_size | Runtime seed in `DATA_DIR/translation_settings.json` | Sec 4 |
| `subnova-studio/backend/data/test_assets/arabic_sub.ass` | ASS test fixture | `tests/fixtures/arabic_sub.ass` | Sec 8 |
| `subnova-studio/backend/data/test_assets/test_sub.srt` | SRT test fixture | `tests/fixtures/test_sub.srt` | Sec 8 |
| `subnova-studio/backend/app/api/websocket_manager.py` | Active WebSocket connection set & JSON broadcast | `crates/subnova-server/src/ws.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_health.py` | Health, runtime diagnostics, desktop prefs, native dialogs, API key vault, presets | `crates/subnova-server/src/routes/health.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_projects.py` | Project CRUD, subtitle upload/import, path import, export/save, lines/glossary/backup | `crates/subnova-server/src/routes/projects.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_media.py` | FFprobe inspect, stream extract, waveform extract, media muxing, task cancel | `crates/subnova-server/src/routes/media.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_translate.py` | Start/pause/resume/cancel translation, job status, provider models/test | `crates/subnova-server/src/routes/translate.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_qa_sync.py` | Run QA lint, shift timing, stretch FPS, snap to keyframes | `crates/subnova-server/src/routes/qa_sync.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_batch.py` | Scan folder, start/pause/resume/cancel/delete batch jobs, get batch status | `crates/subnova-server/src/routes/batch.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_sessions.py` | Session cache stats, clear session cache | `crates/subnova-server/src/routes/sessions.rs` | Sec 5 |
| `subnova-studio/backend/app/api/routes_works.py` | Works CRUD, characters, glossary, aliases, research, media recognition, export/import | `crates/subnova-server/src/routes/works.rs` | Sec 5 |
| `subnova-studio/backend/app/adapters/media/ffprobe_inspector.py` | FFprobe JSON stream/format/keyframe inspection | `crates/subnova-media/src/ffprobe.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/media/ffmpeg_extractor.py` | Subtitle track extraction & 16kHz mono WAV/MP3 waveform extraction | `crates/subnova-media/src/extractor.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/media/ffmpeg_muxer.py` | Soft-sub MKV/MP4 muxing & ASS/SRT hard-burn video encoding | `crates/subnova-media/src/muxer.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/parsers/parser_factory.py` | Extension-based parser/serializer dispatch & encoding detection | `crates/subnova-subtitles/src/factory.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/parsers/ass_parser.py` | ASS/SSA parser/serializer preserving `[Script Info]`, `[V4+ Styles]`, events | `crates/subnova-subtitles/src/ass.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/parsers/srt_parser.py` | SubRip `.srt` parser/serializer with RTL BiDi & HTML tag support | `crates/subnova-subtitles/src/srt.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/parsers/vtt_parser.py` | WebVTT `.vtt` parser/serializer | `crates/subnova-subtitles/src/vtt.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/parsers/sbv_parser.py` | YouTube `.sbv` parser/serializer | `crates/subnova-subtitles/src/sbv.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/parsers/sub_parser.py` | MicroDVD `.sub` frame-based parser/serializer | `crates/subnova-subtitles/src/sub.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/translators/translator_factory.py` | Provider factory routing to Local, OpenAI, Claude, Gemini | `crates/subnova-ai/src/factory.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/translators/local_adapter.py` | LM Studio, Ollama, llama.cpp, vLLM client, model listing, fail-fast, streaming | `crates/subnova-ai/src/local.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/translators/openai_adapter.py` | OpenAI / DeepSeek / Groq / OpenRouter compatible client | `crates/subnova-ai/src/openai.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/translators/claude_adapter.py` | Anthropic Claude Messages API client | `crates/subnova-ai/src/claude.rs` | Sec 6 |
| `subnova-studio/backend/app/adapters/translators/gemini_adapter.py` | Google Gemini GenerateContent API client | `crates/subnova-ai/src/gemini.rs` | Sec 6 |
| `subnova-studio/backend/app/services/prompt_builder.py` | System/user prompt construction, glossary/work context injection, KV-prefix stability | `crates/subnova-ai/src/prompt_builder.rs` | Sec 6 |
| `subnova-studio/backend/app/services/context_translator.py` | Sliding context window & batch translation orchestration | `crates/subnova-ai/src/context_translator.rs` | Sec 6 |
| `subnova-studio/backend/app/services/formatting_manager.py` | ASS override tag & HTML/newline placeholder isolation and restoration | `crates/subnova-subtitles/src/formatting.rs` | Sec 6 |
| `subnova-studio/backend/app/services/gemma4_profile.py` | Gemma 4 model detection, reasoning stripping, KV-prefix & temperature tuning | `crates/subnova-ai/src/gemma4_profile.rs` | Sec 6 |
| `subnova-studio/backend/app/services/translategemma_profile.py` | TranslateGemma model detection, single/micro-batch plain-text prompt profile | `crates/subnova-ai/src/translategemma_profile.rs` | Sec 6 |
| `subnova-studio/backend/app/services/json_repairer.py` | Malformed LLM JSON recovery, markdown fence stripping, ID/text extraction | `crates/subnova-ai/src/json_repairer.rs` | Sec 6 |
| `subnova-studio/backend/app/services/translation_postprocessor.py` | Arabic punctuation, tag/line-break repair, placeholder restoration, cleanup | `crates/subnova-ai/src/postprocessor.rs` | Sec 6 |
| `subnova-studio/backend/app/services/translation_verifier.py` | Untranslated/English-leakage/hallucination detection and targeted retry pass | `crates/subnova-ai/src/verifier.rs` | Sec 6 |
| `subnova-studio/backend/app/services/qa_linter.py` | CPS, CPL, min/max duration, overlap, untranslated, glossary, formatting QA checks | `crates/subnova-subtitles/src/qa_linter.rs` | Sec 6 |
| `subnova-studio/backend/app/services/sync_engine.py` | Constant time shift, FPS stretch, keyframe snapping | `crates/subnova-subtitles/src/sync_engine.rs` | Sec 6 |
| `subnova-studio/backend/app/services/folder_scanner.py` | Recursive folder scan pairing video files with matching subtitle tracks | `crates/subnova-media/src/folder_scanner.rs` | Sec 6 |
| `subnova-studio/backend/app/services/batch_runner.py` | Multi-episode batch queue execution, pause/resume/cancel, context halving, ID remap | `crates/subnova-ai/src/batch_runner.rs` | Sec 6 |
| `subnova-studio/backend/app/services/media_recognizer.py` | Filename/Anitomy-style parser for title, season, episode, fansub, resolution | `crates/subnova-research/src/recognizer.rs` | Sec 6 |
| `subnova-studio/backend/app/services/web_research_sources.py` | AniList, Jikan/MAL, Wikipedia, TVMaze, DuckDuckGo fetchers | `crates/subnova-research/src/sources.rs` | Sec 6 |
| `subnova-studio/backend/app/services/work_research_service.py` | Multi-source deep research orchestrator + LLM synthesis into characters/glossary | `crates/subnova-research/src/research_service.rs` | Sec 6 |
| `subnova-studio/backend/app/services/work_context_compiler.py` | Compiles Work Bible (characters, terms, style, synopsis) into prompt context | `crates/subnova-research/src/context_compiler.rs` | Sec 6 |
| `subnova-studio/backend/app/services/session_cache.py` | In-memory & SQLite translation session/KV-prefix cache with TTL/LRU | `crates/subnova-ai/src/session_cache.rs` | Sec 4, Sec 6 |
| `subnova-studio/backend/app/workers/db.py` | Core SQLite schema (`projects`, `subtitle_lines`, `glossary`, `translation_jobs`, `backups`) | `crates/subnova-db/src/projects_db.rs` | Sec 4 |
| `subnova-studio/backend/app/workers/batch_db.py` | Batch SQLite schema (`batch_jobs`, `batch_items`) | `crates/subnova-db/src/batch_db.rs` | Sec 4 |
| `subnova-studio/backend/app/workers/work_archive_db.py` | Works Archive SQLite schema (`works`, `work_characters`, `work_glossary`, `work_aliases`, `work_research_runs`, `work_episodes`) | `crates/subnova-db/src/works_db.rs` | Sec 4 |
| `subnova-studio/backend/app/workers/translation_queue.py` | Async single-project translation job worker with WS progress, pause/resume/cancel | `crates/subnova-ai/src/translation_queue.rs` | Sec 6 |
| `subnova-studio/frontend/package.json` | Frontend npm dependencies & scripts | `frontend/package.json` | Sec 1.4 |
| `subnova-studio/frontend/vite.config.ts` | Vite dev proxy & build config | `frontend/vite.config.ts` | Sec 1.3 |
| `subnova-studio/frontend/tsconfig.json` | TypeScript compiler config | `frontend/tsconfig.json` | Sec 1.3 |
| `subnova-studio/frontend/tsconfig.node.json` | Vite node TypeScript config | `frontend/tsconfig.node.json` | Sec 1.3 |
| `subnova-studio/frontend/tailwind.config.js` | Obsidian theme colors & Cairo/Inter/JetBrains Mono fonts | `frontend/tailwind.config.js` | Sec 7 |
| `subnova-studio/frontend/postcss.config.js` | PostCSS Tailwind + Autoprefixer | `frontend/postcss.config.js` | Sec 1.3 |
| `subnova-studio/frontend/index.html` | HTML shell, Google Fonts, dark class | `frontend/index.html` | Sec 7 |
| `subnova-studio/frontend/public/favicon.svg` | SVG app icon | `frontend/public/favicon.svg` | Sec 1.3 |
| `subnova-studio/frontend/src/main.tsx` | React root mount & error boundary | `frontend/src/main.tsx` | Sec 7 |
| `subnova-studio/frontend/src/App.tsx` | Top-level app bootstrap, WS init, token extraction | `frontend/src/App.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/index.css` | Tailwind layers, custom scrollbars, RTL/BiDi styles | `frontend/src/index.css` | Sec 7 |
| `subnova-studio/frontend/src/core/types.ts` | Core TypeScript interfaces | `frontend/src/core/types.ts` | Sec 7 |
| `subnova-studio/frontend/src/core/batchTypes.ts` | Batch TypeScript interfaces | `frontend/src/core/batchTypes.ts` | Sec 7 |
| `subnova-studio/frontend/src/core/locales.ts` | Complete `en` and `ar` localization dictionary | `frontend/src/core/locales.ts` | Sec 7 |
| `subnova-studio/frontend/src/core/errorFormatter.ts` | Human-readable localized error formatter | `frontend/src/core/errorFormatter.ts` | Sec 7 |
| `subnova-studio/frontend/src/core/subtitleLayout.ts` | ASS/SRT line wrapping & display layout helpers | `frontend/src/core/subtitleLayout.ts` | Sec 7 |
| `subnova-studio/frontend/src/core/translationStatus.ts` | Translation status badge/color helpers | `frontend/src/core/translationStatus.ts` | Sec 7 |
| `subnova-studio/frontend/src/core/demoProject.ts` | Built-in demo project generator | `frontend/src/core/demoProject.ts` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/services/api.ts` | HTTP + WS + token-authenticated blob/stream API client | `frontend/src/services/api.ts` (augmented with Tauri IPC where appropriate) | Sec 5, Sec 7 |
| `subnova-studio/frontend/src/services/batchApi.ts` | Batch API client | `frontend/src/services/batchApi.ts` | Sec 5, Sec 7 |
| `subnova-studio/frontend/src/services/mediaTasks.ts` | Media extraction/muxing task polling & WS binding | `frontend/src/services/mediaTasks.ts` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/store/projectStore.ts` | Active project, lines, selection, save, export, undo integration | `frontend/src/store/projectStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/settingsStore.ts` | Provider settings, presets, desktop prefs, localStorage sync | `frontend/src/store/settingsStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/batchStore.ts` | Batch folder scan & active batch queue state | `frontend/src/store/batchStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/worksStore.ts` | Works Archive, characters, glossary, deep research state | `frontend/src/store/worksStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/taskStore.ts` | Global background/media task progress center state | `frontend/src/store/taskStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/playerStore.ts` | Video/audio playback time, duration, play/pause, rate | `frontend/src/store/playerStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/historyStore.ts` | Undo/Redo stack for subtitle edits | `frontend/src/store/historyStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/i18nStore.ts` | Active language (`ar`/`en`), RTL/LTR dir switcher | `frontend/src/store/i18nStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/store/toastStore.ts` | Toast notification queue | `frontend/src/store/toastStore.ts` | Sec 7 |
| `subnova-studio/frontend/src/components/common/ConfirmDialog.tsx` | Reusable confirmation modal | `frontend/src/components/common/ConfirmDialog.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/common/ErrorBoundary.tsx` | React crash recovery boundary | `frontend/src/components/common/ErrorBoundary.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/common/SplitPaneResizer.tsx` | Draggable split-pane divider | `frontend/src/components/common/SplitPaneResizer.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/common/TaskProgressCenter.tsx` | Floating/docked background task progress drawer | `frontend/src/components/common/TaskProgressCenter.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/common/ToastContainer.tsx` | Toast renderer | `frontend/src/components/common/ToastContainer.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/layout/AppShell.tsx` | Main workspace layout, global shortcuts, native drop listener, modals | `frontend/src/components/layout/AppShell.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/layout/CommandPalette.tsx` | Ctrl+K command palette with search & keyboard navigation | `frontend/src/components/layout/CommandPalette.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/layout/ProjectsHub.tsx` | Home hub: import file, open folder, recent projects, demo | `frontend/src/components/layout/ProjectsHub.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/layout/RecentProjectsList.tsx` | Recent projects list with resume/delete | `frontend/src/components/layout/RecentProjectsList.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/layout/Sidebar.tsx` | Left/Right tool tab switcher (AI, Glossary, QA, Sync, Works) | `frontend/src/components/layout/Sidebar.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/layout/TopBar.tsx` | Project title, undo/redo, save/export, batch, settings, lang toggle | `frontend/src/components/layout/TopBar.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/modals/BatchEpisodeRow.tsx` | Single episode row in Batch Queue modal | `frontend/src/components/modals/BatchEpisodeRow.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/modals/BatchOptionsCard.tsx` | Batch options (preset, skip translated, work link, concurrency) | `frontend/src/components/modals/BatchOptionsCard.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/modals/BatchQueueModal.tsx` | Batch folder translation modal | `frontend/src/components/modals/BatchQueueModal.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/CharacterEditorModal.tsx` | Add/edit work character modal | `frontend/src/components/modals/CharacterEditorModal.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/modals/DeepResearchModal.tsx` | Deep research query, source selection & synthesis modal | `frontend/src/components/modals/DeepResearchModal.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/ExportMuxModal.tsx` | Export & Video Muxing modal container | `frontend/src/components/modals/ExportMuxModal.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/ProviderSettingsModal.tsx` | Cloud/Local provider endpoints, DPAPI keys, desktop GPU/priority prefs | `frontend/src/components/modals/ProviderSettingsModal.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/SaveLocationBar.tsx` | Destination folder picker & writability indicator | `frontend/src/components/modals/SaveLocationBar.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/modals/SubtitleExportTab.tsx` | Subtitle format/encoding/save-to-disk/download tab | `frontend/src/components/modals/SubtitleExportTab.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/TrackExtractorModal.tsx` | Video subtitle/audio track selector & extractor modal | `frontend/src/components/modals/TrackExtractorModal.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/VideoMuxTab.tsx` | Soft-mux / Hard-burn FFmpeg muxing tab | `frontend/src/components/modals/VideoMuxTab.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/modals/WorkStudioModal.tsx` | Work Bible studio (info, characters, glossary, aliases, compiled prompt) | `frontend/src/components/modals/WorkStudioModal.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/panels/AIJobProgressCard.tsx` | Live translation progress, ETA, pause/resume/cancel card | `frontend/src/components/panels/AIJobProgressCard.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/panels/AIProviderPanel.tsx` | AI translation launcher, preset, work context, model config | `frontend/src/components/panels/AIProviderPanel.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/panels/AIProviderSelector.tsx` | Provider & model dropdown with health ping | `frontend/src/components/panels/AIProviderSelector.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/panels/GlossaryManager.tsx` | Project-level glossary CRUD & import/export | `frontend/src/components/panels/GlossaryManager.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/panels/QAInspector.tsx` | QA lint runner, severity filter, click-to-jump | `frontend/src/components/panels/QAInspector.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/panels/SyncToolsPanel.tsx` | Time shift, FPS stretch, keyframe snap UI | `frontend/src/components/panels/SyncToolsPanel.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/panels/WorksArchivePanel.tsx` | Works library browser, auto-recognize, link to project | `frontend/src/components/panels/WorksArchivePanel.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/workspace/BilingualSubtitleGrid.tsx` | Virtualized bilingual subtitle editor grid | `frontend/src/components/workspace/BilingualSubtitleGrid.tsx` | Sec 3, Sec 7 |
| `subnova-studio/frontend/src/components/workspace/SubtitleGridRow.tsx` | Individual subtitle row (index, time, source, target, status, QA) | `frontend/src/components/workspace/SubtitleGridRow.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/workspace/SubtitleGridToolbar.tsx` | Search/replace, filter, bulk select, add/delete line toolbar | `frontend/src/components/workspace/SubtitleGridToolbar.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/workspace/VideoPlayer.tsx` | HTML5 `<video>` with subtitle overlay & keyboard sync | `frontend/src/components/workspace/VideoPlayer.tsx` | Sec 7 |
| `subnova-studio/frontend/src/components/workspace/WaveformTimeline.tsx` | `wavesurfer.js` audio waveform & cue region markers | `frontend/src/components/workspace/WaveformTimeline.tsx` | Sec 7 |
| `subnova-studio/backend/tests/conftest.py` | Pytest fixtures, temp DB/data isolation | `tests/common/mod.rs` | Sec 8 |
| `subnova-studio/backend/tests/runtime_startup_check.py` | Startup smoke verification script | `cargo test --test startup_smoke` | Sec 8 |
| `subnova-studio/backend/tests/verify_edge_cases_and_core.py` | Core parser/formatting edge case assertions | `crates/subnova-subtitles` unit tests | Sec 8 |
| `subnova-studio/backend/tests/test_adapters_and_media_fixes.py` | Media adapter & FFmpeg flag/error tests | `crates/subnova-media` tests | Sec 8 |
| `subnova-studio/backend/tests/test_api_endpoints.py` | FastAPI endpoint contract tests | `crates/subnova-server` integration tests | Sec 8 |
| `subnova-studio/backend/tests/test_audit_fixes_20261207.py` | Security, null-guard & regression tests | `tests/audit_regressions.rs` | Sec 8 |
| `subnova-studio/backend/tests/test_batch5_fixes.py` | Batch 5 translation/UI/parser fixes | `tests/batch_regressions.rs` | Sec 8 |
| `subnova-studio/backend/tests/test_batch6_fixes.py` | Batch 6 translation/media/export fixes | `tests/batch_regressions.rs` | Sec 8 |
| `subnova-studio/backend/tests/test_batch7_fixes.py` | Batch 7 translation/QA/security fixes | `tests/batch_regressions.rs` | Sec 8 |
| `subnova-studio/backend/tests/test_batch_context_overflow_and_id_remap.py` | Context overflow halving & ID remapping tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_batch_folder_translation.py` | Folder scanning & batch runner tests | `crates/subnova-ai` + `subnova-media` tests | Sec 8 |
| `subnova-studio/backend/tests/test_batch_line_alignment_drift.py` | Batch line alignment drift prevention tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_batch_workers_temp.py` | Batch DB & temp worker cleanup tests | `crates/subnova-db` + `subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_export_and_saving.py` | Export naming, path resolution, collision numbering tests | `crates/subnova-core` + `subnova-server` tests | Sec 8 |
| `subnova-studio/backend/tests/test_final_untranslated_verification.py` | Untranslated line detection & retry verification tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_formatting_isolation_and_local_llm.py` | ASS tag isolation & local LLM adapter tests | `crates/subnova-subtitles` + `subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_full_suite_e2e.py` | End-to-end project -> translate -> QA -> export suite | `tests/e2e_workflow.rs` | Sec 8 |
| `subnova-studio/backend/tests/test_gemini_adapter.py` | Gemini API adapter request/response tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_gemma4_profile_and_kv_cache.py` | Gemma 4 profile & KV cache prefix stability tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_gemma4_reasoning_and_batch_fixes.py` | Gemma 4 reasoning tag stripping & batch tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_live_and_layout.py` | Subtitle layout & live WS progress tests | `crates/subnova-server` + `subnova-subtitles` tests | Sec 8 |
| `subnova-studio/backend/tests/test_lmstudio_failfast_and_models.py` | LM Studio fail-fast & model listing tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_media_recognizer_and_auto_bible.py` | Media title recognizer & auto-work creation tests | `crates/subnova-research` tests | Sec 8 |
| `subnova-studio/backend/tests/test_p1_p2_regressions.py` | P1/P2 critical regression tests | `tests/p1_p2_regressions.rs` | Sec 8 |
| `subnova-studio/backend/tests/test_parsers_and_sync.py` | ASS/SRT/VTT/SBV/SUB parser & sync engine tests | `crates/subnova-subtitles` tests | Sec 8 |
| `subnova-studio/backend/tests/test_performance_acceleration.py` | SQLite WAL, batching & caching performance tests | `crates/subnova-db` + `subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_progress_and_fast_loading.py` | Progress tracking & fast project load tests | `crates/subnova-server` + `subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_security_and_batch_upgrades.py` | Token auth, SSRF, DPAPI vault, traversal tests | `crates/subnova-core` + `subnova-server` tests | Sec 8 |
| `subnova-studio/backend/tests/test_session_cache_presets_and_tokens.py` | Session cache, translation presets & token tests | `crates/subnova-ai` + `subnova-core` tests | Sec 8 |
| `subnova-studio/backend/tests/test_style_preservation.py` | ASS style/header/override preservation tests | `crates/subnova-subtitles` tests | Sec 8 |
| `subnova-studio/backend/tests/test_translategemma_and_batch_resilience.py` | TranslateGemma profile & batch error recovery tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_translategemma_ass_pipeline_fixes.py` | TranslateGemma ASS pipeline & formatting tests | `crates/subnova-ai` + `subnova-subtitles` tests | Sec 8 |
| `subnova-studio/backend/tests/test_translategemma_fast_profile.py` | TranslateGemma fast profile batching tests | `crates/subnova-ai` tests | Sec 8 |
| `subnova-studio/backend/tests/test_works_archive_and_research.py` | Works Archive CRUD & Deep Research tests | `crates/subnova-db` + `subnova-research` tests | Sec 8 |


---

## 3. Exhaustive Feature & User-Flow Inventory

Every user-facing feature, background workflow, hidden utility, and edge-case behavior in SubNova Studio 2.0 is documented below end-to-end (Trigger -> Processing -> State Update -> UI Feedback -> Failure Handling).

### 3.1 Startup, Session Authentication & Initial Project Loading
1. **Desktop Launch & Session Token Bootstrap:**
   - **Trigger:** User launches the native desktop binary (or `subnova-server` in headless mode).
   - **Processing:**
     1. Rust host loads `DATA_DIR/desktop_prefs.json` (`disable_webview_gpu`, `lower_backend_priority`). On Windows, checks for RivaTuner Statistics Server (`RTSSSharedMemoryV2` shared memory mapping); if active, forces `--disable-gpu` on WebView2 regardless of pref. Applies `BELOW_NORMAL_PRIORITY_CLASS` (`0x00004000`) when `lower_backend_priority` is true.
     2. Generates a per-launch cryptographic `SUBNOVA_SESSION_TOKEN` (24-byte URL-safe random token).
     3. Starts the embedded Axum server on `127.0.0.1:<ephemeral_port>` (or configured port) and waits for `/api/health` to return HTTP 200.
     4. Opens Tauri WebView2 window (`1380x880`, min `1080x680`, background `#090B0E`) pointing to `http://127.0.0.1:<port>/?token=<session_token>` (or bundled Tauri origin with Tauri IPC bootstrap command returning the token + server port).
   - **State Update:** Frontend `api.ts` extracts `?token=` from `window.location.search` (or Tauri IPC `get_session_bootstrap`), stores it in `sessionStorage.setItem('subnova_token', token)`, strips `?token=` from the URL bar if desired, and attaches `X-SubNova-Token` to every `/api/*` `fetch` / `XMLHttpRequest` and `?token=` to WebSocket `/ws` and `<video>`/`WaveSurfer` `/media/stream` URLs.
   - **Initial Project Load:** `AppShell` mounts, opens WebSocket `/ws` with exponential backoff (`1500ms * 1.6^attempt`, capped at `15000ms`), and calls `GET /api/projects`. If projects exist, loads `GET /api/projects/{projects[0].id}` into `projectStore`, sets video stream URL, and triggers background waveform extraction (`runBackgroundWaveformExtraction`). If no projects exist or fetch fails, opens `ProjectsHub` modal.
   - **Failure Handling:** Fatal startup errors display a native OS error dialog and append traceback/diagnostics to `%APPDATA%/SubNovaStudio/crash.log` (or OS app log dir).

### 3.2 File Ingestion & Native Drag-and-Drop (Zero-Copy Desktop vs HTTP Upload)
1. **Native Drag-and-Drop in Desktop Mode (`subnova:native-drop`):**
   - **Trigger:** User drops a video (`.mkv`, `.mp4`, `.webm`, `.mov`, `.avi`, `.ts`) or subtitle (`.srt`, `.ass`, `.ssa`, `.vtt`, `.sub`, `.sbv`) file anywhere on `AppShell` or `ProjectsHub`.
   - **Processing:**
     1. In Tauri v2, `tauri::DragDropEvent::Drop` captures the exact OS `PathBuf` list (`paths`) without reading multi-GB blobs into browser memory, and emits `subnova:native-drop` with `{ paths, filePath, filename, parentDir, droppedAtMs }`.
     2. `AppShell` / `ProjectsHub` routes to `openLocalPathFlow` -> `ingestFileFlow` with `ingestMode: 'native_drop'`.
     3. **Subtle Guard:** In desktop mode, `ProjectsHub.handleDropFiles` lets the drop bubble and starts a `2500ms` fallback timer; if `subnova:native-drop` does not fire within `2500ms`, it shows an explicit error toast instructing the user to retry or use "Browse File" instead of ever attempting a multi-GB HTTP `FormData` upload.
   - **Video File Flow:**
     1. Zero-Copy mode runs `POST /api/projects` (passing `media_path`, `original_filename`, `source_dir: parentDir`, `ingest_mode`) and `POST /api/media/inspect` (FFprobe) in parallel via `Promise.all`.
     2. Sets `projectStore.currentProject` and `playerStore.videoSrc = /media/stream?path=...`.
     3. If FFprobe detects embedded subtitle tracks (`track_type === 'subtitle'`), closes `ProjectsHub` and opens `TrackExtractorModal`. Otherwise, completes the modal task and triggers `runBackgroundWaveformExtraction`.
   - **Subtitle File Flow:**
     1. Creates project via `POST /api/projects`.
     2. Calls `POST /api/projects/{project_id}/import-local` (Zero-Copy path read) or `POST /api/projects/{project_id}/import` (multipart upload in browser mode).
     3. Sets `projectStore.currentProject` and triggers `runBackgroundMediaRecognition(projectId, filename, 'background')` to auto-identify the anime/series/movie and populate glossary/work link.
   - **Failure Handling:** If any step fails or is cancelled via `AbortController` / `task_registry`, deletes the newly created orphan project (`DELETE /api/projects/{createdProjectId}`), marks the task failed/cancelled in `TaskProgressCenter`, and displays localized error via `formatUserError`.

2. **Native File / Folder / Save Dialogs:**
   - **Trigger:** User clicks "Browse File", "Browse Folder", or "Save As".
   - **Processing:** Calls Tauri dialog IPC (or `POST /api/media/browse-file`, `POST /api/media/browse-folder`, `POST /api/media/save-file-dialog`).
   - **Feedback:** Populates path or triggers `openLocalPathFlow`.

3. **Demo Project & Blank Project Creation:**
   - **Trigger:** User clicks "Create" with optional name or "Load Sample Demo" in `ProjectsHub`.
   - **Processing:** "Load Sample Demo" creates a project named `"Demo: Cyberpunk 2077 Subtitles"`, populates `getDemoCues()` and `getDemoGlossary()`, calls `PUT /api/projects/{id}`, and opens workspace.

### 3.3 Embedded Subtitle Track Extraction & Background Waveform Extraction
1. **Track Extractor (`TrackExtractorModal`):**
   - **Trigger:** Automatically opened when a dropped/selected video has embedded subtitle tracks.
   - **Processing:** Pre-selects the first non-bitmap English track, or default track, or first non-bitmap track. Bitmap codecs (`pgs`, `dvd`, `vobsub`, `xsub`, `dvb`, `is_bitmap=true`) are visually disabled with `[Bitmap: Requires OCR - Not Supported]` and blocked from selection.
   - **Action:** User clicks "Extract Track into Project" (with optional "Also extract audio stream for interactive WaveSurfer waveform timeline" checkbox, default `true`). Closes modal immediately and runs `runTrackExtractionTask` (`POST /api/media/extract-track`) tracked in `TaskProgressCenter` (cancellable via `POST /api/media/tasks/cancel` with JSON body `{ task_id }`).
   - **Post-Extraction:** Updates `projectStore` with extracted cues, optionally starts `runBackgroundWaveformExtraction`, and runs `runBackgroundMediaRecognition`.

2. **Background Waveform Extraction:**
   - **Trigger:** Project open with `media_path`, video ingest without subtitle tracks, or post-track extraction.
   - **Processing:** Deduplicates against already-running `extract_waveform` tasks for the same filename. Calls `POST /api/media/extract-waveform` (`ffmpeg` 11025Hz mono MP3 audio extraction `-ac 1 -ar 11025 -c:a mp3 -b:a 32k`, cached by file hash/mtime).
   - **State Update:** Sets `playerStore.audioSrc = /media/stream?path=<wave_filename>`, which `WaveformTimeline` loads into `wavesurfer.js`.

### 3.4 Bilingual Subtitle Grid, Video Player & Waveform Workspace
1. **Virtualized Bilingual Grid (`BilingualSubtitleGrid`, `SubtitleGridRow`, `SubtitleGridToolbar`):**
   - Virtualized via `@tanstack/react-virtual` for 10,000+ cues at 60fps.
   - Supports inline editing of `text` (source) and `translated_text` (target), timing (`start_ms`, `end_ms`), speaker, and live translation/QA status indicators.
   - **Commit on Blur / Shortcut:** Dispatches `subnova-commit-active-edit` custom event before `Ctrl+S` save so active textarea edits are flushed before persisting.
   - **Toolbar & Filtering:** Search/replace (with regex and case-sensitivity options) across source or translated text, filter by mode (`all`, `untranslated`, `qa_issues`, `signs`), multi-select checkboxes, add cue (`Ctrl+N`), split cue at playhead (`Ctrl+\`), merge adjacent selected cues (`Ctrl+M`), delete selected cues (`Delete`), undo (`Ctrl+Z`), redo (`Ctrl+Y`).
   - **Auto-Save & Manual Save:** Debounced dirty-state auto-save (`PUT /api/projects/{project_id}`) + `flushPendingSave()` before export/mux. (SQLite `.sqlite3.bak` backups are created automatically by the backend before schema migrations and cache cleanup.)

2. **Video Player & Waveform Timeline (`VideoPlayer`, `WaveformTimeline`):**
   - Synchronizes `playerStore.currentTimeMs` between HTML5 `<video>`, `wavesurfer.js` waveform regions, and active cue highlighting/auto-scroll in the grid.
   - Renders live bilingual/translated subtitle overlay over the video frame, respecting ASS styles/positioning where applicable.
   - Split-pane resizers (`SplitPaneResizer`) allow dragging sidebar width (`260px`–`480px`, persisted in `localStorage`) and top video/waveform height (`22%`–`68%`, persisted in `localStorage`), plus Focus Mode toggle to hide sidebar and video panes.

### 3.5 AI Translation Engine & Live Progress
1. **Provider Configuration (`ProviderSettingsModal`, `AIProviderSelector`, `AIProviderPanel`):**
   - Supports Local (`lmstudio`, `ollama`, `llamacpp`, `vllm`) and Cloud (`openai`, `gemini`, `claude`, `deepseek`, `groq`, `openrouter`) providers.
   - **API Key Vault:** Cloud keys are stored encrypted at rest via Windows DPAPI (`provider_keys.vault`). Leaving the password input blank on Save NEVER deletes an existing stored vault key; deletion requires clicking the explicit trash button (`DELETE /api/translate/keys/{provider}`), alongside `GET /api/translate/keys` and `POST /api/translate/keys`.
   - **Model Discovery & Connection Test:** Fetches models (`POST /api/translate/models` or `GET /api/translate/models`), highlights loaded vs unloaded models (`model_details`), and tests connectivity (`POST /api/translate/test-connection`).
   - **Translation Performance Presets vs Style Presets:**
     - **Translation Performance Presets (`translation_preset`):** `best_quality`, `balanced`, `best_performance`, `anime_context`, `custom` (plus `auto` setting). Presets are locked while a translation job is running.
     - **Translation Style Presets (`style_preset`):** `faithful_source`, `modern_standard_arabic`, `cinematic`, `anime_casual`, `documentary`, `custom`.
     - **Runtime Tuning:** Smooth PC Mode (`gpu_yield_ms`, `local_num_batch`, `local_num_ctx`), `gemma4_fast_profile`, `translategemma_fast_profile`, `skip_songs`, `skip_signs`, `context_prev_count`, and custom system prompt / instruction.
2. **Token & Cost Estimation:**
   - User clicks "Estimate Tokens & Cost" (`POST /api/translate/estimate`) for full project or `selected_cue_ids`.
3. **Single-Project Translation Job:**
   - User clicks "Translate All" or "Translate Selected" or "Retry Untranslated/Incomplete" (`computeTranslationBreakdown` identifies untranslated/leaked lines).
   - Calls `POST /api/translate/start` with `{ project_id, config }`. Backend enqueues async job in `translation_queue`, streams progress via WebSocket events (`batch_translating`, `batch_completed`, `batch_done`, `translation_progress`).
   - **Live Controls (`AIJobProgressCard`):** Pause (`POST /api/translate/pause` with `{ job_id }`), Resume (`POST /api/translate/resume` with `{ job_id }`), Cancel (`POST /api/translate/cancel` with `{ job_id }`).
   - **Auto-Save on Completion:** When backend finishes translation and `auto_saved_path` is returned, `AppShell` displays a persistent toast with an "Open Folder" action (`POST /api/media/open-in-explorer`).

### 3.6 Batch Folder Translation (`BatchQueueModal`, `BatchOptionsCard`, `BatchEpisodeRow`)
- **Trigger:** `Ctrl+Shift+B`, TopBar Batch button, or ProjectsHub Batch Folder button.
- **Workflow:**
  1. User picks folder (`POST /api/media/browse-folder`) or enters path and clicks "Scan" (`POST /api/batch/scan-folder`), or adds individual files (`addManualFile`).
  2. `folder_scanner` pairs video files with external subtitles or inspects embedded tracks. User selects/deselects episodes, picks embedded track per episode, reorders queue, and configures `BatchOptionsCard`: `output_mode` (`subtitle_only`, `soft_mux`, `both`), `sub_format` (`ass`, `srt`), `output_dir`, `output_suffix`, `glossary_project_id`, `work_id`, `preserve_source_style`, `bidi_rlm_anchor`, `continue_on_error`, and live-editable overrides (`batch_size`, `concurrency`, `temperature`, `context_prev_count`, `style_preset`, `custom_instruction`, `skip_signs`, `skip_songs`, `use_translation_cache`).
  3. Creates job (`POST /api/batch/create-job`) then starts batch (`POST /api/batch/{batch_id}/start`). Polls `GET /api/batch/{batch_id}` every 2s while modal is open and job is `running`/`paused`.
  4. Supports live config updates while running/paused (`PATCH /api/batch/{batch_id}/config`), Pause (`POST /api/batch/{batch_id}/pause`), Resume (`POST /api/batch/{batch_id}/resume`), Cancel (`POST /api/batch/{batch_id}/cancel` with `ConfirmDialog`), Retry All Failed/Skipped (`POST /api/batch/{batch_id}/retry-failed` with `{}`), Retry Single Episode (`POST /api/batch/{batch_id}/retry-failed` with `{ episode_id }`), and Batch History tab (`GET /api/batch`, `DELETE /api/batch/{batch_id}`).

### 3.7 Works Archive, Media Recognition & Deep Research (`WorksArchivePanel`, `WorkStudioModal`, `CharacterEditorModal`, `DeepResearchModal`)
1. **Automatic & Manual Media Recognition:**
   - Parses filename (`media_recognizer.py`) to extract title, season, episode, release group, and matches against existing `works` or queries online sources to auto-populate project glossary and link `work_id`.
2. **Deep Research (`DeepResearchModal`):**
   - User enters work title/filename, selects `media_type` (`anime`, `series`, `movie`, `game`, `manga`, `documentary`, `other`), toggles `use_llm` (synthesis) and `use_dialogue` (sample cues from active project), optionally supplies `custom_urls` (Wikipedia/Fandom).
   - Calls `POST /api/works/research` with `mode: 'preview'`.
   - Displays preview of characters (with inline gender dropdown `male`/`female`/`neutral`/`unknown` and warning count for `unknown`) and terms.
   - User clicks "Approve & Save" (creates new work via `POST /api/works/import` or smart-merges into existing `targetWorkId` via `POST /api/works/{id}/merge` while protecting `is_locked=true` characters and terms), links to `currentProject`, and opens `WorkStudioModal`.
3. **Work Studio (`WorkStudioModal`):**
   - Full-screen studio with sidebar of all archived works (searchable, filterable by media type) and 4 tabs:
     - `overview`: Edit `canonical_title`, `arabic_title`, `media_type`, `aliases`, `synopsis`, `world_rules`.
     - `characters`: Search/filter by gender, add/edit via `CharacterEditorModal` (names, aliases, gender, role, honorifics, speech style, relationships, `is_locked`), delete, toggle lock.
     - `terms`: Add/edit/delete glossary terms (`term`, `target`, `plural_term`, `plural_target`, `category`, `forbidden_alternatives`, `notes`, `auto_forbidden`, `is_locked`).
     - `sync`: Export single work JSON or CSV (`GET /api/works/{work_id}/export?format=json|csv`, using authenticated blob download / native save), Import JSON (`POST /api/works/import`), and Link/Unlink project (`POST /api/works/{work_id}/link-project/{project_id}`, `DELETE /api/works/unlink-project/{project_id}`). Note: `work_context_compiler` compiles the Work Bible server-side during translation and QA.

### 3.8 QA Linter, Sync Tools, Glossary & Export / Video Muxing
1. **QA Inspector (`QAInspector`):**
   - Runs `GET /api/qa-sync/lint/{project_id}` checking CPS, CPL, overlaps, invalid timing, empty target, broken tags, line shift, leaked English, context bleed, glossary mismatch, and forbidden terms. Supports 1-click auto-fix (`POST /api/qa-sync/auto-fix/{project_id}`) and 1-click glossary unification (`POST /api/qa-sync/normalize-glossary/{project_id}`).
   - Clicking any warning jumps `BilingualSubtitleGrid` and `VideoPlayer` to that cue.
2. **Sync Tools (`SyncToolsPanel`):**
   - Constant time shift (`POST /api/qa-sync/shift`), 2-point linear drift (`POST /api/qa-sync/linear-drift`), FPS conversion (`POST /api/qa-sync/framerate`), and minimum gap enforcement (`POST /api/qa-sync/min-gap`).
3. **Glossary Manager (`GlossaryManager`):**
   - Project-level glossary CRUD (`term`, `target`, `notes`, `gender`, `category`, `keep_original`), persisted via `PUT /api/projects/{project_id}`.
4. **Export & Video Muxing (`ExportMuxModal`, `SubtitleExportTab`, `VideoMuxTab`, `SaveLocationBar`):**
   - **Save Location Resolution:** Automatically resolves source folder (`source_dir` or `media_path` parent, never internal app `DATA_DIR`). Allows browsing for destination folder.
   - **Subtitle Export (`SubtitleExportTab`):** Formats `.srt`, `.ass`, `.vtt`, `.sub`; modes `translated`, `source`, `bilingual`; ASS `preserve_source_style` toggle or custom `font_name`/`font_size`. Calls `flushPendingSave()` then `POST /api/projects/{project_id}/save-to-disk`.
   - **Subtle Error Fallback:** If `save-to-disk` returns HTTP 403 (`permission_denied`) or 409 (`destination_required`), automatically opens native "Save As" dialog (`POST /api/media/save-file-dialog`) and retries with `exact_output_path`.
   - **Authenticated Blob Download:** For browser-mode downloads, `api.ts` fetches with `X-SubNova-Token` header and creates an object URL `<a download>` rather than unauthenticated direct links.
   - **Video Muxing (`VideoMuxTab`):** Soft-Mux (`mkv`/`mp4`, zero re-encoding) or Hard-Burn (`ffmpeg` subtitle filter). Prevents overwriting input video by appending `_subtitled` on collision. Tracks live `mux_progress` WebSocket events, supports cancellation (`POST /api/media/mux/cancel` with JSON body `{ project_id }`) which kills FFmpeg and deletes incomplete output, and handles 403/409 Save-As fallback.

### 3.9 Command Palette, Keyboard Shortcuts & Desktop Preferences
- **Command Palette (`Ctrl+K`):** Fuzzy/substring filter over 10 studio actions (`play_pause`, `add_cue`, `split_cue`, `merge_cues`, `delete_cues`, `export`, `batch_translate`, `works_archive`, `undo`, `redo`).
- **Empty-State Keyboard Navigation Guard:** When `filtered.length === 0` in `CommandPalette`, `ArrowUp` and `ArrowDown` do NOT perform modulo division by zero (`% 0 -> NaN`); they guard `if (filtered.length > 0)` before updating `selectedIndex`.
- **Desktop Preferences:** `ProviderSettingsModal` exposes `disable_webview_gpu` (shows restart-required banner on change), `lower_backend_priority` (applied immediately on Windows), and `reducedVisualEffects` (persisted in `localStorage`, disables backdrop blur & infinite animations via `.subnova-reduced-fx`).


---

## 4. Data Layer, Storage & Caching Specification

### 4.1 SQLite Engine Configuration & PRAGMAs
Every SQLite connection opened by `subnova-db` MUST enforce the following PRAGMAs immediately on connect:
```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -16000;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
```
**Pre-Migration Backup Policy (`backup_database_if_exists`):**
Before running destructive/structural schema migrations (e.g., missing columns on `projects` or initial creation of `works`), if `DB_PATH` exists and is non-empty, copy it to `DB_PATH.parent / "backups" / "{stem}.{tag}.{unix_ts}.sqlite3.bak"`, retaining only the 5 newest `.sqlite3.bak` files.

### 4.2 Exact SQLite Schema (`subnova.sqlite3`)

#### 4.2.1 Projects, Cues, Glossary, Checkpoints & Translation Cache (`db.py`)
```sql
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    work_id TEXT,
    media_path TEXT,
    media_duration_sec REAL,
    source_dir TEXT,
    original_filename TEXT,
    raw_ass_header TEXT,
    source_lang TEXT,
    target_lang TEXT,
    style_preset TEXT,
    created_at REAL,
    updated_at REAL
);

CREATE TABLE IF NOT EXISTS cues (
    id INTEGER NOT NULL,
    project_id TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    text TEXT NOT NULL,
    translated_text TEXT DEFAULT '',
    speaker TEXT,
    style TEXT DEFAULT 'Default',
    layer INTEGER DEFAULT 0,
    margin_l INTEGER DEFAULT 0,
    margin_r INTEGER DEFAULT 0,
    margin_v INTEGER DEFAULT 0,
    effect TEXT DEFAULT '',
    raw_tags TEXT DEFAULT '',
    PRIMARY KEY (project_id, id),
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS glossary (
    project_id TEXT NOT NULL,
    term TEXT NOT NULL,
    target TEXT NOT NULL,
    notes TEXT,
    gender TEXT,
    category TEXT DEFAULT 'term',
    keep_original INTEGER DEFAULT 0,
    PRIMARY KEY (project_id, term),
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS translation_checkpoints (
    project_id TEXT PRIMARY KEY,
    job_id TEXT,
    status TEXT,
    last_completed_cue_id INTEGER,
    updated_at REAL,
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS translation_cache (
    cache_key TEXT PRIMARY KEY,
    source_text TEXT NOT NULL,
    translated_text TEXT NOT NULL,
    model TEXT,
    style_preset TEXT,
    updated_at REAL
);

CREATE TABLE IF NOT EXISTS session_translation_cache (
    session_id TEXT NOT NULL,
    target_lang TEXT NOT NULL,
    model TEXT NOT NULL,
    dedup_key TEXT NOT NULL,
    source_text TEXT NOT NULL DEFAULT '',
    translated_text TEXT NOT NULL,
    updated_at REAL,
    PRIMARY KEY (session_id, target_lang, model, dedup_key)
);
```

**Schema Migrations in `db.py`:**
- `projects`: `ALTER TABLE projects ADD COLUMN source_dir TEXT`, `original_filename TEXT`, `raw_ass_header TEXT`, `work_id TEXT` (with `projects_migration` backup if any missing).
- `glossary`: `ALTER TABLE glossary ADD COLUMN gender TEXT`, `category TEXT DEFAULT 'term'`, `keep_original INTEGER DEFAULT 0`.
- **Important Query Constraint:** Because `cues` can contain thousands of rows, `save_project` deletes and re-inserts cues in a transaction (`executemany`), and `IN (...)` queries (`get_cached_translations`, `clear_cues_translations`, `cleanup_polluted_translation_cache`) chunk IDs/keys at `400` items per batch to stay well below `SQLITE_LIMIT_VARIABLE_NUMBER` (`999`).

#### 4.2.2 Batch Jobs & Episodes (`batch_db.py`)
```sql
CREATE TABLE IF NOT EXISTS batch_jobs (
    id TEXT PRIMARY KEY,
    folder_path TEXT NOT NULL,
    name TEXT NOT NULL,
    status TEXT NOT NULL,
    config_json TEXT NOT NULL,
    output_mode TEXT DEFAULT 'both',
    sub_format TEXT DEFAULT 'ass',
    continue_on_error INTEGER DEFAULT 1,
    output_dir TEXT,
    output_suffix TEXT DEFAULT '.ara',
    glossary_project_id TEXT,
    work_id TEXT,
    preserve_source_style INTEGER DEFAULT 1,
    bidi_rlm_anchor INTEGER DEFAULT 0,
    current_episode_index INTEGER DEFAULT 0,
    total_episodes INTEGER DEFAULT 0,
    completed_episodes INTEGER DEFAULT 0,
    failed_episodes INTEGER DEFAULT 0,
    created_at REAL,
    updated_at REAL
);

CREATE TABLE IF NOT EXISTS batch_episodes (
    id TEXT NOT NULL,
    batch_id TEXT NOT NULL,
    file_path TEXT NOT NULL,
    filename TEXT NOT NULL,
    file_type TEXT DEFAULT 'video',
    order_index INTEGER DEFAULT 0,
    selected INTEGER DEFAULT 1,
    stream_index INTEGER DEFAULT 0,
    codec_name TEXT DEFAULT 'subrip',
    matched_sub_path TEXT,
    status TEXT DEFAULT 'pending',
    project_id TEXT,
    total_cues INTEGER DEFAULT 0,
    completed_cues INTEGER DEFAULT 0,
    failed_cues INTEGER DEFAULT 0,
    error_message TEXT,
    output_path TEXT,
    output_sub_path TEXT,
    output_video_path TEXT,
    custom_output_name TEXT,
    PRIMARY KEY (batch_id, id),
    FOREIGN KEY (batch_id) REFERENCES batch_jobs(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS batch_episode_cues (
    batch_id TEXT NOT NULL,
    episode_id TEXT NOT NULL,
    cue_id INTEGER NOT NULL,
    translated_text TEXT NOT NULL,
    PRIMARY KEY (batch_id, episode_id, cue_id),
    FOREIGN KEY (batch_id) REFERENCES batch_jobs(id) ON DELETE CASCADE
);
```
**Note on `config_json` Security:** `save_batch_job` MUST redact `config.api_key = None` before serializing `config_json` to SQLite. When `get_batch_job` loads a job, it reconciles `config.api_key` from `SecretVault` or environment variables.

#### 4.2.3 Permanent Works Archive (`work_archive_db.py`)
```sql
CREATE TABLE IF NOT EXISTS works (
    id TEXT PRIMARY KEY,
    canonical_title TEXT NOT NULL,
    arabic_title TEXT DEFAULT '',
    media_type TEXT DEFAULT 'anime',
    aliases_json TEXT DEFAULT '[]',
    synopsis TEXT DEFAULT '',
    world_rules TEXT DEFAULT '',
    default_style_preset TEXT,
    cover_url TEXT DEFAULT '',
    sources_json TEXT DEFAULT '[]',
    origin TEXT DEFAULT 'manual',
    created_at REAL,
    updated_at REAL,
    last_researched_at REAL
);

CREATE TABLE IF NOT EXISTS work_characters (
    id TEXT PRIMARY KEY,
    work_id TEXT NOT NULL,
    source_name TEXT NOT NULL,
    arabic_name TEXT NOT NULL,
    aliases_json TEXT DEFAULT '[]',
    gender TEXT DEFAULT 'unknown',
    role TEXT DEFAULT 'supporting',
    is_pinned INTEGER DEFAULT 0,
    personality TEXT DEFAULT '',
    speech_style TEXT DEFAULT '',
    formality TEXT DEFAULT 'casual',
    address_rules TEXT DEFAULT '',
    relationships_json TEXT DEFAULT '[]',
    catchphrases_json TEXT DEFAULT '[]',
    notes TEXT DEFAULT '',
    origin TEXT DEFAULT 'manual',
    is_locked INTEGER DEFAULT 0,
    created_at REAL,
    updated_at REAL,
    FOREIGN KEY (work_id) REFERENCES works(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS work_terms (
    id TEXT PRIMARY KEY,
    work_id TEXT NOT NULL,
    term TEXT NOT NULL,
    target TEXT NOT NULL,
    plural_term TEXT DEFAULT '',
    plural_target TEXT DEFAULT '',
    category TEXT DEFAULT 'term',
    gender TEXT,
    notes TEXT DEFAULT '',
    forbidden_alternatives_json TEXT DEFAULT '[]',
    origin TEXT DEFAULT 'manual',
    is_locked INTEGER DEFAULT 0,
    created_at REAL,
    updated_at REAL,
    FOREIGN KEY (work_id) REFERENCES works(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_works_canonical_title ON works(canonical_title);
CREATE INDEX IF NOT EXISTS idx_work_chars_work_id ON work_characters(work_id);
CREATE INDEX IF NOT EXISTS idx_work_terms_work_id ON work_terms(work_id);
```

### 4.3 Filesystem Layout & Path Resolution
1. **Data Directory Precedence (`config.py`):**
   - `SUBNOVA_DATA_DIR` env var if set.
   - Else if packaged/frozen and no `portable.mode` marker file next to executable: `%APPDATA%/SubNovaStudio/data` (Windows) or `~/.local/share/subnova/data` (Unix).
   - Else if `BASE_DIR` is writable: `BASE_DIR/data`; otherwise OS user data dir, falling back to `%LOCALAPPDATA%/SubNovaStudio/data`, `%APPDATA%/SubNovaStudio/data`, or `%TEMP%/SubNovaStudio/data`.
2. **Subdirectories & Files inside `DATA_DIR`:**
   - `subnova.sqlite3` (+ `-wal` / `-shm`)
   - `backups/` — Timestamped `.sqlite3.bak` pre-migration and cache-cleanup backups (max 5 retained).
   - `media/` — Uploaded browser videos (`{uuid}_{safe_name}`) and cached extracted waveforms (`{stem}_waveform.mp3` / `{stem}_{hash}_waveform.mp3`). Cleaned up selectively on `delete_project` ONLY if the path is inside `MEDIA_DIR` (never deletes user's external source files).
   - `projects/` — Project auxiliary files if needed.
   - `webview2/` — Persistent WebView2 browser storage.
   - `provider_keys.vault` — Base64-encoded Windows DPAPI encrypted JSON map of `{provider: api_key}`, written atomically via `.vault.tmp` + `replace`.
   - `desktop_prefs.json` — Atomic JSON `{ "disable_webview_gpu": true, "lower_backend_priority": true }`.
   - `translation_settings.json` — Atomic JSON `{ "translation_preset": "anime_context", "batch_size": 8 }`.
3. **Output Filename & Destination Resolution (`path_utils.py`):**
   - `get_clean_stem`: Strips known media/subtitle extensions and trailing `.ara` (case-insensitive) to prevent `.ara.ara`, replaces `[<>:"/\\|?*]` with `_`.
   - `build_subtitle_filename(original, ext)` -> `<stem>.ara.<ext>`.
   - `build_muxed_video_filename(original, container)` -> `<stem>.ara.<container>`.
   - `is_internal_project_dir(p)`: Returns `true` if `p` is inside `BASE_DIR`, `DATA_DIR`, or `MEDIA_DIR`. Never auto-saves user exports into internal app directories.
   - `resolve_unique_output_path(dest_dir, filename, protected_paths)`: Appends ` (1)`, ` (2)`, and incrementing counters before extension if target collides with an existing file or any protected source path.

### 4.4 In-Memory Caches & Registries
1. **`SessionTranslationCache` (`session_cache.py`):**
   - Keyed by `(session_id, normalized_target_lang, normalized_model, dedup_key)`.
   - Lazy-loads `session_translation_cache` rows from SQLite once per `session_id` lifecycle (`_loaded_sessions`), protected by per-session `asyncio.Lock` (Rust: `DashMap` or `RwLock<HashMap>` + per-session `tokio::sync::Mutex`).
   - Validates writes via `_is_valid_session_cache_value`: rejects empty/tag-only strings and rejects Arabic target strings that contain Latin words `[A-Za-z]{2,}` with zero Arabic characters `[\u0600-\u06FF]`.
   - Coordinates concurrent workers translating the same `dedup_key` via `wait_or_claim_inflight` / `release_inflight` (`tokio::sync::Notify` or `watch` channel) so duplicate lines in parallel batches are translated only once.
2. **Global `translation_cache` Pollution Guard (`db.py`):**
   - `make_translation_cache_key`: `SHA-256("{source_text.strip()}|{model.strip()}|{style_preset.strip()}|{glossary_hash}")`.
   - Rejects storing entries where cleaned target is empty, identical (casefold) to source when source has letters, or Arabic-less Latin when source has `[A-Za-z]{2,}`.
   - `cleanup_polluted_translation_cache` backs up DB, deletes polluted rows in 400-key chunks, and runs `VACUUM`.
3. **`TaskRegistry` (`task_registry.py`):**
   - Maps `task_id -> CancellationToken` for instant cancellation of FFprobe, FFmpeg extraction, waveform extraction, and muxing subprocesses.
4. **Active Job Maps & WebSocket Registry:**
   - `translation_queue.active_jobs[job_id]`, `batch_runner.active_jobs[batch_id]`, and `ws_manager.active_connections`.


---

## 5. Complete API, IPC & Security Contract

### 5.1 Security & Authentication Architecture
1. **Per-Launch Local Session Token (`SUBNOVA_SESSION_TOKEN`):**
   - Generated at startup (`secrets.token_urlsafe(24)` -> 24 random bytes URL-safe base64).
   - **Middleware Guard:** When active, EVERY `/api/*` request EXCEPT `GET /api/health` MUST supply a matching token via `X-SubNova-Token` header OR `?token=` query parameter, verified with constant-time comparison (`subtle::ConstantTimeEq`). Missing/invalid token returns `401 Unauthorized` `{ "detail": "Unauthorized local session token" }`.
   - **WebSocket Guard (`/ws`):** Checks `Origin` header via `is_allowed_ws_origin` (allows absent/`null` native WebView origin, or `http`/`https` on `localhost`, `127.0.0.1`, `::1`). Rejects with WS close code `1008` ("Forbidden WebSocket origin") or `1008` ("Unauthorized session token").
   - **TrustedHost & CORS:** Restricts `Host` to `127.0.0.1`, `localhost`, `*.localhost`, `testserver`, `test`; CORS allows `^https?://(localhost|127\.0\.0\.1)(:\d+)?$` with credentials.
2. **SSRF Protection (`validate_endpoint_url`):**
   - Only `http` and `https` schemes allowed. Must have a non-empty hostname.
   - Blocks cloud metadata hosts: `169.254.169.254`, `metadata.google.internal`, `metadata.goog`, `100.100.100.200`.
   - Blocks IP literals that are `is_link_local`, `is_multicast`, or `is_unspecified` (`0.0.0.0`, `::`). Allows loopback (`127.0.0.1`, `::1`), LAN, and public domains.
3. **Windows DPAPI Secret Vault (`SecretVault`):**
   - Encrypts `{provider: api_key}` JSON using Windows `CryptProtectData` (`CRYPTPROTECT_UI_FORBIDDEN = 0x01`, description `"SubNovaStudioVault"`) and base64-encodes to `DATA_DIR/provider_keys.vault` via atomic `.vault.tmp` + rename.
   - `get_masked_status()` returns `{ configured: true, masked: "{first4}••••{last4}" }` (or `"••••••••"` if length `< 10`), never returning plaintext keys over HTTP.
4. **Directory Traversal & Upload Guards:**
   - SPA static file serving enforces `resolved_dist in file_candidate.parents`.
   - `POST /api/media/upload` enforces `ALLOWED_UPLOAD_EXTENSIONS`, `MAX_UPLOAD_BYTES = 10 GiB`, and `dest_path.is_relative_to(media_dir)`.
   - `POST /api/projects/{id}/import` enforces `20 MB` cap on subtitle text uploads and strips UTF-8 BOM (`\ufeff`).

### 5.2 Complete HTTP Endpoint Inventory

All `/api/*` routes (except `GET /api/health`) require `X-SubNova-Token` when session token enforcement is enabled.

#### 5.2.1 Health & Desktop Prefs (`/api/health`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `GET /api/health` | None (no token required) | `{ status: "healthy", app_name, app_version, ffmpeg: { available, version }, ffprobe: { available, version }, local_ai: { ollama_running, lmstudio_running, lmstudio_auth_required, active_endpoint } }` | Axum `GET /api/health` |
| `GET /api/health/desktop-prefs` | None | `{ disable_webview_gpu: bool, lower_backend_priority: bool, active_webview_gpu_disabled: bool \| null, restart_required: bool }` | Tauri command + Axum |
| `POST /api/health/desktop-prefs` | `{ disable_webview_gpu?: bool, lower_backend_priority?: bool }` | Same as `GET /api/health/desktop-prefs`; applies Windows process priority immediately | Tauri command + Axum |

#### 5.2.2 Projects & Subtitles (`/api/projects`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `GET /api/projects` | None | `Array<ProjectSummary>` (`id, name, work_id, media_path, media_duration_sec, source_dir, original_filename, source_lang, target_lang, style_preset, created_at, updated_at, cue_count, translated_count`) ordered by `updated_at DESC` | Axum |
| `POST /api/projects` | `{ name: string, source_lang?: "English", target_lang?: "Arabic", style_preset?: "modern_standard_arabic", media_path?: string, original_filename?: string, source_dir?: string, ingest_mode?: string }` | `Project` (auto-matches `work_id` via `match_work_by_title`) | Axum |
| `GET /api/projects/{project_id}` | Path `project_id` | `Project` (with `cues` ordered by `start_ms ASC` & `glossary`); `404` if missing | Axum |
| `PUT /api/projects/{project_id}` | Path `project_id`, Body `Project` | `{ status: "saved", project_id }`; `400` on ID mismatch | Axum |
| `DELETE /api/projects/{project_id}` | Path `project_id` | `{ success: true }` (cascades DB rows, clears `session_cache`, deletes internal `MEDIA_DIR` uploaded video/waveforms only) | Axum |
| `PUT /api/projects/{project_id}/cues/{cue_id}` | `{ start_ms?: int, end_ms?: int, text?: string, translated_text?: string, speaker?: string }` | Updated `SubtitleCue` (clamps `start_ms >= 0`, `end_ms >= start_ms`); `404` if missing | Axum |
| `POST /api/projects/{project_id}/import` | Multipart `file: UploadFile` (<=20MB), `task_id?: string` | `{ status: "success", cues_imported, filename, project }`; `400` unparseable, `404` missing project, `413` >20MB | Axum |
| `POST /api/projects/{project_id}/import-local` | `{ file_path: string, task_id?: string }` | `{ status: "success", cues_imported, filename, source_dir, project }`; `400` missing file or unparseable, `404` missing project | Axum / Tauri |
| `POST /api/projects/{project_id}/save-to-disk` | `{ format?: "srt", mode?: "translated", destination_dir?: string, custom_filename?: string, exact_output_path?: string, font_name?: "Cairo", font_size?: 48, preserve_source_style?: true }` | `{ status: "success", saved_path, filename, directory, source_dir, cues_count }`; `400` unsupported format, `403` `{ code: "permission_denied", directory, suggested_filename, message }`, `409` `{ code: "destination_required", directory, suggested_filename, message }` | Axum |
| `GET /api/projects/{project_id}/save-destination` | Path `project_id` | `{ project_id, resolved_dir, source_dir, is_source_dir, is_fallback, writable, needs_folder_selection }` | Axum |
| `GET /api/projects/{project_id}/export` | Query `format="srt"`, `mode="translated"`, `font_name="Cairo"`, `font_size=48`, `preserve_source_style=true` | UTF-8 text file download with RFC 5987 `Content-Disposition` (ASCII fallback + `filename*=UTF-8''...`). Frontend uses `fetch` with `X-SubNova-Token` -> `Blob` URL download | Axum |

#### 5.2.3 Media, Streaming, Extraction, Muxing & Native Dialogs (`/api/media`, `/media`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `GET /media/stream` & `GET /api/media/stream` | Query `path` or `file_path` (plus `?token=` if auth enabled) | Streams media file (`ALLOWED_MEDIA_EXTENSIONS` only) with `Accept-Ranges: bytes` & `206 Partial Content` support; `400` missing param, `403` unsupported ext, `404` not found | Axum `ServeFile` / Range handler |
| `POST /api/media/upload` | Multipart `file` (<=10GB, `ALLOWED_UPLOAD_EXTENSIONS`) | `{ media_path, filename, original_filename, size_bytes }`; `400`/`413`/`500` | Axum |
| `POST /api/media/recognize` | `{ filename, project_id?, dialogue_lines?, config?, task_id? }` | `{ status: "success", work_title, cleaned_filename_title, characters, glossary_terms, saved_count, source }` (also upserts glossary & links/creates Work in Works Archive) | Axum |
| `POST /api/media/tasks/cancel` | `{ task_id: string }` | `{ status: "cancelling" \| "not_running", task_id }` | Axum |
| `POST /api/media/inspect` | `{ media_path: string, task_id?: string }` | `{ media_path, duration, format_name, tracks: MediaTrack[] }`; `500` if ffprobe missing/fails | Axum |
| `POST /api/media/extract-track` | `{ project_id, media_path, stream_index, codec_name?: "subrip", task_id? }` | `{ status: "extracted", cues_count, stream_index, project }`; `499` `{ code: "task_cancelled" }` on cancel | Axum |
| `POST /api/media/extract-waveform` | `{ media_path, task_id? }` | `{ audio_path, filename, cached: bool }`; `499` on cancel | Axum |
| `POST /api/media/mux/cancel` | `{ project_id: string }` | `{ status: "cancelling" \| "not_running", project_id }` | Axum |
| `POST /api/media/mux` | `{ project_id, video_path, mux_type?: "soft"\|"hard", target_format?: "mkv", language?: "ara", track_title?: "SubNova Arabic", destination_dir?, custom_filename?, exact_output_path?, task_id? }` | `{ status: "success", output_path, filename, directory, source_dir }`; `403` `permission_denied`, `409` `destination_required`, `499` `mux_cancelled` | Axum |
| `POST /api/media/browse-folder` | `{ initial_dir?: string }` | `{ folder_path: string \| null }` | Tauri `dialog().file().pick_folder()` + Axum fallback |
| `POST /api/media/browse-file` | None | `{ file_path: string \| null, filename: string \| null, parent_dir: string \| null }` | Tauri `dialog().file().pick_file()` + Axum fallback |
| `POST /api/media/save-file-dialog` | `{ initial_dir?, default_filename?: "subtitles.ara.srt", default_ext?: ".srt" }` | `{ file_path: string \| null, filename: string \| null, parent_dir: string \| null }` | Tauri `dialog().file().save_file()` + Axum fallback |
| `POST /api/media/open-in-explorer` | `{ target_path: string }` | `{ success: bool, target_path }` | Tauri `opener` / Win32 `SHOpenFolderAndSelectItems` |

#### 5.2.4 Translation, Models, Keys & Presets (`/api/translate`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `POST /api/translate/start` | `{ project_id: string, config: TranslationConfig }` | `TranslationJob` (`id, project_id, status, total_cues, completed_cues, failed_cues, translated_cues, skipped_cues, untranslated_cues, untranslated_cue_ids, current_batch, total_batches, error_message`); `404` if project missing | Axum |
| `POST /api/translate/pause` | `{ job_id: string }` | `{ status: "paused", job_id }`; `404` | Axum |
| `POST /api/translate/resume` | `{ job_id: string }` | `{ status: "resumed", job_id }`; `404` | Axum |
| `POST /api/translate/cancel` | `{ job_id: string }` | `{ status: "cancelled", job_id }`; `404` | Axum |
| `POST /api/translate/estimate` | `{ project_id: string, config: TranslationConfig }` | `{ cues_count, num_batches, input_tokens, output_tokens, total_tokens, estimated_cost_usd, is_free }` | Axum |
| `POST /api/translate/models` | `{ provider?: "ollama", endpoint_url?, api_key? }` + optional `Authorization: Bearer ...` | `{ provider, models: string[], model_details: Array<{ id, loaded?, max_context_length?, ... }>, error? }`; `400` SSRF error | Axum |
| `GET /api/translate/models` | Query `provider="ollama"`, `endpoint_url?`, `Authorization` header | Same as `POST /api/translate/models` | Axum |
| `GET /api/translate/keys` | None | `{ keys: { [provider]: { configured: true, masked: string } } }` | Axum |
| `POST /api/translate/keys` | `{ provider: string, api_key: string }` | `{ success: true, keys: masked_status }` | Axum |
| `DELETE /api/translate/keys/{provider}` | Path `provider` | `{ success: true, keys: masked_status }` | Axum |
| `POST /api/translate/test-connection` | Body `{ provider?, endpoint_url?, api_key? }` or query params | `{ connected: bool, available_models?: string[], model_details?: [], models_count?: int, error?: string }` | Axum |
| `GET /api/translate/presets` | None | `{ presets: PresetSpec[], batch_size_bounds: { min: 1, max: 50 }, default_preset: "balanced" }` | Axum |
| `GET /api/translate/settings` | None | `{ translation_preset, batch_size, presets, batch_size_bounds }` | Axum |
| `PUT /api/translate/settings` | `{ translation_preset?: PresetId, batch_size?: int (1..50) }` | `{ translation_preset, batch_size }`; `422` validation error | Axum |

#### 5.2.5 QA & Sync (`/api/qa-sync`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `GET /api/qa-sync/lint/{project_id}` | Query `cps_limit=20.0`, `cpl_limit=42` | `{ project_id, warnings: QAWarning[], total_warnings }`; `404` | Axum |
| `POST /api/qa-sync/auto-fix/{project_id}` | Path `project_id` | `{ status: "fixed", fixes_applied, cues_count }`; `404` | Axum |
| `POST /api/qa-sync/normalize-glossary/{project_id}` | Path `project_id` | `{ status: "normalized", updated_cues, cues: SubtitleCue[] }`; `404` | Axum |
| `POST /api/qa-sync/shift` | `{ project_id: string, delta_ms: int }` | `{ status: "shifted", delta_ms, cues }`; `404` | Axum |
| `POST /api/qa-sync/linear-drift` | `{ project_id, t1_orig >=0, t1_target >=0, t2_orig >=0, t2_target >=0 }` | `{ status: "synchronized", cues }`; `404` | Axum |
| `POST /api/qa-sync/framerate` | `{ project_id, from_fps >0, to_fps >0 }` | `{ status: "converted", cues }`; `404` | Axum |
| `POST /api/qa-sync/min-gap` | `{ project_id, min_gap_ms?: 80 }` | `{ status: "min_gap_enforced", cues }`; `404` | Axum |

#### 5.2.6 Batch Folder Translation (`/api/batch`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `POST /api/batch/scan-folder` | `{ folder_path: string, task_id?: string }` | `BatchScanResult` (`folder_path, folder_name, items: ScannedFileItem[], total_videos, total_subtitles`); `499` on cancel, `400` invalid dir | Axum |
| `POST /api/batch/create-job` | `{ folder_path, name?, config: TranslationConfig, output_mode?: "both", sub_format?: "ass"\|"srt", continue_on_error?: true, output_dir?, output_suffix?: ".ara", glossary_project_id?, work_id?, preserve_source_style?: true, bidi_rlm_anchor?: false, episodes: EpisodeInput[] }` | `BatchJob`; `400` if empty episodes or invalid dir | Axum |
| `PATCH /api/batch/{batch_id}/config` | `{ config?, output_mode?, sub_format?, continue_on_error?, output_dir?, output_suffix?, glossary_project_id?, work_id?, preserve_source_style?, bidi_rlm_anchor? }` | Updated `BatchJob`; `404` | Axum |
| `POST /api/batch/{batch_id}/retry-failed` | Optional `{ episode_id?: string }` | `{ status: "restarted" \| "nothing_to_retry", batch_id, retried_count }`; `409` if running, `404` | Axum |
| `POST /api/batch/{batch_id}/start` | Path `batch_id` | `{ status: "started" \| "resumed" \| "already_running", batch_id }`; `404` | Axum |
| `POST /api/batch/{batch_id}/pause` | Path `batch_id` | `{ status: "paused" \| "failed", batch_id }` | Axum |
| `POST /api/batch/{batch_id}/resume` | Path `batch_id` | `{ status: "resumed" \| "failed", batch_id }` | Axum |
| `POST /api/batch/{batch_id}/cancel` | Path `batch_id` | `{ status: "cancelled" \| "failed", batch_id }` | Axum |
| `DELETE /api/batch/{batch_id}` | Path `batch_id` | `{ success: bool, batch_id }` (stops active pipeline before deleting) | Axum |
| `GET /api/batch/{batch_id}` | Path `batch_id` | `BatchJob`; `404` | Axum |
| `GET /api/batch` | None | `Array<BatchJobSummary>` ordered by `updated_at DESC` | Axum |

#### 5.2.7 Session Cache (`/api/sessions`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `GET /api/sessions/{session_id}/cache` | Path `session_id` | `{ session_id, entries_count }`; `400` invalid id | Axum |
| `DELETE /api/sessions/{session_id}/cache` | Path `session_id` | `{ cleared: true, entries_removed, session_id }`; `409` if job actively running | Axum |
| `POST /api/sessions/{session_id}/cache/clear` | Path `session_id` | Same as `DELETE /api/sessions/{session_id}/cache` | Axum |

#### 5.2.8 Permanent Works Archive & Deep Research (`/api/works`)
| Method & Path | Request Schema | Response Schema & Errors | Rust Mapping |
|---|---|---|---|
| `GET /api/works` | Query `q?`, `media_type?` | `{ works: WorkSummary[], total: int }` | Axum |
| `POST /api/works` | `{ canonical_title, arabic_title?, media_type?, aliases?, synopsis?, world_rules?, default_style_preset?, cover_url? }` | `WorkArchiveItem`; `400` empty title | Axum |
| `POST /api/works/match` | `{ filename_or_title: string }` | `{ matched: bool, work: WorkArchiveItem \| null }` | Axum |
| `POST /api/works/research` | `{ query, media_type?: "anime", work_id?, project_id?, mode?: "preview"\|"save"\|"merge", config?, task_id?, custom_urls?, use_llm?: true }` | `{ status: "success", mode, work: WorkArchiveItem, merge_summary }` | Axum |
| `POST /api/works/import` | `{ payload: any }` | `{ status: "success", imported_count, works: WorkArchiveItem[] }` | Axum |
| `DELETE /api/works/unlink-project/{project_id}` | Path `project_id` | `{ status: "unlinked", project_id }`; `404` | Axum |
| `GET /api/works/{work_id}` | Path `work_id` | `WorkArchiveItem`; `404` | Axum |
| `PUT /api/works/{work_id}` | `{ canonical_title?, arabic_title?, media_type?, aliases?, synopsis?, world_rules?, default_style_preset?, cover_url? }` | Updated `WorkArchiveItem`; `404` | Axum |
| `DELETE /api/works/{work_id}` | Path `work_id` | `{ success: true, work_id }`; `404` | Axum |
| `POST /api/works/{work_id}/merge` | Body `WorkArchiveItem` | `{ status: "success", work, merge_summary }`; `404` | Axum |
| `POST /api/works/{work_id}/characters` | `CharacterInputRequest` | Updated `WorkArchiveItem` (or character); `400`/`404` | Axum |
| `PUT /api/works/{work_id}/characters/{char_id}` | `CharacterInputRequest` | Updated `WorkArchiveItem`; `404` | Axum |
| `DELETE /api/works/{work_id}/characters/{char_id}` | Path `work_id`, `char_id` | `{ success: true }`; `404` | Axum |
| `POST /api/works/{work_id}/terms` | `TermInputRequest` (with `auto_forbidden: true` generating transliterations) | Updated `WorkArchiveItem`; `400`/`404` | Axum |
| `PUT /api/works/{work_id}/terms/{term_id}` | `TermInputRequest` | Updated `WorkArchiveItem`; `404` | Axum |
| `DELETE /api/works/{work_id}/terms/{term_id}` | Path `work_id`, `term_id` | `{ success: true }`; `404` | Axum |
| `POST /api/works/{work_id}/link-project/{project_id}` | Path `work_id`, `project_id` | `{ status: "linked", work_id, project_id, work }`; `404` | Axum |
| `GET /api/works/{work_id}/export` | Query `format="json"\|"csv"` | JSON (`utf-8`) or CSV (`utf-8-sig` BOM) attachment download; `404` | Axum |

### 5.3 WebSocket Protocol (`/ws`)
- **Keepalive:** Client sends `"ping"` -> Server replies `"pong"`. If no client message for `60s`, server sends `"ping"` -> client replies `"pong"`.
- **Server-to-Client JSON Events (`{ "event": string, "data": object }`):**
  1. `translation_progress`: `{ project_id, job_id, completed, total, percent, current_batch, total_batches, status, message, failed_cues, auto_saved_path?, translated_cues?, skipped_cues?, untranslated_cues?, untranslated_cue_ids? }`
  2. `batch_translating`: `{ project_id, job_id, worker_id, batch_idx, total_batches, cue_ids: int[] }`
  3. `batch_completed`: `{ project_id, results: Array<{ id: int, translation: string }> }`
  4. `batch_done`: `{ project_id, job_id, worker_id, cue_ids: int[] }`
  5. `mux_progress`: `{ project_id, percent, message, status? }`
  6. `task_progress`: `{ task_id, kind, status, stage, percent?, detail?, project_id?, cancellable }`
  7. `system_log`: `{ level: "info"|"warning"|"error", message }`


---

## 6. Core Engines, Algorithms & External Tool Contracts

### 6.1 Subtitle Parsers & Serializers (`subnova-subtitles`)
All parsers normalize CRLF (`\r\n`) and BOM (`\ufeff`) before scanning and produce `SubtitleCue` structs (`id, start_ms, end_ms, text, translated_text, speaker, style, layer, margin_l, margin_r, margin_v, effect, raw_tags`).
1. **ASS / SSA (`ass_parser.py`):**
   - `extract_header(content)`: Extracts everything before `[Events]` (or before first `Dialogue:`) to preserve `[Script Info]` and `[V4+ Styles]` verbatim.
   - `parse(content)`: Dynamically maps `[Events]` `Format:` columns (`layer, start, end, style, name, marginl, marginr, marginv, effect, text`), converts `H:MM:SS.cs` to `ms`, converts `\N`/`\n` to `\n`, extracts `{...}` override blocks into `raw_tags`.
   - `serialize(cues, mode, style_config)`:
     - When `preserve_source_style=true` and `raw_ass_header` contains `[v4+ styles]` or `[v4 styles]`, reuses the original header. For `mode="bilingual"`, injects `Style: SubNova_Source,Arial,28,&H00AAAAAA,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,40,40,75,1` after the last `Style:` line.
     - Otherwise generates a 1920x1080 `ScriptType: v4.00+` header with `Default` and `SubNova_Source` styles using `font_name` (default `Cairo`) and `font_size` (default `48`).
     - Re-attaches `cue.raw_tags` if translated text lacks `{`, applies `anchor_arabic_bidi` (`\u200F`) if `bidi_rlm_anchor=true`, and calls `sanitize_ass_tags`.
2. **SRT (`srt_parser.py`), WebVTT (`vtt_parser.py`), SBV (`sbv_parser.py`), MicroDVD SUB (`sub_parser.py`):**
   - `parser_factory` dispatches by file extension (`.ass`/`.ssa`, `.srt`, `.vtt`, `.sbv`, `.sub`) or content sniffing (`[Script Info]` / `Dialogue:` -> ASS, `WEBVTT` -> VTT, `{\d+}{\d+}` -> SUB, `-->` -> SRT).
   - `sub_parser.py` converts frame numbers using `fps` (default `23.976`).

### 6.2 Formatting Tag Isolation & Restoration (`formatting_manager.py`)
- **`extract_clean_dialogue(source_text)`:**
  - Returns `""` immediately for symbol font tags (`Webdings`, `Wingdings`, `Marlett`, `Symbol`) and strips ASS vector drawing spans (`{\p1}...{\p0}`).
  - Extracts leading `^(\{[^}]+\})+` and trailing `(\{[^}]+\})+$` override blocks, bracket pairs (`()`, `[]`, `【】`, `「」`, `『』`, `（）`), `\N`/`\n` count, `\h` hard spaces, and mid-line `{...}` tags.
- **`normalize_stutter(text, glossary)`:** Collapses stuttered names/words (`A-A-Amona` -> `Amona`, `W-Wait` -> `Wait`) up to 3 passes before LLM calls.
- **`balance_arabic_lines(text, target_line_count)`:** Splits Arabic text at natural word boundaries minimizing `abs(len(line1) - len(line2)) - punct_bonus` (bonus `8` when line 1 ends with `،`, `؛`, `؟`, `.`, `!`, `:`, `-`, `—`). Auto-balances single-line Arabic > `42` visible chars into 2 lines.
- **`restore_formatting(clean_translation, source_text, metadata)`:**
  1. Calls `clean_corrupted_backslashes` (strips `¿`, `¡`, collapses `\\` in tags, fixes `\تأخذ` -> `تأخذ`).
  2. Peels any LLM-echoed leading/trailing `{...}` tags, balances lines, preserves inline `{\i1}...{\i0}` if present, restores `bracket_pair`, re-applies `leading_tags` & `trailing_tags`, and balances `<i>`, `<b>`, `<u>` HTML tags.
- **`anchor_arabic_bidi(text)`:** Prepends `\u200F` (RLM) to Arabic lines and appends `\u200F` after trailing `.!؟?،؛…`.

### 6.3 FFprobe & FFmpeg External Tool Contracts (`subnova-media`)
- **Binary Discovery:** Searches system `PATH`, then bundled `resources/` and `resources/ffmpeg/bin/`. On Windows, all subprocesses MUST pass `CREATE_NO_WINDOW` (`0x08000000`).
- **FFprobe Inspection (`ffprobe_inspector.py`):**
  - LRU cache of size `64` keyed by `(resolved_path, mtime_ns, size)`.
  - Exact CLI: `ffprobe -v error -probesize 5000000 -analyzeduration 2000000 -print_format json -show_entries format=duration,format_name:stream=index,codec_type,codec_name,codec_long_name,channels,sample_rate:stream_disposition=default,forced:stream_tags <path>` (timeout `20s`).
  - Flags bitmap subtitle codecs (`hdmv_pgs_subtitle`, `dvd_subtitle`, `dvb_subtitle`, `xsub`, `pgssub`, `dvdsub`, `vobsub`, `pgs`) as `is_bitmap = true`.
- **FFmpeg Subtitle Extraction (`ffmpeg_extractor.py`):**
  - Rejects bitmap codecs up front.
  - Exact CLI: `ffmpeg -y -v error -i <media_path> -map 0:<stream_index> -vn -an -dn -c:s <copy|ass|srt> -progress pipe:1 -nostats <tmp_path>` (timeout `120s`; falls back from `copy` to transcode `ass`/`srt` on non-zero exit).
- **FFmpeg Waveform Audio Extraction:**
  - Checks `ffprobe` for audio stream. If audio exists: `ffmpeg -y -v error -i <media_path> -vn -sn -dn -map 0:a:0 -ac 1 -ar 11025 -c:a mp3 -b:a 32k -compression_level 0 -progress pipe:1 -nostats <waveform_path>` (timeout `120s`).
  - If no audio stream exists (or FFmpeg reports missing stream): `ffmpeg -y -v error -f lavfi -i anullsrc=r=11025:cl=mono -t <duration> -c:a mp3 -b:a 32k -compression_level 0 <waveform_path>` (timeout `60s`).
- **FFmpeg Soft-Mux (`ffmpeg_muxer.py`):**
  - Same-file overwrite protection (`_resolve_safe_output_path` appends `_muxed` / `_hardsub` if output == input).
  - Exact CLI: `ffmpeg -y -i <video> -i <sub> -map 0:v? -map 0:a? -map 1:0 -map 0:s? -map 0:t? -c:v copy -c:a copy [-c:s:0 copy|srt -c:s copy | -c:s mov_text] -disposition:s 0 -disposition:s:0 default -metadata:s:s:0 language=<lang> -metadata:s:s:0 title=<title> -progress pipe:1 -nostats <output>` (timeout `600s`).
- **FFmpeg Hard-Burn (`ffmpeg_muxer.py`):**
  - Escapes filter path (`\` -> `/`, `:` -> `\:`, `[` -> `\[`, `]` -> `\]`, `,` -> `\,`, `;` -> `\;`, `'` -> `'\''`).
  - Exact CLI: `ffmpeg -y -i <video> -vf subtitles='<escaped_sub>' -c:v libx264 -preset <preset> -crf <crf> -c:a copy <output>`, parsing `time=(\d+):(\d+):(\d+(?:\.\d+)?)` from stderr.
- **Progress & Cancellation:** Parses `out_time_us=` / `out_time=` from `pipe:1` stdout. On `cancel_event`, terminates subprocess (3s grace, then `kill`) and deletes partial output file.

### 6.4 AI / LLM Adapters, Profiles & Prompt Templates (`subnova-ai`)
1. **Supported Providers:**
   - Local (`LOCAL_PROVIDERS`): `ollama` (`http://127.0.0.1:11434`), `lmstudio` (`http://127.0.0.1:1234/v1`), `llamacpp` (`http://127.0.0.1:8080/v1`), `vllm` (`http://127.0.0.1:8000/v1`). Rewrites `localhost` -> `127.0.0.1` and bypasses system/VPN proxies for loopback hosts.
   - Cloud: `openai` (`https://api.openai.com/v1`), `deepseek` (`https://api.deepseek.com`), `groq` (`https://api.groq.com/openai/v1`), `openrouter` (`https://openrouter.ai/api/v1`), `claude` (Anthropic Messages API, temperature clamped `[0.0, 1.0]`, `max_tokens=4096`), `gemini` (`https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent` with `BLOCK_NONE` safety settings & `responseMimeType: "application/json"`).
2. **Local Adapter (`local_adapter.py`) Resilience:**
   - **Fail-Fast Connection Errors:** `ProviderConnectionError` / `ConnectError` / `ConnectTimeout` / `ConnectionRefusedError` fail immediately without retries, returning localized Arabic connection error (`format_connection_error_ar`).
   - **Learned Server Capabilities:** Caches per-adapter flags (`_supports_think_param`, `_supports_extended_sampling`, `_supports_thinking_kwargs`, `_supports_reasoning_effort`, `_supports_stop_param`, `_supports_num_batch_param`, `_supports_json_schema`) so HTTP 400 unsupported-parameter fallbacks happen at most once.
   - **Smooth PC Mode:** Enforces `concurrency = 1`, `gpu_yield_ms = 150` (sleeps after every local inference call to yield WDDM/DWM to Windows UI), `local_num_batch = 256`.
   - **Stop Sequences:** `["<|im_start|>", "<|im_end|>", "<end_of_turn>", "<|eot_id|>", "<|file_separator|>"]`.
3. **Translation Presets (`presets.py`):**
   - `best_quality`: `batch_size=1, prev_ctx=0, next_ctx=0, temperature=0.1, repeat_penalty=1.06, qa_mode="strict"`
   - `balanced`: `batch_size=5, prev_ctx=2, next_ctx=0, temperature=0.15, repeat_penalty=1.05, qa_mode="standard"` (auto-disables `prev_ctx` for TranslateGemma unless `force_prev_ctx=true`)
   - `best_performance`: `batch_size=15, prev_ctx=0, next_ctx=0, temperature=0.15, repeat_penalty=1.03, qa_mode="fast"` (disables `smooth_pc_mode` unless `gpu_yield_ms` set)
   - `anime_context`: `batch_size=8, prev_ctx=3, next_ctx=1, temperature=0.2, repeat_penalty=1.05, qa_mode="strict", rich_character_context=true`
   - `custom`: User-supplied parameters.
4. **Gemma 4 Profile (`gemma4_profile.py`):**
   - Matches `gemma[-_]?4` (excluding `translategemma`). Edge tier (`e2b`/`e4b`/`2b`/`4b`): optimal chunk `10` (or smaller requested). 12B+ tier: optimal chunk `14`.
   - Keeps System Prompt 100% static across all batches (for KV Prefix Cache hit rate) using `extract_static_glossary(max_pinned=8)` and numbered `[id] النص العربي` output format.
   - Strips leaked `<|channel>thought...<channel|>` and `<think>...</think>` blocks via `strip_gemma4_thinking`.
5. **TranslateGemma Profile (`translategemma_profile.py`):**
   - Matches `translategemma` / `translate-gemma`. Optimal chunk size `5`.
   - Uses verbatim single user-role prompt prefix: `"You are a professional {src_name} ({src_code}) to {tgt_name} ({tgt_code}) translator..."` + optional `(Terms: ...)` + `[id] text`. Detects prompt echo (`is_prompt_echo`).
6. **Standard Prompt Builder (`prompt_builder.py`):**
   - 5 style presets (`faithful_source`, `modern_standard_arabic`, `cinematic`, `anime_casual`, `documentary`) + `custom`.
   - Enforces: Meaning Over Transliteration, No Feminine Over-Generalization, Strict 1-to-1 Line Boundary, Zero Leaked English, Gender & Voice agreement, and Forbidden Terms.
   - Requests strict JSON (`[{"id": 1, "translation": "..."}]` or `{"translations": [...]}`).
7. **JSON Repairer (`json_repairer.py`):**
   - 6-stage recovery pipeline: (1) direct `json.loads`, (2) `fix_common_syntax_errors` (trailing commas, unescaped `\N`/`\h`, null IDs), (3) regex `[\{...\}]` array extraction, (4) string-aware brace-depth object scanner, (5) numbered-line fallback (`[id] text`, `#id text`, `id. text`), (6) single-cue plain-text fallback. Refuses to return blank strings.

### 6.5 Post-Processing, Verification, QA Linter & Sync Engine
1. **Non-Translatable Bypass (`translation_postprocessor.py`):**
   - Skips vector drawings, symbol fonts, no-letter lines, <=2-char animated fragments (`< 120ms`), and (when `skip_songs=true`) karaoke tags (`\k`, `\kf`, `\ko`, `\K`), OP/ED/karaoke styles, and Japanese Hiragana/Katakana/Kanji lines.
2. **Final Translation Verification (`translation_verifier.py`):**
   - `detect_untranslated_reason` flags: `empty_or_meta`, `identical_to_source`, `no_arabic_text`, `untranslated_remnant` (>=2 non-whitelisted Latin words or >=4-char source Latin word leaked), `forbidden_glossary_term` (matches Arabic proclitic prefixes `وال|بال|كال|فال|لل|ال|و|ف|ب|ل|ك`).
   - `translation_queue.py` runs an isolated single-cue retry pass (`isolated_retry=true`) for any flagged cues at the end of a job, clearing stale `translated_text` in SQLite for any cue that still fails verification.
3. **QA Linter (`qa_linter.py`):**
   - Checks: `invalid_timing` (`end_ms <= start_ms`), `overlap` (same layer, non-sign), `cps_too_high` (default `> 20.0` CPS excluding tags/Tashkeel/BiDi), `line_too_long` (default `> 42` CPL or `> 2` lines), `empty_target`, `broken_tag` (unbalanced `<i>/<b>/<u>`, `{`/`}`, or `\عربي`), `line_shift` (`SequenceMatcher` ratio >= `0.65` on target while source < `0.60`), `leaked_english`, `context_bleed`, `glossary_mismatch`, `forbidden_term`.
   - `auto_fix_all` fixes broken tags, corrupted backslashes, unbalanced lines, and timing overlaps/minimum gaps.
4. **Sync Engine (`sync_engine.py`):**
   - `shift_time(cues, delta_ms)`: Clamps `start_ms >= 0`, `end_ms >= start_ms + 100`.
   - `linear_drift_sync(cues, t1_orig, t1_target, t2_orig, t2_target)`: Applies `t' = t1_target + (t - t1_orig) * scale`.
   - `convert_framerate(cues, from_fps, to_fps)`: Scales by `from_fps / to_fps`.
   - `enforce_minimum_gap(cues, min_gap_ms=80)`: Trims `curr.end_ms` per layer without shrinking below `start_ms + 100`.

### 6.6 Background Workers, Concurrency & Works Research
1. **Single-Project Queue (`translation_queue.py`):**
   - Deduplicates identical cues within a job via `session_cache` (`wait_or_claim_inflight`).
   - On context overflow (`_is_context_overflow_response`), halves the failing batch (`bisect`) down to single cues.
   - Persists progress in chunks to `cues` table and broadcasts `batch_translating`, `batch_completed`, `batch_done`, and `translation_progress` over `/ws`.
   - Auto-saves translated subtitle file to `source_dir` on completion if external and writable.
2. **Batch Runner (`batch_runner.py` & `folder_scanner.py`):**
   - `folder_scanner` naturally sorts files (`E02` < `E10`), pairs external subtitles by normalized stem, and runs bounded `Semaphore(4)` FFprobe inspection selecting the best track (`select_best_subtitle_track`).
   - `batch_runner` processes selected episodes sequentially, extracts embedded tracks if needed, persists per-cue progress in `batch_episode_cues` (so retries resume only remaining cues), retries failed chunks up to `MAX_PROBLEM_RETRIES = 3`, supports live `PATCH /config` updates, and exports/soft-muxes outputs per `output_mode`.
3. **Media Recognizer & Deep Research (`subnova-research`):**
   - `media_recognizer.clean_media_title` strips extensions, language tags, `[...]`/`(...)`, AI model names, resolution/codec tags, and `S01E07`/`EP07` markers.
   - `web_research_sources.py` queries AniList GraphQL, Jikan (MAL), Wikipedia (EN + AR), TVMaze, and Fandom MediaWiki.
   - `work_research_service.py` synthesizes overview, world rules, characters (gender, speech style, formality, relationships, catchphrases), and terms (with `generate_forbidden_transliterations`) via active LLM.
   - `work_context_compiler.py` merges `WorkArchiveItem` + project `GlossaryEntry` overrides (project wins on collision) into `CompiledWorkContext`.


---

## 7. Frontend UI, State Management, Shortcuts & Localization

### 7.1 State Architecture (9 Zustand Stores)

1. **`useProjectStore` (`store/projectStore.ts`):**
   - **State:** `currentProject: Project | null`, `cues: SubtitleCue[]`, `activeCueId: number | null`, `selectedCueIds: number[]`, `activeTranslatingCueIds: number[]`, `activeJob: TranslationJob | null`, `qaWarnings: QAWarning[]`, `isSaving: boolean`, `isDirty: boolean`, `lastSavedAt: number | null`, `saveError: string | null`, `searchTerm: string`, `replaceTerm: string`, `gridFilterMode: 'all' | 'untranslated' | 'qa_issues' | 'signs'`.
   - **Actions & Persistence:** `setProject` (clears history stack), `setCues` (pushes undo state unless `recordHistory=false`, schedules `1200ms` debounced auto-save via `dirtyVersion`), `updateCue`, `updateCuesTranslations`, `applyBatchCompleted` (live WebSocket patch without dirtying save), `addCue`, `deleteSelectedCues`, `mergeAdjacentCues`, `splitCueAtTime`, `applyRegexReplace`, `saveCurrentProject`, `flushPendingSave` (awaits any active save + flushes dirty state before export/mux), `mergeProjectGlossary`, `updateGlossary`.
2. **`useSettingsStore` (`store/settingsStore.ts`):**
   - **State:** `config: TranslationConfig`, `presets: TranslationPresetSpec[]` (`best_quality`, `balanced`, `best_performance`, `anime_context`, `custom`), `apiKeys: Record<string, string>` (in-memory only, never persisted to `localStorage`), `endpoints: Record<string, string>` (persisted per-provider), `availableModels: string[]`, `availableModelDetails: ProviderModelInfo[]`, `isLoadingModels: boolean`, `reducedVisualEffects: boolean`.
   - **Persistence:** `hydratePresetsAndSettings()` syncs `GET /api/translate/presets` and `GET /api/translate/settings`; `setTranslationPreset` & `setBatchSize` persist to `PUT /api/translate/settings` + `localStorage`.
3. **`useBatchStore` (`store/batchStore.ts`):**
   - **State:** `isModalOpen`, `folderPath`, `outputDir`, `outputSuffix`, `glossaryProjectId`, `workId`, `preserveSourceStyle`, `bidiRlmAnchor`, `overrides: BatchOverrides` (`batch_size, concurrency, temperature, context_prev_count, style_preset, custom_instruction, skip_signs, skip_songs, use_translation_cache`), `isScanning`, `scanResult`, `queueItems`, `selectedFilenames: Set<string>`, `selectedTracks: Record<string, number>`, `customOutputNames: Record<string, string>`, `outputMode: 'subtitle_only' | 'soft_mux' | 'both'`, `subFormat: 'ass' | 'srt'`, `continueOnError`, `activeJob: BatchJob | null`, `batchHistory: BatchJob[]`, `isLoadingHistory`, `isProcessing`, `errorMessage`.
   - **Persistence:** Saves `outputMode`, `subFormat`, `outputSuffix`, `preserveSourceStyle`, `bidiRlmAnchor`, `continueOnError`, `outputDir` to `localStorage` key `subnova_batch_prefs_v1`.
4. **`useWorksStore` (`store/worksStore.ts`):**
   - **State:** `works: WorkSummary[]`, `activeWork: WorkArchiveItem | null`, `linkedWork: WorkArchiveItem | null`, `isLoading`, `isStudioOpen`, `isResearchOpen`, `researchInitialWorkId: string | null`.
   - **Actions:** `openStudio`, `closeStudio`, `openResearch`, `closeResearch`, `fetchWorks`, `selectWork`, `syncLinkedWorkForProject`, `createWork`, `updateWork`, `deleteWork`, `saveCharacter`, `deleteCharacter`, `saveTerm`, `deleteTerm`, `linkToProject`, `unlinkProject`.
5. **`useTaskStore` (`store/taskStore.ts`):**
   - **State:** `tasks: StudioTask[]` (`id, kind, title, stage, filename, percent, status, mode: 'modal'|'background', cancellable, isCancelling, error, steps, startedAt, finishedAt, onCancel`).
   - **Actions:** `startTask`, `updateTask`, `setStepStatus`, `completeTask` (auto-dismiss timer), `failTask`, `markCancelled`, `cancelTask` (calls `onCancel` or `POST /api/media/tasks/cancel`), `minimizeTask`, `expandTask`, `dismissTask`, `applyWsTaskProgress`.
6. **`usePlayerStore` (`store/playerStore.ts`):**
   - **State:** `currentTimeMs`, `durationMs`, `isPlaying`, `videoSrc`, `audioSrc`, `volume` (`0.0..1.0`), `playbackRate` (`0.25..4.0`), `subtitleVisible`, `arabicFont` (`'Cairo'`), `fontSize` (`26`).
   - **Persistence:** Persists `volume`, `playbackRate`, `subtitleVisible`, `arabicFont`, `fontSize` to `localStorage` key `subnova_player_prefs_v1`.
7. **`useHistoryStore` (`store/historyStore.ts`):**
   - **State:** `past: SubtitleCue[][]`, `future: SubtitleCue[][]`, `canUndo`, `canRedo`. Max stack depth `40`.
   - **Actions:** `pushState` (shallow-clones cues), `pushStateDebounced(cues, 400)` (captures initial snapshot at start of typing), `undo`, `redo`, `clear`.
8. **`useI18nStore` (`store/i18nStore.ts`):**
   - **State:** `locale: 'ar' | 'en'` (default `'ar'`), `dir: 'rtl' | 'ltr'`.
   - **Persistence:** `localStorage` key `subnova_locale_v2`; updates `document.documentElement.lang` and `document.documentElement.dir`.
9. **`useToastStore` (`store/toastStore.ts`):**
   - **State:** `toasts: ToastItem[]` (capped to last 5, auto-expires after `4000ms` or `6500ms` for errors; supports `actionLabel` + `onAction`), `confirmDialog: ConfirmOptions | null`.

### 7.2 Component & Layout Hierarchy
- **Theme (`tailwind.config.js` & `index.css`):**
  - `obsidian.canvas`: `#080A0E`, `obsidian.card`: `#0F1218`, `obsidian.hover`: `#171C26`, `obsidian.border`: `#232A38`, `obsidian.subtle`: `#2F384B`.
  - `brand.primary`: `#F59E0B`, `brand.hover`: `#D97706`, `brand.glow`: `rgba(245, 158, 11, 0.16)`.
  - `signal.cyan`: `#06B6D4`, `signal.emerald`: `#10B981`, `signal.rose`: `#F43F5E`.
  - Fonts: `Cairo`, `IBM Plex Sans Arabic`, `Inter`, `JetBrains Mono`.
  - `.subnova-reduced-fx`: Disables `backdrop-filter`, `will-change`, `.animate-spin`, `.animate-pulse`, and `.subnova-indeterminate-bar` animation.
  - `.arabic-text` (`direction: rtl; unicode-bidi: plaintext`) and `.ltr-isolated` (`direction: ltr; unicode-bidi: isolate`) prevent BiDi punctuation/number scrambling.
- **Layout (`AppShell`):**
  - `TopBar`: Project name, cue count, save status, FFmpeg & Local AI health badges, Undo/Redo, Save, Batch Queue, Export/Mux, Settings, Focus Mode, Language toggle.
  - `Sidebar` (`260px`–`480px` resizable, collapsible): 5 tabs (`ai_engine`, `works_archive`, `glossary`, `qa_linter`, `sync_tools`).
  - `Main`: Top split (`22%`–`68%` height resizable) containing `VideoPlayer` + `WaveformTimeline`; Bottom containing virtualized `BilingualSubtitleGrid` (`SubtitleGridToolbar` + `SubtitleGridRow`).
  - **Modals & Overlays:** `CommandPalette`, `ProjectsHub` (+ `RecentProjectsList`), `TrackExtractorModal`, `ExportMuxModal` (`SaveLocationBar`, `SubtitleExportTab`, `VideoMuxTab`), `ProviderSettingsModal`, `BatchQueueModal` (`BatchOptionsCard`, `BatchEpisodeRow`), `WorkStudioModal` (`CharacterEditorModal`), `DeepResearchModal`, `TaskProgressCenter` (centered modal + bottom-start floating dock), `ToastContainer` (bottom-end), `ConfirmDialog`.

### 7.3 Keyboard Shortcuts & Command Palette
| Shortcut | Scope | Action |
|---|---|---|
| `Ctrl+K` / `Cmd+K` | Global | Toggle `CommandPalette` |
| `Ctrl+S` / `Cmd+S` | Global | Dispatch `subnova-commit-active-edit`, then `saveCurrentProject()` |
| `Ctrl+E` / `Cmd+E` | Global | Open `ExportMuxModal` |
| `Ctrl+Shift+B` / `Cmd+Shift+B` | Global | Open `BatchQueueModal` |
| `Space` | Non-input focus | Toggle `playerStore.isPlaying` |
| `Ctrl+Z` / `Cmd+Z` | Non-input focus | Undo (`historyStore.undo`) |
| `Ctrl+Y` / `Cmd+Y` | Non-input focus | Redo (`historyStore.redo`) |
| `Ctrl+N` / `Cmd+N` | Non-input focus | `addCue(activeCueId)` |
| `Ctrl+M` / `Cmd+M` | Non-input focus | `mergeAdjacentCues()` |
| `Ctrl+\` / `Cmd+\` | Non-input focus | `splitCueAtTime(activeCueId, currentTimeMs)` |
| `Delete` | Non-input focus | `deleteSelectedCues()` if `selectedCueIds.length > 0` |
| `Escape` | Active Modal | Closes modal (guarded when `isUploading`/`isSaving`/`isResearching`) |
| `ArrowUp` / `ArrowDown` / `Enter` | `CommandPalette` | Navigates filtered commands (guarded against `filtered.length === 0`) |

### 7.4 Localization (`locales.ts`)
- **Supported Locales:** `ar` (default, `dir="rtl"`) and `en` (`dir="ltr"`), with automatic fallback `translations[locale][key] || translations.en[key] || key`.
- **Complete Key Groups (`131` keys per locale):**
  - App & TopBar (`appTitle`, `untitledProject`, `cuesUnit`, `ffmpegReady`, `ffmpegMissing`, `localAiOn`, `localAiOff`, `commandPalette`, `undo`, `redo`, `save`, `saving`, `saved`, `unsaved`, `batchQueue`, `exportMux`, `settings`, `focusMode`, `exitFocusMode`, `switchLang`)
  - Sidebar Tabs (`tabAiEngine`, `tabGlossary`, `tabQaLinter`, `tabSyncTools`, `tabWorksArchive`, `collapsePanel`, `expandPanel`)
  - Grid & Toolbar (`filterAll`, `filterUntranslated`, `filterQaIssues`, `filterSigns`, `searchPlaceholder`, `replacePlaceholder`, `replaceAll`, `addCue`, `emptyGridTitle`, `emptyGridDesc`, `openProjectsHub`, `colStart`, `colEnd`, `colDur`, `colSource`, `colTarget`, `colCps`, `colStatus`, `liveFollowOn`, `liveFollowOff`, `clickToTranslate`, `liveTranslating`)
  - Confirm Dialog (`confirmDeleteTitle`, `confirmCancel`, `confirmProceed`)
  - Batch Queue (`batchTitle`, `batchSubtitle`, `batchTabQueue`, `batchTabHistory`, `batchScanBtn`, `batchBrowseFolder`, `batchAddFile`, `batchSelectAll`, `batchDeselectAll`, `batchStartBtn`, `batchPauseBtn`, `batchResumeBtn`, `batchCancelBtn`, `batchRetryFailed`, `batchApplyLive`, `batchFreeSizeLabel`, `batchWorkersLabel`, `batchTempLabel`, `batchStyleLabel`, `batchGlossaryLabel`, `batchGlossaryNone`, `batchGlossaryAll`, `batchOutputDirLabel`, `batchOutputSuffixLabel`, `batchCustomInstLabel`, `batchSkipSigns`, `batchSkipSongs`, `batchPreserveStyle`, `batchBidiRlm`, `batchUseCache`, `batchNoEpisodes`)
  - Task Progress Center (`runInBackground`, `expandTask`, `cancelTask`, `cancellingTask`, `closeBtn`, `backgroundTasks`, `workingInBackground`, `taskCompleted`, `taskFailed`, `taskCancelled`, `elapsedTime`, `waveformExtracting`, `inProgress`)
  - Session Cache & Presets (`clearSessionCache`, `clearSessionCacheTooltip`, `cacheClearedEntries`, `cacheAlreadyEmpty`, `cacheEntriesUnit`, `translationPresetLabel`, `batchSizeLabel`, `batchBadgePrefix`, `presetLockedRunning`, `translateGemmaBatchTip`, `presetBestQuality`, `presetBalanced`, `presetBestPerformance`, `presetAnimeContext`, `presetCustom`)
  - Works Archive, QA & Sync (`worksArchiveTitle`, `worksOpenStudio`, `worksDeepResearch`, `worksCreateManual`, `worksLinkedLabel`, `worksNoLinked`, `worksUnknownGenderWarn`, `qaNormalizeGlossary`, `qaTitle`, `qaErrors`, `qaWarnings`, `qaCleanCues`, `qaAutoFixAll`, `qaNoViolations`, `syncTitle`, `syncCapturePlayhead`)


---

## 8. Behavioral Test Oracle (Derived from Existing Tests)

Every numbered requirement below is extracted directly from the 33 Python test/verification files (`231` test functions) and MUST have an equivalent `cargo test` unit test or Rust/Axum integration test in the new repository.

### 8.1 Subtitle Parsers, Serializers & Style Preservation
1. **UTF-8 BOM & Content Sniffing (`test_adapters_and_media_fixes.py`, `test_parsers_and_sync.py`):** Stripping `\ufeff` BOM and sniffing content without relying solely on file extension must correctly route `.ass`, `.srt`, `.vtt`, `.sbv`, and `.sub`.
2. **ASS Centiseconds vs Milliseconds & Dynamic Format (`test_adapters_and_media_fixes.py`, `test_batch5_fixes.py`):** `AssParser` must parse both `.cs` (2-digit centiseconds) and `.mmm` (3-digit milliseconds), dynamically map `[Events]` `Format:` column order, and preserve `margin_l=0`, `margin_r=0`, `margin_v=0`.
3. **ASS Custom Styles & Bilingual Header Injection (`test_style_preservation.py`, `test_parsers_and_sync.py`):** `extract_header` + `serialize(mode="bilingual", preserve_source_style=true)` must retain all original `[V4+ Styles]` definitions intact and inject `SubNova_Source` after the last `Style:` line.
4. **SRT Extended Hours & Fractions (`test_batch5_fixes.py`):** `SrtParser` must round-trip timestamps `>= 100` hours and `1..3` digit millisecond fractions.
5. **VTT, SBV & SUB Round-Trip (`test_adapters_and_media_fixes.py`, `test_batch5_fixes.py`, `test_parsers_and_sync.py`):** `SbvParser` must handle two-segment `M:SS.mmm` timecodes; `SubParser` must round-trip frame-based cues at custom FPS and serialize header frame-rate cues; `VttParser` must preserve `WEBVTT` headers.
6. **Lossless Multi-Format Round-Trip (`test_full_suite_e2e.py`):** Parsing and re-serializing all 5 formats (`.ass`, `.srt`, `.vtt`, `.sbv`, `.sub`) must preserve cue count, timestamps, and text without data loss.

### 8.2 Formatting Tag Isolation, Arabic BiDi & Post-Processing
7. **Leading/Trailing/Inline Tag Isolation (`test_formatting_isolation_and_local_llm.py`, `test_style_preservation.py`):** `extract_clean_dialogue` must strip leading `{\an8}` / `{\pos(...)}` and trailing `{\r}` tags, capture line break counts, and `restore_formatting` must re-attach them without duplicating `{...}` or corrupting brackets.
8. **Vector Drawings & Symbol Fonts (`test_batch_context_overflow_and_id_remap.py`, `test_translategemma_ass_pipeline_fixes.py`):** `{\p1}...{\p0}` vector drawing spans and `Webdings`/`Wingdings`/`Marlett`/`Symbol` font lines must be stripped from clean dialogue and sliding context, and bypassed by `is_non_translatable_cue`.
9. **Corrupted Backslashes & Inverted Punctuation (`test_formatting_isolation_and_local_llm.py`):** `clean_corrupted_backslashes` must repair `\تأخذ` -> `تأخذ`, collapse `\\N` -> `\N`, and strip Spanish `¿` and `¡`.
10. **Raw Byte Tokens & Stray HTML Stripping (`test_session_cache_presets_and_tokens.py`, `test_translategemma_ass_pipeline_fixes.py`):** Post-processor must strip Gemma raw byte tokens (`<0x20>`, `<0x09>`, `<0x..>`) and stray block HTML (`<div>`, `<p>`, `<span>`, `<br>`) while preserving ASS `{...}` tags and inline `<i>`/`<b>`/`<u>`.
11. **Arabic Line Balancing & BiDi RLM Anchoring (`test_formatting_isolation_and_local_llm.py`, `test_security_and_batch_upgrades.py`):** `balance_arabic_lines` must split lines > 42 CPL near punctuation/midpoint; `anchor_arabic_bidi` must wrap Arabic lines in `\u200F`.
12. **Stutter Normalization (`test_media_recognizer_and_auto_bible.py`):** `normalize_stutter` must collapse `A-A-Amona` -> `Amona` and `W-Wait` -> `Wait` before LLM calls.
13. **Karaoke/Romaji & Short Animated Frame Protection (`test_performance_acceleration.py`, `test_audit_fixes_20261207.py`, `test_translategemma_ass_pipeline_fixes.py`):** `is_non_translatable_cue` must skip `OP`/`ED`/`Karaoke`/`OPEP` styles and `<=2`-char cues with `0 < duration_ms < 120`, while preserving `[Title]`/`Preview` signs (`test_audit_fixes_20261207.py`).
14. **Exact Deduplication Preserving Distinct Tags (`test_translategemma_ass_pipeline_fixes.py`):** Overlapping identical-text signs with different `{...}` tags must deduplicate LLM calls while restoring each cue's own tags.

### 8.3 Media Inspection, Track Extraction, Waveform & Video Muxing
15. **FFprobe Fast Flags, Cache Hit/Invalidation & Corrupted JSON (`test_adapters_and_media_fixes.py`, `test_progress_and_fast_loading.py`, `test_full_suite_e2e.py`):** `ffprobe_inspector` must pass `-probesize 5000000 -analyzeduration 2000000`, cache by `(path, mtime_ns, size)`, invalidate on mtime/size change, and return `([], {"error": ...})` on invalid JSON instead of crashing.
16. **Bitmap Subtitle Rejection (`test_batch5_fixes.py`):** `MediaTrack.is_bitmap` must flag PGS/VobSub/DVD/DVB/XSUB codecs, and `ffmpeg_extractor.extract_subtitle_track` must raise `ValueError` on bitmap tracks.
17. **Silent Media & Waveform Disk Cache (`test_adapters_and_media_fixes.py`, `test_progress_and_fast_loading.py`):** `extract_waveform_audio` must generate silent `anullsrc` MP3 when no audio stream exists, and reuse `{stem}_{hash}_waveform.mp3` when `mtime >= source_mtime`.
18. **Same-File Overwrite Protection & Filter Escaping (`test_adapters_and_media_fixes.py`, `test_batch5_fixes.py`, `test_p1_p2_regressions.py`):** `ffmpeg_muxer` must never overwrite the source video (`_muxed` / `_hardsub` rename), and `escape_ffmpeg_filter_path` must escape `\`, `:`, `[`, `]`, `,`, `;`, `'`.
19. **Subprocess Cancellation & Task Registry (`test_progress_and_fast_loading.py`):** Cancelling via `POST /api/media/tasks/cancel` must terminate/kill FFmpeg, delete partial outputs, and raise `499`.

### 8.4 Export, Destination Resolution & Safe File Saving
20. **Naming & Destination Precedence (`test_export_and_saving.py`):** `build_subtitle_filename` / `build_muxed_video_filename` must produce `<stem>.ara.<ext>` without `.ara.ara`. `resolve_destination_dir` must reject internal `DATA_DIR`/`BASE_DIR` (`is_internal_project_dir`) and fall back to external user folders.
21. **Collision Auto-Increment & Unicode Filenames (`test_export_and_saving.py`):** `resolve_unique_output_path` must append ` (1)`, ` (2)` on collision while preserving Arabic characters, spaces, and commas; `GET /export` must emit RFC 5987 `filename*=UTF-8''...` headers.
22. **Unwritable `403` & Missing Destination `409` (`test_export_and_saving.py`):** `POST /save-to-disk` must return `403` (`permission_denied`) when unwritable and `409` (`destination_required`) when no external directory exists; `exact_output_path` on a legacy project must persist `source_dir`.

### 8.5 API Contracts, Security & Startup
23. **Session Token, WS Origin, SSRF & Traversal (`test_security_and_batch_upgrades.py`, `test_api_endpoints.py`, `test_batch6_fixes.py`):** Missing/wrong `X-SubNova-Token` must return `401` on `/api/*` (except `/api/health`); WS must reject non-localhost origins with `1008`; `validate_endpoint_url` must block `169.254.169.254`, `metadata.google.internal`, link-local/multicast/unspecified IPs, and non-HTTP schemes; `/media/stream` must reject non-media extensions (`403`); upload must sanitize path traversal filenames.
24. **Project Delete Isolation (`test_p1_p2_regressions.py`):** `DELETE /api/projects/{id}` must delete internal `MEDIA_DIR` files only and NEVER delete external user video files.
25. **SQLite WAL, Foreign Keys & Pre-Migration Backup (`test_performance_acceleration.py`, `test_works_archive_and_research.py`, `test_media_recognizer_and_auto_bible.py`):** Every connection must have `journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys=ON`; migrations must create timestamped backups (max 5 retained) and upsert glossary entries without duplicates.
26. **Win32 Dialog Buffer & Desktop Prefs (`test_progress_and_fast_loading.py`, `test_performance_acceleration.py`):** `_build_win32_filter` must preserve embedded `\0` NULs; `desktop_prefs` must round-trip atomically.

### 8.6 AI Translators (Local, LM Studio Fail-Fast, Gemini, OpenAI, Claude)
27. **Fail-Fast Connection Errors (`test_lmstudio_failfast_and_models.py`, `test_adapters_and_media_fixes.py`):** `ConnectError` / `ConnectTimeout` / `ConnectionRefusedError` must abort immediately with Arabic message (`format_connection_error_ar`) without retrying; `401`/`403` on LM Studio must raise `PermissionError` and report `lmstudio_auth_required` in `/api/health`.
28. **LM Studio `/api/v0/models` & `/v1/models` Fallback (`test_lmstudio_failfast_and_models.py`):** `list_models_detailed` must query `/api/v0/models` first for loaded state and context length, falling back to `/v1/models`.
29. **Local Adapter Decoding, Length Truncation & Repetition Loop (`test_performance_acceleration.py`, `test_batch_context_overflow_and_id_remap.py`):** On `finish_reason="length"` with incomplete JSON, double `max_tokens` and retry; on complete JSON, accept without retry; on repetition loop (`_has_repetition_loop`), retry with higher `repeat_penalty`; on context overflow HTTP 400, preserve learned capability flags.
30. **Smooth PC Mode & GPU Yield (`test_performance_acceleration.py`):** Local providers with `smooth_pc_mode=true` must enforce `concurrency=1`, send `num_batch=256`, and sleep `gpu_yield_ms` after every inference call.
31. **Gemini, OpenAI & Claude Adapters (`test_gemini_adapter.py`, `test_adapters_and_media_fixes.py`):** Gemini adapter must return `429` rate-limit and `SAFETY` block errors clearly; OpenAI/Claude adapters must raise clear errors on missing/invalid keys or unreachable endpoints.

### 8.7 Gemma 4 Profile, Reasoning Stripping & KV-Cache Prefix Stability
32. **Tier Detection & Chunk Sizes (`test_gemma4_profile_and_kv_cache.py`):** `gemma4_profile` must distinguish `edge` (`e2b`/`e4b`/`2b`/`4b`, chunk `10`) from `12b` (chunk `14`) and never match `translategemma`.
33. **Static System Prompt KV-Cache (`test_gemma4_profile_and_kv_cache.py`, `test_performance_acceleration.py`):** System prompt hash must be 100% identical across all batches of a job (`extract_static_glossary` sorted deterministically).
34. **Thinking Stripping, Token Expansion & 1-Based Renumbering (`test_gemma4_profile_and_kv_cache.py`, `test_gemma4_reasoning_and_batch_fixes.py`):** Must strip `<|channel>thought...<channel|>` and `<think>...</think>`, expand `max_tokens` when reasoning starves content, handle `400` fallback for `thinking`/`reasoning_effort`, and remap 1-based numbered lines back to expected cue IDs.

### 8.8 TranslateGemma Fast Profile & ASS Pipeline Resilience
35. **Static Prefix & Toggle (`test_translategemma_fast_profile.py`):** `translategemma_fast_profile` (`auto`/`enabled`/`disabled`) must apply only to TranslateGemma models (leaving Qwen/other models untouched), use the verbatim static prefix, and detect/block prompt-echo token spirals.
36. **Small-Model Config & Context Suppression (`test_translategemma_ass_pipeline_fixes.py`, `test_security_and_batch_upgrades.py`):** `small_model_mode` must disable `prev_ctx`/`next_ctx` by default for TranslateGemma unless `force_prev_ctx=true` or `custom` preset.

### 8.9 Batch Folder Translation, Context Overflow, ID Remapping & Alignment Drift
37. **Natural Sort, Pairing & Track Selection (`test_batch_folder_translation.py`, `test_gemma4_reasoning_and_batch_fixes.py`):** `folder_scanner` must sort `E02` before `E10`, pair external subtitles by stem, and `select_best_subtitle_track` must prefer English Dialogue over Signs/Songs/Forced/Bitmap tracks.
38. **Batch Persistence, Pause/Cancel & 3-Strike Skip (`test_batch_folder_translation.py`, `test_p1_p2_regressions.py`, `test_translategemma_and_batch_resilience.py`, `test_batch_context_overflow_and_id_remap.py`):** `batch_runner` must retry a failing chunk up to 3 times, mark the episode `skipped` after 3 failures and continue (`continue_on_error=true`), preserve completed cues in `batch_episode_cues` for `retry-failed`, stop old pipelines before retrying paused batches, and auto-save outputs in the source folder.
39. **Alignment Drift & 1-by-1 Fallback (`test_batch_line_alignment_drift.py`):** Must detect count mismatch, question-mark inversion, length inversion, and cross-batch boundary leaks, falling back to 1-by-1 translation on alignment failure.
40. **Adaptive Sub-Batching & JSON Repairer (`test_batch_workers_temp.py`, `test_batch_context_overflow_and_id_remap.py`, `test_live_and_layout.py`):** Must bisect oversized batches on failure and repair relative IDs, `#id` lines, `{...}` ASS tags inside JSON strings, and single-cue plain text.

### 8.10 Final Untranslated Verification & Session Cache / Presets
41. **Untranslated Audit & Isolated Retry Sweep (`test_final_untranslated_verification.py`, `test_audit_fixes_20261207.py`):** `detect_untranslated_reason` must flag `empty_or_meta`, `identical_to_source`, `no_arabic_text`, `untranslated_remnant`, and `forbidden_glossary_term` (including Arabic proclitics + Tatweel normalization). `keep_original=true` must whitelist English terms; `translation_queue` and `batch_runner` must run an isolated retry sweep and clear stale `translated_text` for still-failing cues.
42. **Cache Pollution Guard & Cleanup (`test_final_untranslated_verification.py`, `test_translategemma_fast_profile.py`):** `put_cached_translations` and `session_cache` must reject empty, identical, or Arabic-less Latin entries; `cleanup_polluted_translation_cache` must back up DB and delete only polluted rows.
43. **Session Cache Isolation & Presets (`test_session_cache_presets_and_tokens.py`):** Clearing cache for `session_id` (`DELETE /api/sessions/{id}/cache`) must return `409` if running and only delete that session's entries; `PUT /api/translate/settings` must validate `batch_size` (`1..50`) and preset IDs.

### 8.11 QA Linter & Sync Engine
44. **QA Linter Rules & Auto-Fix (`test_parsers_and_sync.py`, `test_formatting_isolation_and_local_llm.py`, `test_security_and_batch_upgrades.py`, `test_batch6_fixes.py`, `test_session_cache_presets_and_tokens.py`):** Must detect and auto-fix `invalid_timing`, `overlap`, `broken_tag`, `raw_byte_tokens`, `corrupted_backslash`, `line_too_long`, `line_shift`, `leaked_english`, `cjk_leakage`, `context_bleed`, `sentence_expansion`, `batch_repetition`, and `forbidden_term` without false positives on shared Arabic nouns/stopwords.
45. **Sync Engine (`test_parsers_and_sync.py`, `test_full_suite_e2e.py`):** `shift_time`, `linear_drift_sync`, `convert_framerate`, and `enforce_minimum_gap` must preserve chronological order and minimum `100ms` cue duration.

### 8.12 Works Archive, Media Recognizer & Deep Research
46. **Media Recognizer (`test_media_recognizer_and_auto_bible.py`, `test_audit_fixes_20261207.py`):** `clean_media_title` must strip fansub brackets, resolutions, codecs, AI model tags, and episode numbers; AniList offline fallback must never crash; English character names must transliterate to Arabic deterministically.
47. **Works Archive CRUD, Alias Matching & Lock-Protected Merge (`test_works_archive_and_research.py`):** `match_work_by_title` must normalize Arabic Alef/Ta-Marbuta/Ya variants and match aliases; `merge_research_into_work` must preserve `is_locked=true` characters and terms; `generate_forbidden_transliterations` must auto-generate rejected phonetic forms; multi-source research must work offline and with LLM batch synthesis.

### 8.13 Performance, Progress Telemetry & End-to-End Workflows
48. **Progress Broadcasts & Fast Loading (`test_progress_and_fast_loading.py`, `test_live_and_layout.py`, `test_batch5_fixes.py`):** WebSocket manager must broadcast concurrently without blocking on dead sockets; `create_project` + `import-local` must return full project and log `[PERF]`/`[DROP]` telemetry; `test_full_suite_e2e.py` must pass all 9 stages end-to-end.


---

## 9. Phased Build Roadmap for the New Repository

### Milestone 0: Cargo Workspace, Tauri v2 Shell, Embedded Axum, SQLite & Security Skeleton
- **Deliverables:**
  - Initialize Cargo workspace (`subnova-core`, `subnova-db`, `subnova-server`, `src-tauri`).
  - Implement `config.rs` (OS data dir fallback, `.env` loading), `desktop_prefs.rs` (atomic JSON + Windows priority class), `security.rs` (constant-time `X-SubNova-Token`, `validate_endpoint_url` SSRF filter, `is_allowed_ws_origin`, Windows DPAPI `SecretVault`), and `task_registry.rs`.
  - Implement `subnova-db` SQLite connection pool (`WAL`, `foreign_keys=ON`, `busy_timeout=5000`), pre-migration backup (`backups/` max 5), and full schema initialization for all 11 tables.
  - Implement Axum server skeleton with `TrustedHost`, `CORSMiddleware`, token middleware, `/api/health`, `/api/health/desktop-prefs`, `/ws` keepalive, and Tauri v2 host (`1380x880`, `#090B0E`, RTSS/GPU guard, native `DragDropEvent` emitter, native dialogs).
- **Verification Commands:**
  - `cargo test -p subnova-core -p subnova-db -p subnova-server`
  - `cargo clippy --all-targets -- -D warnings`
- **Exit Criteria:** `GET /api/health` returns `200`; missing token returns `401` on protected `/api/*` routes; DPAPI vault encrypt/decrypt round-trips; SQLite tables and WAL PRAGMAs pass verification.

### Milestone 1: Subtitle Parsers/Serializers, Formatting Isolation, Project CRUD & Export
- **Deliverables:**
  - Implement `subnova-subtitles`: `AssParser` (with `extract_header` and bilingual `SubNova_Source` injection), `SrtParser`, `VttParser`, `SbvParser`, `SubParser`, `ParserFactory` (BOM strip + content sniffing), and `FormattingManager` (tag isolation, stutter normalization, Arabic line balancing, `restore_formatting`, `anchor_arabic_bidi`).
  - Implement `path_utils.rs` (`.ara.` naming, `is_internal_project_dir`, `resolve_destination_info`, `resolve_unique_output_path`).
  - Implement all `/api/projects/*` endpoints (CRUD, single-cue update, multipart `/import`, zero-copy `/import-local`, `/save-to-disk` with `403`/`409` contracts, `/save-destination`, `/export` with RFC 5987 headers).
- **Verification Commands:**
  - `cargo test -p subnova-subtitles`
  - `cargo test -p subnova-server --test projects_and_export`
  - `cargo clippy --all-targets -- -D warnings`
- **Exit Criteria:** Behavioral Test Oracle items 1–14 and 20–24 pass 100%.

### Milestone 2: Media Engine (FFprobe/FFmpeg Extractor, Muxer, Range Streaming & Waveform)
- **Deliverables:**
  - Implement `subnova-media`: `ffprobe_inspector` (LRU-64 cache, fast probe flags, bitmap detection), `ffmpeg_extractor` (subtitle track extraction, 11025Hz mono MP3 waveform extraction + `anullsrc` silent fallback, disk cache), `ffmpeg_muxer` (`soft_mux`, `hard_burn`, filter escaping, same-file overwrite protection).
  - Implement process-tree termination & partial-output cleanup on `CancellationToken`.
  - Implement `/media/stream` HTTP Range (`206 Partial Content`) handler and all `/api/media/*` endpoints (`/inspect`, `/extract-track`, `/extract-waveform`, `/mux`, `/mux/cancel`, `/tasks/cancel`, `/upload`, native dialog/explorer routes).
- **Verification Commands:**
  - `cargo test -p subnova-media`
  - `cargo test -p subnova-server --test media_pipeline`
  - `cargo clippy --all-targets -- -D warnings`
- **Exit Criteria:** Behavioral Test Oracle items 15–19 pass with real test media fixtures (`arabic_sub.ass`, `test_sub.srt`, sample MKV/MP4).

### Milestone 3: AI/LLM Adapters, Profiles, Prompt Builder, Verifier, Queue & Session Cache
- **Deliverables:**
  - Implement `subnova-ai`: `LocalAIAdapter` (Ollama, LM Studio `/api/v0/models` + `/v1/models`, llama.cpp, vLLM, fail-fast errors, capability learning, Smooth PC Mode GPU yield, length-truncation token doubling, repetition loop retry), `CloudOpenAIAdapter`, `ClaudeAdapter`, `GeminiAdapter`.
  - Implement `prompt_builder`, `gemma4_profile`, `translategemma_profile`, `json_repairer` (6-stage), `context_translator` (`O(1)` index map), `translation_postprocessor`, `translation_verifier`, and `session_cache` (in-memory + SQLite + in-flight deduplication).
  - Implement `translation_queue` worker, `/api/translate/*` (including `/presets`, `/settings`, `/keys`, `/estimate`), and `/api/sessions/*`.
- **Verification Commands:**
  - `cargo test -p subnova-ai`
  - `cargo test -p subnova-server --test translation_and_cache` (using `wiremock` mock LLM servers)
  - `cargo clippy --all-targets -- -D warnings`
- **Exit Criteria:** Behavioral Test Oracle items 27–36 and 41–43 pass 100%.

### Milestone 4: Batch Folder Translation, QA Linter & Sync Engine
- **Deliverables:**
  - Implement `folder_scanner` (natural sort, stem pairing, bounded `Semaphore(4)` FFprobe + `select_best_subtitle_track`).
  - Implement `batch_runner` (sequential episode execution, `batch_episode_cues` resume checkpointing, 3-strike skip + `continue_on_error`, context overflow bisection, live `PATCH /config`, pause/resume/cancel, retry-failed, auto-save & soft-mux).
  - Implement `qa_linter` (`auto_fix_all` + `normalize_glossary_terms`) and `sync_engine` (`shift_time`, `linear_drift_sync`, `convert_framerate`, `enforce_minimum_gap`).
  - Wire `/api/batch/*` and `/api/qa-sync/*`.
- **Verification Commands:**
  - `cargo test -p subnova-ai --test batch_runner`
  - `cargo test -p subnova-subtitles --test qa_and_sync`
  - `cargo clippy --all-targets -- -D warnings`
- **Exit Criteria:** Behavioral Test Oracle items 37–40 and 44–45 pass 100%.

### Milestone 5: Works Archive, Media Recognizer & Deep Research Engine
- **Deliverables:**
  - Implement `subnova-db::works_db` (works, characters, terms, normalized Arabic alias matching, lock-protected merge, JSON/CSV export/import).
  - Implement `subnova-research`: `media_recognizer`, `web_research_sources` (AniList, Jikan, Wikipedia EN/AR, TVMaze, Fandom), `work_research_service` (deterministic phonetic Arabic, `generate_forbidden_transliterations`, LLM synthesis), and `work_context_compiler`.
  - Wire `/api/works/*` and `/api/media/recognize`.
- **Verification Commands:**
  - `cargo test -p subnova-research`
  - `cargo test -p subnova-server --test works_archive`
  - `cargo clippy --all-targets -- -D warnings`
- **Exit Criteria:** Behavioral Test Oracle items 46–47 pass 100%.

### Milestone 6: Frontend Carry-Over, Parity Verification & Tauri Release Bundling
- **Deliverables:**
  - Copy `subnova-studio/frontend/` directly into the new repository as the authoritative UI contract, wiring only minimal Tauri v2 integration hooks (session token bootstrap via IPC, native `subnova:native-drop` drag-drop bridge, native OS file/folder/save dialogs).
  - Copy `arabic_sub.ass` and `test_sub.srt` into `tests/fixtures/` and add Rust E2E integration test suite (`tests/integration_tests.rs`) covering all 48 Behavioral Test Oracle items.
  - Configure `tauri.conf.json` bundling (Windows MSI/NSIS + portable exe, optional FFmpeg/FFprobe sidecars).
- **Verification Commands:**
  - `cd frontend && npm run typecheck && npm run build`
  - `cargo test --workspace`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo tauri build`
- **Exit Criteria:** Zero TypeScript/Vite errors, zero Clippy warnings, 100% `cargo test --workspace` pass, and verified native desktop launch + drag-drop + video playback + translation + export smoke test.


---

## Appendix A: Complete Exact Data Schemas (JSON Wire Contract)

All Pydantic models, literal enums, defaults, and validation constraints from `models.py`, `batch_models.py`, `work_models.py`, `presets.py`, and `routes_*.py` are enumerated below verbatim.

### A.1 Core Models (`subnova-studio/backend/app/core/models.py`)

```rust
// Literal Enums
type StylePreset = "faithful_source" | "modern_standard_arabic" | "cinematic" | "anime_casual" | "documentary" | "custom";
type ProviderId = "ollama" | "lmstudio" | "llamacpp" | "vllm" | "openai" | "gemini" | "claude" | "deepseek" | "groq" | "openrouter";
type TranslationPresetSetting = "auto" | "best_quality" | "balanced" | "best_performance" | "anime_context" | "custom";
type QAMode = "strict" | "standard" | "fast";
type ProfileToggle = "auto" | "enabled" | "disabled";
type TrackType = "subtitle" | "audio" | "video";
type QAWarningType = "overlap" | "cps_too_high" | "line_too_long" | "empty_target" | "broken_tag" | "invalid_timing" | "line_shift" | "leaked_english" | "context_bleed" | "glossary_mismatch" | "forbidden_term";
type QASeverity = "error" | "warning" | "info";
type JobStatus = "idle" | "running" | "paused" | "completed" | "cancelled" | "failed";
```

| Model | Field | Type | Required / Default | Constraints / Validator Notes |
|---|---|---|---|---|
| `SubtitleCue` | `id` | `int` | Required | — |
| `SubtitleCue` | `start_ms` | `int` | Required | `ge=0` |
| `SubtitleCue` | `end_ms` | `int` | Required | `ge=0`; clamped `end_ms = max(start_ms, end_ms)` |
| `SubtitleCue` | `text` | `str` | Required | — |
| `SubtitleCue` | `translated_text` | `str` | `""` | — |
| `SubtitleCue` | `speaker` | `Optional[str]` | `None` | — |
| `SubtitleCue` | `style` | `Optional[str]` | `"Default"` | — |
| `SubtitleCue` | `layer` | `int` | `0` | `ge=0` |
| `SubtitleCue` | `margin_l` | `int` | `0` | `ge=0` |
| `SubtitleCue` | `margin_r` | `int` | `0` | `ge=0` |
| `SubtitleCue` | `margin_v` | `int` | `0` | `ge=0` |
| `SubtitleCue` | `effect` | `str` | `""` | — |
| `SubtitleCue` | `raw_tags` | `str` | `""` | — |
| `MediaTrack` | `index` | `int` | Required | `ge=0` |
| `MediaTrack` | `track_type` | `TrackType` | Required | — |
| `MediaTrack` | `codec_name` | `str` | Required | — |
| `MediaTrack` | `codec_long_name` | `Optional[str]` | `""` | — |
| `MediaTrack` | `language` | `Optional[str]` | `"und"` | — |
| `MediaTrack` | `title` | `Optional[str]` | `""` | — |
| `MediaTrack` | `is_default` | `bool` | `false` | — |
| `MediaTrack` | `is_forced` | `bool` | `false` | — |
| `MediaTrack` | `channels` | `Optional[int]` | `None` | — |
| `MediaTrack` | `sample_rate` | `Optional[int]` | `None` | — |
| `MediaTrack` | `is_bitmap` | `bool` | `false` | — |
| `GlossaryEntry` | `term` | `str` | Required | Stripped, non-empty |
| `GlossaryEntry` | `target` | `str` | Required | Stripped, non-empty |
| `GlossaryEntry` | `notes` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `gender` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `category` | `Optional[str]` | `"term"` | — |
| `GlossaryEntry` | `aliases` | `List[str]` | `[]` | — |
| `GlossaryEntry` | `plural_term` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `plural_target` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `speech_style` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `formality` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `address_rules` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `relationships_summary` | `Optional[str]` | `None` | — |
| `GlossaryEntry` | `catchphrases` | `List[Dict[str, str]]` | `[]` | — |
| `GlossaryEntry` | `forbidden_alternatives` | `List[str]` | `[]` | — |
| `GlossaryEntry` | `is_pinned` | `bool` | `false` | — |
| `GlossaryEntry` | `keep_original` | `bool` | `false` | — |
| `GlossaryEntry` | `role` | `Optional[str]` | `None` | — |
| `QAWarning` | `cue_id` | `int` | Required | `ge=0` |
| `QAWarning` | `type` | `QAWarningType` | Required | — |
| `QAWarning` | `severity` | `QASeverity` | Required | — |
| `QAWarning` | `message` | `str` | Required | — |
| `QAWarning` | `auto_fixable` | `bool` | `false` | — |
| `TranslationConfig` | `provider` | `ProviderId` | `"ollama"` | Normalized lowercase; empty -> `"ollama"` |
| `TranslationConfig` | `endpoint_url` | `Optional[str]` | `None` | — |
| `TranslationConfig` | `api_key` | `Optional[str]` | `None` | Stripped; empty -> `None`; `repr=False` |
| `TranslationConfig` | `model` | `str` | `"llama3:latest"` | Stripped |
| `TranslationConfig` | `source_lang` | `str` | `"English"` | Stripped |
| `TranslationConfig` | `target_lang` | `str` | `"Arabic"` | Stripped |
| `TranslationConfig` | `style_preset` | `StylePreset` | `"faithful_source"` | — |
| `TranslationConfig` | `custom_system_prompt` | `Optional[str]` | `None` | — |
| `TranslationConfig` | `translation_preset` | `Optional[TranslationPresetSetting]` | `None` | Applies preset fields if not explicitly set |
| `TranslationConfig` | `qa_mode` | `QAMode` | `"standard"` | — |
| `TranslationConfig` | `glossary_injection` | `bool` | `true` | — |
| `TranslationConfig` | `force_prev_ctx` | `bool` | `false` | — |
| `TranslationConfig` | `batch_size_explicit` | `bool` | `false` | — |
| `TranslationConfig` | `batch_size` | `int` | `6` | `ge=1, le=50` |
| `TranslationConfig` | `concurrency` | `int` | `1` | `ge=1, le=20`; forced `1` if `smooth_pc_mode=true` |
| `TranslationConfig` | `temperature` | `float` | `0.3` | `ge=0.0, le=2.0` |
| `TranslationConfig` | `repeat_penalty` | `float` | `1.18` | `ge=1.0, le=2.0` |
| `TranslationConfig` | `top_p` | `float` | `0.85` | `ge=0.0, le=1.0` |
| `TranslationConfig` | `min_p` | `float` | `0.05` | `ge=0.0, le=1.0` |
| `TranslationConfig` | `context_prev_count` | `int` | `4` | `ge=0, le=50` |
| `TranslationConfig` | `context_next_count` | `int` | `1` | `ge=0, le=50` |
| `TranslationConfig` | `smooth_pc_mode` | `Optional[bool]` | `None` | Local default `concurrency <= 1` (unless `best_performance`) |
| `TranslationConfig` | `gpu_yield_ms` | `Optional[int]` | `None` | `ge=0, le=2000`; `150` if `smooth_pc_mode=true`, else `0` |
| `TranslationConfig` | `local_num_batch` | `Optional[int]` | `None` | `ge=32, le=2048`; `256` if `smooth_pc_mode=true`, else `512` |
| `TranslationConfig` | `local_num_ctx` | `Optional[int]` | `None` | `ge=512, le=16384` |
| `TranslationConfig` | `selected_cue_ids` | `Optional[List[int]]` | `None` | — |
| `TranslationConfig` | `custom_instruction` | `Optional[str]` | `None` | — |
| `TranslationConfig` | `skip_signs` | `bool` | `false` | — |
| `TranslationConfig` | `skip_songs` | `bool` | `true` | — |
| `TranslationConfig` | `bidi_rlm_anchor` | `bool` | `false` | — |
| `TranslationConfig` | `use_translation_cache` | `bool` | `true` | — |
| `TranslationConfig` | `small_model_mode` | `Optional[bool]` | `None` | — |
| `TranslationConfig` | `small_model_batch_size` | `Optional[int]` | `None` | `ge=1, le=50`; default `1` for TranslateGemma, else `3` |
| `TranslationConfig` | `translategemma_fast_profile` | `ProfileToggle` | `"auto"` | — |
| `TranslationConfig` | `gemma4_fast_profile` | `ProfileToggle` | `"auto"` | — |
| `TranslationConfig` | `isolated_retry` | `bool` | `false` | — |
| `TranslationJob` | `id` | `str` | Required | — |
| `TranslationJob` | `project_id` | `str` | Required | — |
| `TranslationJob` | `status` | `JobStatus` | `"idle"` | — |
| `TranslationJob` | `total_cues` | `int` | `0` | `ge=0` |
| `TranslationJob` | `completed_cues` | `int` | `0` | `ge=0` |
| `TranslationJob` | `failed_cues` | `int` | `0` | `ge=0` |
| `TranslationJob` | `translated_cues` | `int` | `0` | `ge=0` |
| `TranslationJob` | `skipped_cues` | `int` | `0` | `ge=0` |
| `TranslationJob` | `untranslated_cues` | `int` | `0` | `ge=0` |
| `TranslationJob` | `untranslated_cue_ids` | `List[int]` | `[]` | — |
| `TranslationJob` | `current_batch` | `int` | `0` | `ge=0` |
| `TranslationJob` | `total_batches` | `int` | `0` | `ge=0` |
| `TranslationJob` | `error_message` | `Optional[str]` | `None` | — |
| `Project` | `id` | `str` | Required | — |
| `Project` | `name` | `str` | Required | `min_length=1`, stripped |
| `Project` | `work_id` | `Optional[str]` | `None` | — |
| `Project` | `media_path` | `Optional[str]` | `None` | — |
| `Project` | `media_duration_sec` | `Optional[float]` | `None` | `ge=0.0`; invalid/NaN/Inf/neg -> `0.0` |
| `Project` | `source_dir` | `Optional[str]` | `None` | — |
| `Project` | `original_filename` | `Optional[str]` | `None` | — |
| `Project` | `raw_ass_header` | `Optional[str]` | `None` | — |
| `Project` | `source_lang` | `str` | `"English"` | — |
| `Project` | `target_lang` | `str` | `"Arabic"` | — |
| `Project` | `style_preset` | `StylePreset` | `"modern_standard_arabic"` | — |
| `Project` | `created_at` | `float` | `time.time()` | — |
| `Project` | `updated_at` | `float` | `time.time()` | — |
| `Project` | `cues` | `List[SubtitleCue]` | `[]` | — |
| `Project` | `glossary` | `List[GlossaryEntry]` | `[]` | — |

### A.2 Batch Models (`subnova-studio/backend/app/core/batch_models.py`)

```rust
type BatchFileType = "video" | "subtitle";
type BatchEpisodeStatus = "pending" | "extracting" | "translating" | "muxing" | "completed" | "failed" | "skipped";
type BatchJobStatus = "idle" | "running" | "paused" | "cancelling" | "completed" | "cancelled" | "failed";
type BatchOutputMode = "subtitle_only" | "soft_mux" | "both";
type BatchSubFormat = "ass" | "srt";
```

| Model | Field | Type | Required / Default | Constraints / Validator Notes |
|---|---|---|---|---|
| `ScannedTrackInfo` | `index` | `int` | Required | `ge=0` |
| `ScannedTrackInfo` | `codec_name` | `str` | Required | — |
| `ScannedTrackInfo` | `language` | `Optional[str]` | `"und"` | — |
| `ScannedTrackInfo` | `title` | `Optional[str]` | `""` | — |
| `ScannedTrackInfo` | `is_default` | `bool` | `false` | — |
| `ScannedFileItem` | `file_path` | `str` | Required | Stripped |
| `ScannedFileItem` | `filename` | `str` | Required | Stripped |
| `ScannedFileItem` | `file_type` | `BatchFileType` | Required | — |
| `ScannedFileItem` | `size_bytes` | `int` | `0` | `ge=0` |
| `ScannedFileItem` | `duration_sec` | `float` | `0.0` | `ge=0.0`; invalid/NaN/Inf/neg -> `0.0` |
| `ScannedFileItem` | `matched_sub_path` | `Optional[str]` | `None` | — |
| `ScannedFileItem` | `tracks` | `List[ScannedTrackInfo]` | `[]` | — |
| `ScannedFileItem` | `suggested_stream_index` | `Optional[int]` | `None` | — |
| `BatchScanResult` | `folder_path` | `str` | Required | — |
| `BatchScanResult` | `folder_name` | `str` | Required | — |
| `BatchScanResult` | `items` | `List[ScannedFileItem]` | `[]` | — |
| `BatchScanResult` | `total_videos` | `int` | `0` | `ge=0` |
| `BatchScanResult` | `total_subtitles` | `int` | `0` | `ge=0` |
| `BatchEpisode` | `id` | `str` | Required | — |
| `BatchEpisode` | `batch_id` | `str` | Required | — |
| `BatchEpisode` | `file_path` | `str` | Required | Stripped |
| `BatchEpisode` | `filename` | `str` | Required | Stripped |
| `BatchEpisode` | `file_type` | `BatchFileType` | `"video"` | — |
| `BatchEpisode` | `order_index` | `int` | `0` | `ge=0` |
| `BatchEpisode` | `selected` | `bool` | `true` | — |
| `BatchEpisode` | `stream_index` | `int` | `0` | `ge=0` |
| `BatchEpisode` | `codec_name` | `str` | `"subrip"` | — |
| `BatchEpisode` | `matched_sub_path` | `Optional[str]` | `None` | — |
| `BatchEpisode` | `status` | `BatchEpisodeStatus` | `"pending"` | — |
| `BatchEpisode` | `project_id` | `Optional[str]` | `None` | — |
| `BatchEpisode` | `total_cues` | `int` | `0` | `ge=0` |
| `BatchEpisode` | `completed_cues` | `int` | `0` | `ge=0` |
| `BatchEpisode` | `failed_cues` | `int` | `0` | `ge=0` |
| `BatchEpisode` | `error_message` | `Optional[str]` | `None` | — |
| `BatchEpisode` | `output_path` | `Optional[str]` | `None` | — |
| `BatchEpisode` | `output_sub_path` | `Optional[str]` | `None` | — |
| `BatchEpisode` | `output_video_path` | `Optional[str]` | `None` | — |
| `BatchEpisode` | `custom_output_name` | `Optional[str]` | `None` | — |
| `BatchJob` | `id` | `str` | Required | — |
| `BatchJob` | `folder_path` | `str` | Required | Stripped |
| `BatchJob` | `name` | `str` | Required | Stripped |
| `BatchJob` | `status` | `BatchJobStatus` | `"idle"` | — |
| `BatchJob` | `config` | `TranslationConfig` | Required | — |
| `BatchJob` | `output_mode` | `BatchOutputMode` | `"both"` | — |
| `BatchJob` | `sub_format` | `BatchSubFormat` | `"ass"` | — |
| `BatchJob` | `continue_on_error` | `bool` | `true` | — |
| `BatchJob` | `output_dir` | `Optional[str]` | `None` | — |
| `BatchJob` | `output_suffix` | `str` | `".ara"` | — |
| `BatchJob` | `glossary_project_id` | `Optional[str]` | `None` | — |
| `BatchJob` | `work_id` | `Optional[str]` | `None` | — |
| `BatchJob` | `preserve_source_style` | `bool` | `true` | — |
| `BatchJob` | `bidi_rlm_anchor` | `bool` | `false` | — |
| `BatchJob` | `created_at` | `float` | `time.time()` | — |
| `BatchJob` | `updated_at` | `float` | `time.time()` | — |
| `BatchJob` | `current_episode_index` | `int` | `0` | `ge=0` |
| `BatchJob` | `total_episodes` | `int` | `0` | `ge=0` |
| `BatchJob` | `completed_episodes` | `int` | `0` | `ge=0` |
| `BatchJob` | `failed_episodes` | `int` | `0` | `ge=0` |
| `BatchJob` | `episodes` | `List[BatchEpisode]` | `[]` | — |

### A.3 Works Archive Models (`subnova-studio/backend/app/core/work_models.py`)

```rust
type MediaWorkType = "anime" | "series" | "movie" | "game" | "manga" | "documentary" | "other";
type CharacterGender = "male" | "female" | "neutral" | "unknown";
type CharacterRole = "main" | "supporting" | "antagonist" | "minor";
type SpeechFormality = "formal" | "royal" | "casual" | "slang" | "archaic" | "childlike" | "military" | "stoic" | "polite";
type EntryOrigin = "internet" | "manual" | "hybrid";
type TermCategory = "term" | "location" | "organization" | "ability" | "title" | "honorific" | "catchphrase" | "forbidden";
```

| Model | Field | Type | Required / Default | Constraints / Validator Notes |
|---|---|---|---|---|
| `CharacterRelationship` | `target_name` | `str` | Required | Stripped |
| `CharacterRelationship` | `relation` | `str` | Required | Stripped |
| `CharacterRelationship` | `address_style` | `str` | `""` | — |
| `CharacterCatchphrase` | `source` | `str` | Required | Stripped |
| `CharacterCatchphrase` | `target` | `str` | Required | Stripped |
| `CharacterCatchphrase` | `notes` | `str` | `""` | — |
| `WorkCharacter` | `id` | `str` | Required | — |
| `WorkCharacter` | `work_id` | `str` | Required | — |
| `WorkCharacter` | `source_name` | `str` | Required | Stripped |
| `WorkCharacter` | `arabic_name` | `str` | Required | Stripped |
| `WorkCharacter` | `aliases` | `List[str]` | `[]` | — |
| `WorkCharacter` | `gender` | `CharacterGender` | `"unknown"` | Normalizes `"m"`, `"man"`, `"boy"`, `"ذكر"`, `"مذكر"` -> `"male"`; `"f"`, `"woman"`, `"girl"`, `"أنثى"`, `"مؤنث"` -> `"female"`; `"non-binary"`, `"nonbinary"`, `"محايد"` -> `"neutral"` |
| `WorkCharacter` | `role` | `CharacterRole` | `"supporting"` | Normalizes `"protagonist"`, `"lead"`, `"رئيسية"` -> `"main"`; `"villain"`, `"خصم"` -> `"antagonist"`; `"background"`, `"ثانوية"` -> `"minor"` |
| `WorkCharacter` | `is_pinned` | `bool` | `false` | — |
| `WorkCharacter` | `personality` | `str` | `""` | — |
| `WorkCharacter` | `speech_style` | `str` | `""` | — |
| `WorkCharacter` | `formality` | `SpeechFormality` | `"casual"` | Unknown values default to `"casual"` |
| `WorkCharacter` | `address_rules` | `str` | `""` | — |
| `WorkCharacter` | `relationships` | `List[CharacterRelationship]` | `[]` | — |
| `WorkCharacter` | `catchphrases` | `List[CharacterCatchphrase]` | `[]` | — |
| `WorkCharacter` | `notes` | `str` | `""` | — |
| `WorkCharacter` | `origin` | `EntryOrigin` | `"manual"` | — |
| `WorkCharacter` | `is_locked` | `bool` | `false` | — |
| `WorkCharacter` | `created_at` | `float` | `time.time()` | — |
| `WorkCharacter` | `updated_at` | `float` | `time.time()` | — |
| `WorkTerm` | `id` | `str` | Required | — |
| `WorkTerm` | `work_id` | `str` | Required | — |
| `WorkTerm` | `term` | `str` | Required | Stripped |
| `WorkTerm` | `target` | `str` | Required | Stripped |
| `WorkTerm` | `plural_term` | `str` | `""` | — |
| `WorkTerm` | `plural_target` | `str` | `""` | — |
| `WorkTerm` | `category` | `TermCategory` | `"term"` | — |
| `WorkTerm` | `gender` | `Optional[str]` | `None` | — |
| `WorkTerm` | `notes` | `str` | `""` | — |
| `WorkTerm` | `forbidden_alternatives` | `List[str]` | `[]` | — |
| `WorkTerm` | `origin` | `EntryOrigin` | `"manual"` | — |
| `WorkTerm` | `is_locked` | `bool` | `false` | — |
| `WorkTerm` | `created_at` | `float` | `time.time()` | — |
| `WorkTerm` | `updated_at` | `float` | `time.time()` | — |
| `WorkSourceRef` | `provider` | `str` | Required | — |
| `WorkSourceRef` | `title` | `str` | `""` | — |
| `WorkSourceRef` | `url` | `str` | `""` | — |
| `WorkSourceRef` | `fetched_at` | `float` | `time.time()` | — |
| `WorkArchiveItem` | `id` | `str` | Required | — |
| `WorkArchiveItem` | `canonical_title` | `str` | Required | Stripped |
| `WorkArchiveItem` | `arabic_title` | `str` | `""` | — |
| `WorkArchiveItem` | `media_type` | `MediaWorkType` | `"anime"` | — |
| `WorkArchiveItem` | `aliases` | `List[str]` | `[]` | — |
| `WorkArchiveItem` | `synopsis` | `str` | `""` | — |
| `WorkArchiveItem` | `world_rules` | `str` | `""` | — |
| `WorkArchiveItem` | `default_style_preset` | `Optional[str]` | `None` | — |
| `WorkArchiveItem` | `cover_url` | `str` | `""` | — |
| `WorkArchiveItem` | `sources` | `List[WorkSourceRef]` | `[]` | — |
| `WorkArchiveItem` | `origin` | `EntryOrigin` | `"manual"` | — |
| `WorkArchiveItem` | `characters` | `List[WorkCharacter]` | `[]` | — |
| `WorkArchiveItem` | `terms` | `List[WorkTerm]` | `[]` | — |
| `WorkArchiveItem` | `created_at` | `float` | `time.time()` | — |
| `WorkArchiveItem` | `updated_at` | `float` | `time.time()` | — |
| `WorkArchiveItem` | `last_researched_at` | `Optional[float]` | `None` | — |

### A.4 Translation Presets Registry (`subnova-studio/backend/app/core/presets.py`)

`BATCH_SIZE_MIN = 1`, `BATCH_SIZE_MAX = 50`, `DEFAULT_TRANSLATION_SETTINGS = { "translation_preset": "balanced", "batch_size": 5 }`.

| Preset ID | `batch_size` | `prev_ctx` | `next_ctx` | `temperature` | `repeat_penalty` | `qa_mode` | `glossary_injection` | `rich_character_context` | Extra Flag |
|---|---|---|---|---|---|---|---|---|---|
| `best_quality` | `1` | `0` | `0` | `0.1` | `1.06` | `"strict"` | `true` | `false` | — |
| `balanced` | `5` | `2` | `0` | `0.15` | `1.05` | `"standard"` | `true` | `false` | `auto_disable_prev_ctx_for_translategemma: true` |
| `best_performance` | `15` | `0` | `0` | `0.15` | `1.03` | `"fast"` | `true` | `false` | — |
| `anime_context` | `8` | `3` | `1` | `0.2` | `1.05` | `"strict"` | `true` | `true` | — |
| `custom` | `null` | `null` | `null` | `null` | `null` | `"standard"` | `true` | `false` | — |

### A.5 Route Request Models (`subnova-studio/backend/app/api/routes_*.py`)

| Router | Model | Exact Fields (`name: type = default [constraints]`) |
|---|---|---|
| `routes_health.py` | `DesktopPrefsUpdate` | `disable_webview_gpu: Optional[bool] = None`, `lower_backend_priority: Optional[bool] = None` |
| `routes_projects.py` | `ProjectCreateRequest` | `name: str`, `source_lang: str = "English"`, `target_lang: str = "Arabic"`, `style_preset: str = "modern_standard_arabic"`, `media_path: Optional[str] = None`, `original_filename: Optional[str] = None`, `source_dir: Optional[str] = None`, `ingest_mode: Optional[str] = None` |
| `routes_projects.py` | `CueUpdateRequest` | `start_ms: Optional[int] = None`, `end_ms: Optional[int] = None`, `text: Optional[str] = None`, `translated_text: Optional[str] = None`, `speaker: Optional[str] = None` |
| `routes_projects.py` | `SaveSubtitleDiskRequest` | `format: str = "srt"`, `mode: str = "translated"`, `destination_dir: Optional[str] = None`, `custom_filename: Optional[str] = None`, `exact_output_path: Optional[str] = None`, `font_name: str = "Cairo"`, `font_size: int = 48`, `preserve_source_style: bool = True` |
| `routes_projects.py` | `ImportLocalFileRequest` | `file_path: str`, `task_id: Optional[str] = None` |
| `routes_media.py` | `CancelMuxRequest` | `project_id: str` |
| `routes_media.py` | `CancelTaskRequest` | `task_id: str` |
| `routes_media.py` | `MediaRecognizeRequest` | `filename: str`, `project_id: Optional[str] = None`, `dialogue_lines: Optional[List[str]] = None`, `config: Optional[TranslationConfig] = None`, `task_id: Optional[str] = None` |
| `routes_media.py` | `InspectMediaRequest` | `media_path: str`, `task_id: Optional[str] = None` |
| `routes_media.py` | `ExtractTrackRequest` | `project_id: str`, `media_path: str`, `stream_index: int`, `codec_name: str = "subrip"`, `task_id: Optional[str] = None` |
| `routes_media.py` | `MuxVideoRequest` | `project_id: str`, `video_path: str`, `mux_type: str = "soft"`, `target_format: str = "mkv"`, `language: str = "ara"`, `track_title: str = "SubNova Arabic"`, `destination_dir: Optional[str] = None`, `custom_filename: Optional[str] = None`, `exact_output_path: Optional[str] = None`, `task_id: Optional[str] = None` |
| `routes_media.py` | `BrowseFolderRequest` | `initial_dir: Optional[str] = None` |
| `routes_media.py` | `SaveFileDialogRequest` | `initial_dir: Optional[str] = None`, `default_filename: str = "subtitles.ara.srt"`, `default_ext: str = ".srt"` |
| `routes_media.py` | `OpenInExplorerRequest` | `target_path: str` |
| `routes_translate.py` | `StartTranslationRequest` | `project_id: str`, `config: TranslationConfig` |
| `routes_translate.py` | `JobActionRequest` | `job_id: str` |
| `routes_translate.py` | `EstimateRequest` | `project_id: str`, `config: TranslationConfig` |
| `routes_translate.py` | `ModelsRequest` | `provider: str = "ollama"`, `endpoint_url: Optional[str] = None`, `api_key: Optional[str] = None` |
| `routes_translate.py` | `SaveProviderKeyRequest` | `provider: str`, `api_key: str` |
| `routes_translate.py` | `TestConnectionRequest` | `provider: str = "ollama"`, `endpoint_url: Optional[str] = None`, `api_key: Optional[str] = None` |
| `routes_translate.py` | `TranslationSettingsUpdate` | `translation_preset: Optional[TranslationPresetSetting] = None`, `batch_size: Optional[int] = Field(default=None, ge=1, le=50)` |
| `routes_qa_sync.py` | `ShiftRequest` | `project_id: str`, `delta_ms: int` |
| `routes_qa_sync.py` | `LinearDriftRequest` | `project_id: str`, `t1_orig: int (ge=0)`, `t1_target: int (ge=0)`, `t2_orig: int (ge=0)`, `t2_target: int (ge=0)` |
| `routes_qa_sync.py` | `FramerateRequest` | `project_id: str`, `from_fps: float (gt=0.0, finite)`, `to_fps: float (gt=0.0, finite)` |
| `routes_qa_sync.py` | `MinGapRequest` | `project_id: str`, `min_gap_ms: int = Field(default=80, ge=0)` |
| `routes_batch.py` | `ScanFolderRequest` | `folder_path: str`, `task_id: Optional[str] = None` |
| `routes_batch.py` | `EpisodeInput` | `file_path: str`, `filename: str`, `file_type: Literal["video","subtitle"] = "video"`, `selected: bool = True`, `stream_index: int = Field(default=0, ge=0)`, `codec_name: str = "subrip"`, `matched_sub_path: Optional[str] = None`, `custom_output_name: Optional[str] = None` |
| `routes_batch.py` | `CreateBatchJobRequest` | `folder_path: str`, `name: Optional[str] = None`, `config: TranslationConfig`, `output_mode: Literal["subtitle_only","soft_mux","both"] = "both"`, `sub_format: Literal["ass","srt"] = "ass"`, `continue_on_error: bool = True`, `output_dir: Optional[str] = None`, `output_suffix: str = ".ara"`, `glossary_project_id: Optional[str] = None`, `work_id: Optional[str] = None`, `preserve_source_style: bool = True`, `bidi_rlm_anchor: bool = False`, `episodes: List[EpisodeInput]` |
| `routes_batch.py` | `UpdateBatchConfigRequest` | `config: Optional[TranslationConfig] = None`, `output_mode: Optional[Literal["subtitle_only","soft_mux","both"]] = None`, `sub_format: Optional[Literal["ass","srt"]] = None`, `continue_on_error: Optional[bool] = None`, `output_dir: Optional[str] = None`, `output_suffix: Optional[str] = None`, `glossary_project_id: Optional[str] = None`, `work_id: Optional[str] = None`, `preserve_source_style: Optional[bool] = None`, `bidi_rlm_anchor: Optional[bool] = None` |
| `routes_batch.py` | `RetryBatchRequest` | `episode_id: Optional[str] = None` |
| `routes_works.py` | `CreateWorkRequest` | `canonical_title: str`, `arabic_title: str = ""`, `media_type: MediaWorkType = "anime"`, `aliases: List[str] = []`, `synopsis: str = ""`, `world_rules: str = ""`, `default_style_preset: Optional[str] = None`, `cover_url: str = ""` |
| `routes_works.py` | `UpdateWorkRequest` | `canonical_title: Optional[str] = None`, `arabic_title: Optional[str] = None`, `media_type: Optional[MediaWorkType] = None`, `aliases: Optional[List[str]] = None`, `synopsis: Optional[str] = None`, `world_rules: Optional[str] = None`, `default_style_preset: Optional[str] = None`, `cover_url: Optional[str] = None` |
| `routes_works.py` | `MatchWorkRequest` | `filename_or_title: str` |
| `routes_works.py` | `DeepResearchRequest` | `query: str`, `media_type: MediaWorkType = "anime"`, `work_id: Optional[str] = None`, `project_id: Optional[str] = None`, `mode: Literal["preview","save","merge"] = "preview"`, `config: Optional[TranslationConfig] = None`, `task_id: Optional[str] = None`, `custom_urls: Optional[List[str]] = None`, `use_llm: bool = True` |
| `routes_works.py` | `CharacterInputRequest` | `source_name: str`, `arabic_name: str`, `aliases: List[str] = []`, `gender: str = "unknown"`, `role: str = "supporting"`, `is_pinned: Optional[bool] = None`, `personality: str = ""`, `speech_style: str = ""`, `formality: str = "casual"`, `address_rules: str = ""`, `relationships: List[CharacterRelationship] = []`, `catchphrases: List[CharacterCatchphrase] = []`, `notes: str = ""`, `is_locked: Optional[bool] = None` |
| `routes_works.py` | `TermInputRequest` | `term: str`, `target: str`, `plural_term: str = ""`, `plural_target: str = ""`, `category: str = "term"`, `gender: Optional[str] = None`, `notes: str = ""`, `forbidden_alternatives: List[str] = []`, `auto_forbidden: bool = True`, `is_locked: Optional[bool] = None` |
| `routes_works.py` | `ImportWorksRequest` | `payload: Any` |


---

## Appendix B: Verbatim AI Prompt Templates & Formatting Rules

All prompt strings, regexes, and assembly rules below are extracted verbatim from `prompt_builder.py`, `gemma4_profile.py`, `translategemma_profile.py`, `work_research_service.py`, and `work_context_compiler.py`.

### B.1 Standard Prompt Builder (`subnova-studio/backend/app/services/prompt_builder.py`)

#### B.1.1 Constants & Style Presets
```python
LOCAL_PROVIDERS = ("ollama", "lmstudio", "llamacpp", "vllm")
_METADATA_SPEAKERS = {
    "sign", "signs", "title", "titles", "screen", "caption", "captions", "sfx",
    "note", "notes", "text", "op", "ed", "karaoke", "typeset", "default",
    "main", "dialogue", "song", "songs", "lyrics", "credit", "credits", "subtitle",
}
SIGN_BRACKET_PREFIXES = ("(", "[", "【", "〔", "（", "{", "「")

STYLE_PRESETS = {
    "faithful_source": (
        "Strictly preserve the exact style, tone, register, and character voice of the source dialogue "
        "(الحفاظ التام على أسلوب وستايل النص المصدر بدون زيادة أو تفلسف). "
        "Do NOT invent artificial flair, embellishments, or flowery phrasing that does not exist in the source. "
        "If the source is casual, keep it casual; if formal, keep it formal; if slang or humorous, preserve its exact intent."
    ),
    "modern_standard_arabic": (
        "Translate into natural, concise Modern Standard Arabic (الفصحى السلسة) suitable for subtitles. "
        "Avoid dialect/colloquial words and literal English idioms; keep grammar and gender agreement accurate."
    ),
    "cinematic": (
        "Translate with cinematic, dramatic flair suited for high-budget films and series. "
        "Use expressive vocabulary, emotional punch, and concise dialogue that fits screen pacing."
    ),
    "anime_casual": (
        "Translate suited for anime and youth media: lively, engaging dialogue while maintaining "
        "clean Arabic phrasing. Pay special attention to honorific tones, camaraderie, and character personality."
    ),
    "documentary": (
        "Translate with formal, accurate, objective documentary terminology. "
        "Maintain dignified, authoritative Arabic academic and journalistic prose."
    ),
}
```

#### B.1.2 Glossary Block Templates (`build_system_prompt`)
- **Female Character (`small_local` / `translategemma`):** `- {term} = {target} [FEMALE / مؤنث{ | formality}]: {speech_style[:80]}` (or `- {term} [FEMALE / مؤنث] (transliterate name into Arabic)` when target has no Arabic letters and `keep_original=false`).
- **Female Character (standard/cloud):** `- {term}: Female -> {target} [FEMALE - استخدمي/استخدم ضمائر وأفعال التأنيث دائمًا معها] (تأنيث تام في حديثها عن نفسها ومخاطبتها والحديث عنها){ — voice_bits}{ (notes)}` where `voice_bits` joins `النبرة: {formality}`, `أسلوب الحديث: {speech_style}`, `المخاطبة والضمائر: {address_rules}`, `العلاقات: {relationships_summary}` with `" | "`.
- **Male Character (`small_local` / `translategemma`):** `- {term} = {target} [MALE / مذكر{ | formality}]: {speech_style[:80]}` (or `- {term} [MALE / مذكر] (transliterate name into Arabic)`).
- **Male Character (standard/cloud):** `- {term}: Male -> {target} [MALE - استخدم ضمائر وأفعال التذكير دائمًا معه] (تذكير تام في حديثه عن نفسه ومخاطبته والحديث عنه){ — voice_bits}{ (notes)}`.
- **Forbidden (`gender in ("forbidden", "ممنوع")`):** `- {term}: Forbidden: '{target}' (يمنع استخدام هذه الترجمة){ (notes)}`.
- **Term (`small_local` / `translategemma`):** `- {term} = {target}{ | plural_term -> plural_target}{ [ممنوع تماماً: alt1، alt2]}`.
- **Term (standard/cloud):** `- {term} -> {target}{ | plural_term -> plural_target} (التزم بهذه الكلمة حرفيًا ويُمنع استبدالها بأي مرادف آخر){ [ممنوع تماماً: ...]}{ (notes)}`.
- **Section Headers:**
  - `CHARACTERS & GLOSSARY (strict masculine/feminine agreement — التزم بأسلوب كل شخصية وتذكيرها/تأنيثها في: حديثها عن نفسها، ومخاطبتها أنتَ/أنتِ، والحديث عنها هو/هي):`
  - `FORBIDDEN TRANSLATIONS (DO NOT USE):`
  - `PROJECT GLOSSARY & CATCHPHRASES (Strict 100% Unification — No Synonyms):`
  - Optional directive: `\n\nSPECIAL DIRECTIVE FOR THIS BATCH: {config.custom_instruction}`

#### B.1.3 Verbatim System Prompts (`build_system_prompt`)
```text
# 1. Isolated Retry Mode (isolated_retry=True)
Translate this single {source_lang} subtitle line into concise, natural Modern Standard {target_lang} (الفصحى السلسة). Translate every word into Arabic with zero English words, no dialect, no ASS tags, and no notes.

Return ONLY valid JSON:
{"translations": [{"id": 1, "translation": "..."}]}   # if is_small_local or is_tg
[{"id": 1, "translation": "..."}]                     # otherwise

# 2. Small Local / TranslateGemma JSON Mode (is_small_local or is_tg)
Translate {source_lang} subtitles to {target_lang}.
Style: {tg_style}
Rules:
- MEANING OVER TRANSLITERATION: Translate nouns/titles/creatures by meaning (e.g. "Titans"->"العمالقة" not "تايتنز"); transliterate only personal names.
- CONTEXTUAL & TIMING ACCURACY: Natural dialogue, <=42 chars/line, no filler.
- STRICT LINE BOUNDARY: Map each [id] 1-to-1; NEVER pull words or phrases from the next line [N+1].
- NO CONTEXT BLEED: Reference lines are read-only; never copy or repeat prior lines.
- NO FEMININE OVER-GENERALIZATION: لا تستخدم صيغة التأنيث إلا إذا كان السياق أو الاسم يشير بوضوح إلى الشخصية الأنثوية، ولا تعمّمها على المتحدثين الذكور في نفس المشهد.
- Zero Leaked English: Translate every word into Arabic; no ASS tags, metadata labels, or notes.{glossary_str}{custom_instruction_str}

Return ONLY valid JSON:
{"translations": [{"id": 1, "translation": "..."}]}

# 3. Standard / Cloud Mode
You are SubNova AI, a subtitle localizer ({source_lang} -> {target_lang}).

RULES:
1. Style: {style_desc}
2. MEANING OVER TRANSLITERATION (ترجمة المعنى لا التعريب الحرفي): Translate every meaningful noun, creature, rank, title, organization, and idiom into its true contextual Arabic meaning — NEVER phonetically transliterate English words (e.g., "Titans" -> "العمالقة" NOT "تايتنز", "Commander" -> "القائد" NOT "كوماندر", "Guild" -> "النقابة" NOT "غيلد"). Transliterate ONLY personal proper names unless listed in Glossary.
3. CONTEXTUAL & TIMING ACCURACY: Translate idioms by exact contextual meaning and keep each line concise for subtitle pacing (<= 42 chars/line).
4. STRICT LINE BOUNDARY: Map each [id] 1-to-1; never merge or split lines. NEVER pull words or phrases from the next line [N+1].
5. Zero Leaked English & Clean Text: Translate every English word unless listed in Glossary. No ASS tags ({...}), backslashes, or notes.
6. Gender & Context: Match speaker/listener gender (مذكر/مؤنث) from Characters & Previous Context. NO CONTEXT BLEED (do not repeat previous endings).
   - NO FEMININE OVER-GENERALIZATION: لا تستخدم صيغة التأنيث إلا إذا كان السياق أو الاسم يشير بوضوح إلى الشخصية الأنثوية، ولا تعمّمها على المتحدثين الذكور في نفس المشهد.{glossary_str}{custom_instruction_str}

OUTPUT (STRICT JSON ARRAY ONLY):
[{"id": 1, "translation": "النص المترجم"}]
```
Note: `CloudOpenAIAdapter` appends `\n\nOUTPUT CONTRACT: You MUST return a valid JSON object with a 'translations' key: {"translations": [{"id": 1, "translation": "..."}]}` to `system_content`.

#### B.1.4 User Prompt Headers (`build_user_prompt`)
- **Isolated Retry:** `[GLOSSARY]` -> `[TRANSLATE THIS LINE TO ARABIC JSON]` -> `[{id}] {clean_text}`
- **Small Local (non-`anime_context`):** `[READ-ONLY REFERENCE — DO NOT TRANSLATE OR COPY]` (last 2 `context_prev`) -> `[GLOSSARY — USE EXACT TERMS]` -> `[TRANSLATE ONLY THE LINES BELOW TO ARABIC JSON]` -> `[{id}] {clean_text}`
- **Standard / Rich Context:**
  - `[Previous Context (Last lines for natural flow & gender) - Do NOT translate]` (`#{id} {spk}{clean_src} => {clean_tr}`, truncated at `220` chars)
  - `[Active Terms & Characters for This Batch]`
  - `[Cues To Translate - Return JSON]` (`[{id}] {spk_part}{clean_text}`)
  - `[Upcoming Context - Do not translate]` (`#{id} {spk}{clean_next}`)

### B.2 Gemma 4 Profile (`subnova-studio/backend/app/services/gemma4_profile.py`)

#### B.2.1 Regexes & Tier Detection
```python
_GEMMA4_RE = re.compile(r"gemma[\-_]?4", re.IGNORECASE)
_EDGE_TIER_RE = re.compile(r"(?:^|[\-_:/])(?:e2b|e4b|2b|4b)(?:$|[\-_:/])", re.IGNORECASE)
_CHANNEL_THOUGHT_RE = re.compile(r"<\|channel>thought[\s\S]*?<channel\|>", re.IGNORECASE)
_UNCLOSED_CHANNEL_THOUGHT_RE = re.compile(r"<\|channel>thought[\s\S]*$", re.IGNORECASE)
_THOUGHT_TAG_RE = re.compile(r"<(?:thought|think)>[\s\S]*?</(?:thought|think)>", re.IGNORECASE)
_UNCLOSED_THOUGHT_RE = re.compile(r"<(?:thought|think)>[\s\S]*$", re.IGNORECASE)
_NUMBERED_LINE_RE = re.compile(r"^\s*(?:[-*•]\s*)?(?:\*\*)?(?:\[(\d+)\]|#(\d+)\s*[:\-]?|(\d+)[\.\):\-])(?:\*\*)?\s*(.*)$")
_HEADER_LINE_RE = re.compile(r"^\s*\[(?:Translate|Context|Glossary|Active Terms)\b", re.IGNORECASE)
```
- `is_gemma4_model`: matches `_GEMMA4_RE` and NOT `is_translategemma_model`.
- `detect_gemma4_tier`: returns `"edge"` if `_EDGE_TIER_RE` matches, else `"12b"`.
- `get_gemma4_optimal_chunk_size`: for `"edge"` returns `requested` if `<= 12` else `10`; for `"12b"` returns `requested` if `<= 16` else `14`.

#### B.2.2 Verbatim System & User Prompts
```text
# Edge Tier System Prompt (100% static across batches)
Translate {source_lang} subtitles to concise, natural Modern Standard {target_lang} (الفصحى السلسة).
Rules:
- Match speaker/listener gender (مذكر/مؤنث) accurately.
- NO FEMININE OVER-GENERALIZATION: Use feminine verbs/pronouns ONLY when the speaker or addressee is clearly female; never carry feminine forms over to male speakers in the same scene.
- Translate meaning, never transliterate common nouns; translate every English word.
- Keep each [id] 1-to-1; no ASS tags, notes, or thinking.
Output ONLY lines formatted as:
[id] الترجمة العربية{pinned_block}{custom_inst}

# 12B Tier System Prompt (100% static across batches)
You are a professional subtitle translator ({source_lang} -> Modern Standard {target_lang} / الفصحى السلسة).
Rules:
1. MEANING OVER TRANSLITERATION: Translate nouns, titles, and organizations by meaning (e.g., Titans -> العمالقة); transliterate only personal names.
2. GENDER & VOICE: Strictly preserve masculine/feminine agreement (مذكر/مؤنث) for speakers and addressees.
3. NO FEMININE OVER-GENERALIZATION: Use feminine verbs/pronouns ONLY when the speaker or addressee is clearly female; never carry feminine forms over to male speakers in the same scene.
4. STRICT 1-TO-1 BOUNDARY: Keep each [id] aligned 1-to-1; never merge lines or bleed context.
5. CLEAN ARABIC: Zero leaked English words, no ASS tags, no explanations, no reasoning.
Output ONLY numbered lines in this exact format:
[id] النص العربي{pinned_block}{custom_inst}
```
- `pinned_block`: header `"PINNED CHARACTERS & TERMS (strict gender & naming):"` (`12b`) or `"PINNED:"` (`edge`), populated from `extract_static_glossary(max_pinned=8)`.
- `build_gemma4_user_prompt`: `[Glossary]` (capped at `6` for `edge`, `10` for `12b`) -> `[Context - Read Only]` (last `1` for `edge`, `2` for `12b`, format `- {clean_src[:120]} => {clean_tr[:120]}`) -> `[Translate]` -> `[{id}] {clean_text}`.

### B.3 TranslateGemma Profile (`subnova-studio/backend/app/services/translategemma_profile.py`)

```python
TRANSLATEGEMMA_OPTIMAL_CHUNK_SIZE = 5
_NUMBERED_LINE_RE = re.compile(r"^\s*(?:\[(\d+)\]|#?(\d+)[\.\):\-])\s*(.+?)\s*$")
_TERMS_HEADER_RE = re.compile(r"^\s*\((?:Terms|المصطلحات)\s*:", re.IGNORECASE)
_LANG_CODE_MAP = {
    "english": ("English", "en"), "en": ("English", "en"),
    "arabic": ("Arabic", "ar"), "ar": ("Arabic", "ar"),
    "japanese": ("Japanese", "ja"), "ja": ("Japanese", "ja"),
    "spanish": ("Spanish", "es"), "es": ("Spanish", "es"),
    "french": ("French", "fr"), "fr": ("French", "fr"),
    "german": ("German", "de"), "de": ("German", "de"),
    "korean": ("Korean", "ko"), "ko": ("Korean", "ko"),
    "chinese": ("Chinese", "zh"), "zh": ("Chinese", "zh"),
    "turkish": ("Turkish", "tr"), "tr": ("Turkish", "tr"),
    "italian": ("Italian", "it"), "it": ("Italian", "it"),
    "portuguese": ("Portuguese", "pt"), "pt": ("Portuguese", "pt"),
    "russian": ("Russian", "ru"), "ru": ("Russian", "ru"),
}
```
```text
# Verbatim User-Role Prompt Prefix (build_static_translategemma_prefix)
You are a professional {src_name} ({src_code}) to {tgt_name} ({tgt_code}) translator. Your goal is to accurately convey the meaning and nuances of the original {src_name} text while adhering to {tgt_name} grammar, vocabulary, and cultural sensitivities.
Produce only the {tgt_name} translation, without any additional explanations or commentary. Please translate the following {src_name} text into {tgt_name}:


# Optional Inline Glossary Hint (max_terms=6, skips forbidden)
(Terms: {term}={target} [male|female], ...)

# Numbered Lines
[{id}] {clean_text}
```
- `is_prompt_echo`: returns `true` if lowercased response contains `"you are a professional "`, `"please translate the following "`, or `"translate english subtitles to"`.

### B.4 Work Research & Context Compiler (`work_research_service.py`, `work_context_compiler.py`)

#### B.4.1 Stage A Overview & Terminology Synthesis Prompts
```text
# System Prompt (overview_sys)
You are an expert Arabic audiovisual localization director. Analyze the work dossier and return STRICT JSON ONLY.
Rules:
1. Provide accurate Arabic title, brief Arabic synopsis, and concise Arabic world/tone rules.
2. Extract 6 to 16 recurring terms, titles, creatures, ranks, places, organizations, or catchphrases.
3. MEANING OVER TRANSLITERATION: Translate meaningful nouns by meaning (e.g. Titan -> العملاق, Titans -> العمالقة).
4. Include plural_term and plural_target when applicable, and populate forbidden_alternatives with rejected phonetic transliterations or wrong synonyms (e.g. ['تايتن', 'تايتنز']).

# User Prompt (overview_user)
WORK TITLE: {canonical}
ARABIC WIKI TITLE: {arabic_title}
SYNOPSIS: {synopsis[:1200]}
ARABIC WIKI EXTRACT: {ar_wiki_extract[:1200]}
DIALOGUE EXCERPT:
{dialogue_excerpt}

Return strict JSON:
{
  "arabic_title": "...",
  "synopsis": "...",
  "world_rules": "...",
  "terms": [
    {
      "term": "Titan",
      "target": "العملاق",
      "plural_term": "Titans",
      "plural_target": "العمالقة",
      "category": "term",
      "gender": "male",
      "notes": "ترجمة موحدة دائماً",
      "forbidden_alternatives": ["تايتن", "تايتنز", "تيتان"]
    }
  ]
}
```

#### B.4.2 Stage B Batched Character Synthesis Prompts (6 characters per batch, max 18)
```text
# System Prompt (char_sys)
You are an expert Arabic subtitle localization director building Character Voice Profiles.
STRICT RULES:
1. Output STRICT JSON ONLY: {"characters": [...]}.
2. GENDER PRECISION IS MANDATORY: Set gender to 'male' or 'female' accurately from canonical data/pronouns. Only use 'unknown' if impossible to determine.
3. Arabic Name: Natural Arabic transliteration or canonical Arabic Wikipedia name.
4. speech_style: Concise Arabic description of how this character speaks (tone, tempo, vocabulary).
5. formality: One of formal, royal, casual, slang, archaic, childlike, military, stoic, polite.
6. address_rules: Explicit Arabic rules covering self-reference, how others address them (أنتَ/أنتِ), and 3rd-person (هو/هي).
7. relationships: Key relationships & how they address each other.
8. catchphrases: Signature recurring lines with fixed Arabic translation.

# User Prompt (char_user)
WORK: {canonical} ({arabic_title})
ARABIC WIKI HINT: {ar_wiki_extract[:900]}
CHARACTERS TO PROFILE:
- Name: {source_name} | Aliases: {aliases[:4]} | KnownGender: {gender} | Role: {role}
  Bio: {bio[:500]}

Return strict JSON:
{
  "characters": [
    {
      "source_name": "...",
      "arabic_name": "...",
      "aliases": ["..."],
      "gender": "male",
      "role": "main",
      "personality": "...",
      "speech_style": "...",
      "formality": "casual",
      "address_rules": "...",
      "relationships": [{"target_name": "...", "relation": "...", "address_style": "..."}],
      "catchphrases": [{"source": "...", "target": "..."}]
    }
  ]
}
```

#### B.4.3 Deterministic Phonetic & Context Compiler Rules
- **Phonetic Digraphs:** `("sh","ش"), ("ch","تش"), ("th","ث"), ("ph","ف"), ("kh","خ"), ("oo","و"), ("ee","ي"), ("ea","ي"), ("ou","و"), ("ai","اي"), ("au","او"), ("ck","ك"), ("qu","كو")`.
- **Phonetic Singles:** `a:ا, b:ب, c:ك, d:د, e:ي, f:ف, g:غ, h:ه, i:ي, j:ج, k:ك, l:ل, m:م, n:ن, o:و, p:ب, q:ق, r:ر, s:س, t:ت, u:و, v:ف, w:و, x:كس, y:ي, z:ز`.
- **`generate_forbidden_transliterations`:** Skips terms `< 4` chars or where `SequenceMatcher(phonetic_base, target_without_al) >= 0.58`; otherwise generates `phonetic_base`, `i->ai` variant, plural/singular variants (`+ز`, `+س`), and `plural_term` variants.
- **`compile_work_context`:** Loads `work.characters` (plus standalone `cp:{source}` catchphrase entries) and `work.terms`, then merges `project_glossary` overrides (project `target` wins on term collision while preserving Work persona fields if unset in project). Computes `signature_hash = sha1("\n".join([work.id, work.world_rules, ...entries]))[:12]`.
