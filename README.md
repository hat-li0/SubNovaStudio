# SubNova Studio v2.0.0 — Initial Open-Source Release

**SubNova Studio** is a free, open-source (**GNU GPLv3**), local-first desktop subtitle translation and production studio built with **Rust**, **Tauri v2**, and **React + TypeScript** — engineered from the ground up for Arabic RTL/BiDi workflows, anime fansubbing, and high-precision `.ass` / `.srt` editing.

> 🇸🇦 **النسخة العربية من ملاحظات الإصدار متوفرة بالأسفل.**

---

## ✨ Highlights & Key Features

### 🎬 Studio Workstation
- **Live `.ass` Subtitle Preview:** Real-time `libass` WebAssembly rendering (`jassub`) inside the video player with HarfBuzz Arabic shaping and a bundled `Cairo.ttf` font — preview positioning, colors, and override tags without burning video.
- **60 FPS Interactive Audio Waveform:** High-DPI HTML5 Canvas waveform timeline synced to the playhead and subtitle grid, supporting zoom, pan, playhead scrubbing, direct drag-to-adjust cue edges, whole-cue sliding, overlap clamping, and Undo.
- **Optional On-Demand `whisper.cpp` Engine:** Generate subtitles directly from video/audio with one-click verified downloads (fail-closed SHA-256 checksums), automatic GPU acceleration with clean CPU fallback, and cancellation-safe processing. Core installer stays lightweight.

### 🤖 AI Translation & Quality Assurance
- **Local & Cloud AI Support:** Seamless translation workflows using local models (LM Studio, Ollama) or cloud providers with crash-safe progress and session caching.
- **Series Bible & Works Archive Bridge:** Maintain character cards, aliases, world notes, and **Arabic Gender/Pronoun Locks** across entire seasons, with one-click non-destructive sync from your Works Archive.
- **Tag Guardian & Auto-QC:** Protects complex `.ass` override tags during translation, runs automated timing/CPS/formatting checks, and processes multi-episode seasons via the **Batch Season Queue**.

### 🛡️ Native Rust Reliability & Localization
- **Rock-Solid Core:** Built on a strict Zero-Panic Rust backend (201 automated workspace tests), SQLite WAL crash recovery, atomic file writes, and virtualized UI rendering powered by Delta IPC.
- **Full 1:1 English & Arabic UI:** Instant switching between English (`LTR`) and Arabic (`RTL`) with zero layout regressions.
- **Windows Integration:** Native `.srt` and `.ass` file associations (double-click to open directly in SubNova Studio) with full Arabic/Unicode Windows path support.

---

## 📦 Installation (Windows x64)

1. Download the NSIS installer (`.exe`) from the **Assets** section below.
2. *(Optional)* Verify file integrity against `SHA256SUMS.txt` using PowerShell:
   ```powershell
   Get-FileHash .\SubNova-Studio_2.0.0_x64-setup.exe -Algorithm SHA256
   ```
3. Run the installer and launch **SubNova Studio**.

> **Note on External Tools:** `FFmpeg` / `FFprobe` are used for media extraction, muxing, and waveform generation (auto-detected via the onboarding check), while `whisper.cpp` binaries and models can be downloaded optionally inside the app whenever needed.

---

## ⚠️ Windows SmartScreen Notice

Because **SubNova Studio** is a 100% free, independent open-source project without a paid commercial code-signing certificate, Windows Defender SmartScreen may display an *"Unknown publisher"* warning on first launch.

To proceed safely:
1. Click **More info** (معلومات إضافية).
2. Click **Run anyway** (التشغيل على أي حال).

You can verify the exact installer checksum in `SHA256SUMS.txt` or inspect and build the entire source code directly from this repository.

---

## ❤️ Support the Project

SubNova Studio is completely free and open-source under **GNU GPLv3**. If it saves you time or improves your workflow, you can support ongoing development:

