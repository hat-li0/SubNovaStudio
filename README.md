# SubNova Studio 2.0

[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
[![GitHub Releases](https://img.shields.io/github/v/release/hat-li0/SubNovaStudio?label=Release)](https://github.com/hat-li0/SubNovaStudio/releases)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20Project-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/hatli0)
[![Creators.sa](https://img.shields.io/badge/Creators.sa-Support%20Project-10B981)](https://creators.sa/hat-li)

A desktop-first, Rust-powered Arabic subtitle translation and production studio built with Tauri v2, Axum, SQLite, and React.

[Arabic Overview / نظرة عامة بالعربية](#نظرة-عامة-بالعربية)

## Key Features (Phases 1–4)

- **Context-Aware Arabic AI Translation**: Supports local providers (`ollama`, `lmstudio`, `llamacpp`, `vllm`) and cloud providers (`openai`, `claude`, `gemini`, `deepseek`, `openrouter`, `custom`) with previous-context Arabic hydration, 6-stage JSON repair, alignment drift detection, and untranslated verification.
- **Series Bible & Character Cards**: Gathers metadata from AniList, Jikan, Wikipedia (EN/AR), TVMaze, and SSRF-guarded custom URLs to maintain character personas, gender/formality address rules, locked glossary terms, and forbidden transliteration checks.
- **Subtitle QC & Auto-Fix**: Full `.srt`, `.ass`, `.ssa`, `.vtt`, `.sbv`, and `.sub` parsing and serialization with CPS/CPL linting, minimum-gap enforcement, time-shift, linear drift sync, framerate conversion, and one-click auto-fix.
- **Local Whisper Speech-to-Subtitle**: Generate draft subtitle cues locally from audio and video tracks directly inside the studio workflow.
- **Waveform & Live ASS Preview**: Interactive audio waveform timeline (`wavesurfer.js`) paired with real-time ASS/SSA rendering (`jassub`) for accurate timing and styling review.
- **Batch Season Pipeline**: Process entire episode folders with automated subtitle track extraction, context-aware translation, verification, and optional MKV/MP4 soft-muxing via FFmpeg.
- **Windows Explorer File Associations**: Double-click `.srt` and `.ass` files in Windows Explorer to open them directly in SubNova Studio (configured in the NSIS installer).

## Windows Installation (NSIS Installer)

1. Download the latest Windows NSIS installer (`.exe`) and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/hat-li0/SubNovaStudio/releases).
2. Verify the installer checksum in PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 .\SubNova-Studio_*.exe | Format-List
Get-Content .\SHA256SUMS.txt
```

3. Confirm the lowercase SHA-256 hash matches the entry in `SHA256SUMS.txt`.
4. Run the installer. It installs per-user (`currentUser`) and registers `.srt` and `.ass` file associations.

## Developer Build Instructions

### Prerequisites

- **Rust** (stable toolchain via `rustup`)
- **Node.js** (18+) and `npm`
- **Tauri v2 system prerequisites** (WebView2 Runtime and C++ Build Tools on Windows)
- **FFmpeg / FFprobe** (optional, required for track extraction, waveform generation, and soft-muxing)

### Build & Verify

Run the full verification suite:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix frontend run typecheck
npm --prefix frontend run build
```

Build the Windows NSIS release package and generate `release-artifacts/SHA256SUMS.txt`:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-release.ps1
```

Available flags for `scripts/build-release.ps1`:

- `-SkipTests`: Skip clippy, tests, typecheck, and standalone frontend build before packaging.
- `-DryRun`: Validate prerequisites and print planned release steps without building.

The script never pushes git tags or publishes releases automatically.

### Workspace Layout

```text
.
├── crates/
│   ├── subnova-core/       # Shared models, config, path guards, DPAPI vault & SSRF validation
│   ├── subnova-db/         # WAL SQLite pool, migrations, BEGIN IMMEDIATE & spawn_blocking helpers
│   ├── subnova-subtitles/  # Subtitle parsers, serializers, ASS tag preservation, QA & timing sync
│   ├── subnova-media/      # FFmpeg/FFprobe track probing, extraction, waveform & soft-muxing
│   ├── subnova-ai/         # Local/cloud LLM adapters, translation queue, batch runner & verifier
│   ├── subnova-research/   # Metadata gathering & Work Bible synthesis
│   └── subnova-server/     # Axum REST + WebSocket server
├── frontend/               # React + TypeScript + Vite UI (EN/AR with dynamic RTL/LTR)
├── scripts/                # Local release automation (build-release.ps1)
├── src-tauri/              # Tauri v2 desktop entrypoint and NSIS bundler config
└── tests/                  # Shared subtitle fixtures
```

## Contributing

Contributions are welcome! Please read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening a pull request.

## Support the Project

If SubNova Studio saves you time in subtitle translation and production, consider supporting development:

- **Ko-fi**: [https://ko-fi.com/hatli0](https://ko-fi.com/hatli0)
- **Creators.sa**: [https://creators.sa/hat-li](https://creators.sa/hat-li)

## License

SubNova Studio is free and open-source software licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [`LICENSE`](LICENSE) for details.

---

## نظرة عامة بالعربية

تطبيق سطح مكتب احترافي لترجمة وإنتاج الترجمات العربية، مبني على لغة رست وخادم محلي مع واجهة ويب حديثة.

### أبرز المزايا (المراحل 1 إلى 4)

- **ترجمة عربية بالذكاء الاصطناعي تراعي السياق**: دعم النماذج المحلية والسحابية مع تمرير سياق الترجمات السابقة للحفاظ على الضمائر والأسلوب واتساق المصطلحات.
- **موسوعة العمل وبطاقات الشخصيات**: جمع معلومات العمل والشخصيات وتحديد قواعد المخاطبة والمصطلحات المقفلة وفحص النقل الحرفي غير المرغوب.
- **فحص الجودة والإصلاح التلقائي**: دعم كامل لصيغ الترجمة الشائعة مع فحص سرعة القراءة وطول السطور وضبط التوقيت والمزامنة والإصلاح السريع.
- **تحويل الكلام إلى ترجمة محليا**: توليد مسودات الترجمة من الصوت والفيديو محليا باستخدام محرك ويسبر.
- **الموجة الصوتية والمعاينة الحية**: شريط زمني تفاعلي للموجة الصوتية مع معاينة مباشرة لتنسيقات الترجمة المتقدمة.
- **معالجة المواسم بالدفعات**: معالجة مجلدات كاملة من الحلقات مع استخراج المسارات والترجمة والتحقق والدمج الاختياري داخل ملفات الفيديو.
- **ارتباط ملفات النظام على ويندوز**: فتح ملفات الترجمة مباشرة بالنقر المزدوج من مستكشف ملفات ويندوز بعد التثبيت.

### التثبيت على ويندوز

يمكن تنزيل مثبت ويندوز الرسمي مع ملف بصمة التحقق من صفحة الإصدارات على غيتهاب:

- [GitHub Releases](https://github.com/hat-li0/SubNovaStudio/releases)

### دعم المشروع

إذا كان المشروع مفيدا لك في أعمال الترجمة والإنتاج، يمكنك دعم استمرار تطويره عبر:

- [Ko-fi](https://ko-fi.com/hatli0)
- [Creators.sa](https://creators.sa/hat-li)

### الترخيص

هذا المشروع برمجيات حرة ومفتوحة المصدر مرخصة بموجب رخصة غنو العمومية الإصدار الثالث أو أحدث:

- `GPL-3.0-or-later`
- [`LICENSE`](LICENSE)