- ☕ **Ko-fi:** [https://ko-fi.com/hatli0](https://ko-fi.com/hatli0)
- 🇸🇦 **Creators.sa:** [https://creators.sa/hat-li](https://creators.sa/hat-li)
- ⭐ **Star this repository** on GitHub to help more translators discover it!

---
---

# 🚀 إصدار SubNova Studio v2.0.0 — الإطلاق الأول مفتوح المصدر

**SubNova Studio** هو استوديو سطح مكتب مجاني ومفتوح المصدر بالكامل (برخصة **GNU GPLv3**) لتحرير وترجمة ملفات الترجمة، مبني بـ **Rust** و **Tauri v2** و **React + TypeScript** — صُمّم خصيصاً لتجربة عربية احترافية (RTL/BiDi) ولمترجمي الأنمي والأعمال المرئية بدقة عالية لملفات `.ass` و `.srt`.

## ✨ أبرز الميزات

### 🎬 محطة عمل متكاملة للفيديو والصوت
- **معاينة حية لوسوم `.ass`:** تشغيل محرك `libass` عبر WebAssembly داخل مشغّل الفيديو مع دعم تشكيل وربط الحروف العربية بخط `Cairo.ttf` مدمج — شاهد المواضع والألوان والوسوم مباشرة أثناء التعديل.
- **موجة صوتية تفاعلية (60 FPS Canvas Waveform):** خط زمني ناعم ومتزامن مع الفيديو وجدول الترجمة لتكبير وتصغير الموجة، وسحب أطراف السطور لتعديل التوقيت مباشرة مع منع التداخل ودعم التراجع (`Undo`).
- **تفريغ صوتي اختياري عبر `whisper.cpp`:** حوّل الصوت إلى ترجمة بتحميل اختياري وموثّق ببصمة `SHA-256` من داخل التطبيق (مع تفعيل تلقائي لكرت الشاشة GPU والتراجع السلس للمعالج CPU) لإبقاء حجم المثبّت الأساسي خفيفاً.

### 🤖 ترجمة ذكية وضبط جودة احترافي
- **ذكاء اصطناعي محلي وسحابي:** يدعم النماذج المحلية عبر **LM Studio** و **Ollama** بالإضافة للمزودين السحابيين مع حفظ تلقائي للتقدم.
- **دليل السلسلة (Series Bible) وأرشيف الأعمال:** حفظ أسماء الشخصيات والألقاب وقواعد العالم و**قفل الجنس والضمائر العربية** مع مزامنة غير تدميرية بضغطة زر بين الأرشيف ودليل السلسلة.
- **حارس الوسوم والفحص التلقائي (Tag Guardian & Auto-QC):** يحافظ على وسوم `.ass` المعقدة من التلف أثناء الترجمة، ويفحص التوقيت وسرعة القراءة تلقائياً، مع **طابور المواسم** لترجمة عدة حلقات دفعة واحدة.

### 🛡️ موثوقية عالية وواجهة عربية وإنجليزية كاملة
- **نواة Rust عالية الاعتمادية:** سياسة صارمة ضد الانهيارات (Zero-Panic مع 201 اختبار آلي)، واستعادة تلقائية بعد الأعطال عبر SQLite WAL، وكتابة ذرّية آمنة للملفات.
- **دعم ثنائي اللغة 100%:** تبديل فوري بين العربية والإنجليزية مع قلب الاتجاه (`RTL` / `LTR`) تلقائياً.
- **تكامل مع ويندوز:** ربط امتدادات `.srt` و `.ass` لفتح الملفات مباشرة بالنقر المزدوج مع دعم كامل للمسارات وأسماء الملفات العربية.

---

## 📦 طريقة التثبيت (Windows x64)

1. حمّل ملف المثبّت (`.exe`) من قسم **Assets** أسفل هذه الصفحة.
2. *(اختياري)* تحقّق من سلامة الملف عبر `SHA256SUMS.txt` في PowerShell:
   ```powershell
   Get-FileHash .\SubNova-Studio_2.0.0_x64-setup.exe -Algorithm SHA256
   ```
3. شغّل المثبّت وابدأ العمل مباشرة.

---

## ⚠️ ملاحظة حول تحذير Windows SmartScreen

بما أن **SubNova Studio** مشروع مجاني ومفتوح المصدر بالكامل ولا يحمل حالياً شهادة توقيع رقمي مدفوعة، قد يُظهر نظام ويندوز شاشة تحذير زرقاء (*Windows protected your PC*) عند أول تشغيل.

للتثبيت بأمان:
1. اضغط على **More info** (معلومات إضافية).
2. اضغط على **Run anyway** (التشغيل على أي حال).

يمكنك مطابقة بصمة الملف مع `SHA256SUMS.txt` أو مراجعة الكود المصدري وبناء التطبيق بنفسك مباشرة من هذا المستودع.

---

## ❤️ دعم استمرار المشروع

البرنامج مجاني ومفتوح المصدر للجميع تحت رخصة **GNU GPLv3**. إذا أفادك المشروع أو وفّر عليك وقتك، يمكنك دعم تطويره المستمر عبر:

- ☕ **Ko-fi:** [https://ko-fi.com/hatli0](https://ko-fi.com/hatli0)
- 🇸🇦 **Creators.sa:** [https://creators.sa/hat-li](https://creators.sa/hat-li)
- ⭐ **ضع نجمة (Star)** للمستودع على GitHub لمساعدة المترجمين الآخرين في الوصول إليه!
- [`LICENSE`](LICENSE)
