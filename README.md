# SubNova Studio v2.1.0

**SubNova Studio** is a free, open-source (**GNU GPLv3**), local-first desktop subtitle translation and production studio built with **Rust**, **Tauri v2**, and **React + TypeScript** — engineered from the ground up for Arabic RTL/BiDi workflows, anime fansubbing, and high-precision `.ass` / `.srt` editing.

> 🇸🇦 **النسخة العربية متوفرة بالأسفل.**

---

## ✨ Highlights & Key Features

### 🎬 Studio Workstation & Typesetting
- **Live `.ass` Preview & Interactive Typesetting Canvas:** Real-time `libass` WebAssembly rendering (`jassub`) with HarfBuzz Arabic shaping and a bundled local `Cairo.ttf` font, paired with an interactive visual `.ass` typesetting canvas overlay (`AssCanvasOverlay`) for direct on-video positioning.
- **60 FPS Waveform, Scene Cut Detection & Snap-to-Scene:** High-DPI Canvas waveform timeline synced to the playhead with drag-to-adjust edges, overlap clamping, Undo, automatic scene cut detection, and subtitle snap-to-scene alignment.
- **Built-in Rust Audio Auto-Sync:** Native FFT/RMS envelope alignment to synchronize drifting subtitles against reference audio directly in Rust.
- **GPU Hardsub Export & ASS Font Subsetting:** Hardware-accelerated burn-in (`h264_nvenc`, `h264_amf`, `h264_qsv`) with automatic `libx264` fallback and embedded `.ass` font subsetting.
- **Shorts/Reels Karaoke & Vocal Isolation:** On-demand `whisper.cpp` transcription with SHA-256 verified downloads, word-level ASS karaoke export for vertical Shorts/Reels, and vocal isolation for cleaner speech detection.

### 🤖 AI Translation, Context & Quality Assurance
- **Local & Cloud AI with Bounded Visual Context:** Seamless translation via local models (LM Studio, Ollama) or cloud providers with crash-safe progress, session caching, and bounded VLM visual context frame extraction.
- **Series Bible, Speaker Diarization & `.subnova-pack`:** Character cards, aliases, world notes, and Arabic Gender/Pronoun Locks, speaker diarization mapped to Series Bible character cards, non-destructive Works Archive sync, and portable SHA-256 verified `.subnova-pack` bundles.
- **Arabic Typography, Tag Guardian & Keyboard-First QA:** Arabic orphan-safe line breaking, Smart BiDi handling, `.ass` override tag protection, automated timing/CPS/formatting checks, Keyboard-First QA review mode, and the Batch Season Queue.
- **OpenSubtitles Hash Fetcher:** Built-in 64-bit OpenSubtitles hash subtitle fetcher to locate matching subtitle releases quickly.

### ⚡ v2.1.0 Startup, Reliability & Localization
- **Startup Latency & Offline Font Overhaul:** Faster boot with the `GET /api/ready` readiness endpoint, hardware-accelerated WebView2 defaults with RTSS auto-protection, lazy-loaded modals and `AssCanvasOverlay`, and a bundled local `Cairo.ttf` with zero render-blocking Google Fonts.
- **Native Rust Reliability:** Built on a strict Zero-Panic Rust backend with 279 automated workspace tests, SQLite WAL crash recovery, atomic file writes, and virtualized UI rendering powered by Delta IPC.
- **Full 1:1 English & Arabic UI:** Instant switching between English (`LTR`) and Arabic (`RTL`) with zero layout regressions.
- **Windows Integration:** Native `.srt` and `.ass` file associations (double-click to open directly in SubNova Studio) with full Arabic/Unicode Windows path support.

---

## 📦 Installation (Windows x64)

1. Download the NSIS installer (`.exe`) from the **Assets** section below.
2. *(Optional)* Verify file integrity against `SHA256SUMS.txt` using PowerShell:
   ```powershell
   Get-FileHash .\SubNova-Studio_2.1.0_x64-setup.exe -Algorithm SHA256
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

# 🚀 إصدار جديد من استوديو الترجمة

```text
SubNova Studio v2.1.0
```

هو استوديو سطح مكتب مجاني ومفتوح المصدر بالكامل لتحرير وترجمة ملفات الترجمة، ومبني لتقديم تجربة عربية احترافية متكاملة لمترجمي الأنمي والأعمال المرئية بدقة عالية.

التقنيات والترخيص:
```text
Rust | Tauri v2 | React + TypeScript | GNU GPLv3 | .ass / .srt | RTL / BiDi
```

## ✨ أبرز الميزات

### 🎬 محطة عمل متكاملة للفيديو والصوت والتنضيد
- **معاينة حية ولوحة تنضيد بصرية تفاعلية:** تشغيل محرك العرض المباشر داخل مشغل الفيديو مع تشكيل عربي متكامل وخط محلي مدمج، بالإضافة إلى لوحة تفاعلية على الفيديو لتحريك وضبط مواضع النصوص مباشرة.
  ```text
  libass (jassub) | HarfBuzz | Cairo.ttf | AssCanvasOverlay
  ```
- **موجة صوتية تفاعلية وكشف المشاهد:** خط زمني ناعم ومتزامن مع الفيديو وجدول الترجمة مع كشف تلقائي لقطع المشاهد ومحاذاة السطور مع بداية ونهاية المشاهد ومنع التداخل ودعم التراجع.
  ```text
  60 FPS Canvas Waveform | Scene Cut Detection | Snap-to-Scene | Undo
  ```
- **مزامنة صوتية تلقائية مدمجة:** محاذاة تلقائية للترجمة مع المسار الصوتي مباشرة عبر تحليل الغلاف الطيفي والطاقة الصوتية داخل النواة الأصلية.
  ```text
  Rust Audio Auto-Sync (FFT / RMS envelope alignment)
  ```
- **تصدير مدمج بمسرع كرت الشاشة وتقليص الخطوط:** دمج الترجمة في الفيديو باستخدام تسريع العتاد مع تراجع تلقائي للمعالج المركزي وتقليص الخطوط المدمجة لتقليل الحجم.
  ```text
  h264_nvenc | h264_amf | h264_qsv | libx264 fallback | ASS font subsetting
  ```
- **كاريوكي المقاطع القصيرة وعزل الصوت:** تفريغ صوتي اختياري وموثق ببصمة تحقق من داخل التطبيق مع تصدير كاريوكي على مستوى الكلمة للمقاطع العمودية وعزل الغناء والموسيقى لرفع دقة الكلام.
  ```text
  whisper.cpp | SHA-256 | Shorts/Reels ASS karaoke | Vocal isolation
  ```

### 🤖 ترجمة ذكية وسياق بصري وضبط جودة
- **ذكاء اصطناعي محلي وسحابي مع سياق بصري محدود:** دعم النماذج المحلية والمزودين السحابيين مع حفظ تلقائي للتقدم واستخراج إطارات محدودة للسياق البصري عند الحاجة.
  ```text
  LM Studio | Ollama | Bounded VLM frame extraction
  ```
- **دليل السلسلة وتمييز المتحدثين والحزم المحمولة:** حفظ بطاقات الشخصيات والألقاب وقواعد العالم وقفل الجنس والضمائر العربية، وربط المتحدثين تلقائياً ببطاقات الشخصيات، وتصدير واستيراد حزم محمولة موثقة ببصمة تحقق.
  ```text
  Series Bible | Speaker diarization | Works Archive | .subnova-pack (SHA-256)
  ```
- **تحسينات النص العربي والمراجعة السريعة بلوحة المفاتيح:** تقسيم أسطر يحمي من الأسطر اليتيمة العربية ومعالجة ذكية للنص ثنائي الاتجاه، وحماية وسوم التنسيق، ووضع مراجعة سريع بلوحة المفاتيح، وطابور ترجمة المواسم.
  ```text
  Arabic orphan-safe line breaking | Smart BiDi | Tag Guardian | Auto-QC | Keyboard-First QA
  ```
- **جلب الترجمات بالبصمة:** أداة مدمجة للبحث عن الترجمات المتطابقة وجلبها باستخدام بصمة الملف الرقمية.
  ```text
  OpenSubtitles 64-bit hash subtitle fetcher
  ```

### ⚡ تحسينات الإقلاع والموثوقية واللغة في هذا الإصدار
- **إقلاع أسرع وخطوط محلية دون اتصال:** نقطة جاهزية جديدة للإقلاع السريع، وتفعيل تسريع العتاد افتراضياً مع حماية تلقائية من التعارضات الرسومية، وتحميل كسول للنوافذ المنبثقة ولوحة التنضيد، وخط محلي مدمج بالكامل دون أي خطوط خارجية تعطل العرض.
  ```text
  GET /api/ready | WebView2 hardware acceleration | RTSS auto-protection | Lazy-loaded modals & AssCanvasOverlay | Local Cairo.ttf (no Google Fonts)
  ```
- **اعتمادية عالية للنواة الأصلية:** سياسة صارمة ضد الانهيارات مع 279 اختبارا آليا على مستوى مساحة العمل، واستعادة تلقائية بعد الأعطال، وكتابة ذرية آمنة للملفات، وتحديثات واجهة فورية موفرة للموارد.
  ```text
  Zero-Panic Rust | SQLite WAL | Atomic writes | Delta IPC
  ```
- **واجهة ثنائية اللغة وتكامل مع النظام:** تبديل فوري بين العربية والإنجليزية مع قلب الاتجاه تلقائياً، وربط ملفات الترجمة للفتح المباشر بالنقر المزدوج مع دعم كامل للمسارات العربية.
  ```text
  RTL / LTR | .srt | .ass | Unicode Windows paths
  ```

---

## 📦 طريقة التثبيت على ويندوز

1. حمل ملف المثبت من قسم الملفات أسفل هذه الصفحة.
2. اختيارياً، تحقق من سلامة الملف ومطابقته مع ملف البصمات عبر الطرفية التالية:
   ```powershell
   Get-FileHash .\SubNova-Studio_2.1.0_x64-setup.exe -Algorithm SHA256
   ```
3. شغل المثبت وابدأ العمل مباشرة.

الأدوات الخارجية:
```text
FFmpeg / FFprobe | whisper.cpp (optional in-app download) | SHA256SUMS.txt
```

---

## ⚠️ ملاحظة حول تحذير النظام عند التشغيل الأول

بما أن هذا المشروع مجاني ومفتوح المصدر بالكامل ولا يحمل حالياً شهادة توقيع رقمي مدفوعة، قد يظهر نظام التشغيل شاشة تحذير عند أول تشغيل.

للتثبيت بأمان:
1. اضغط على خيار عرض معلومات إضافية.
   ```text
   More info
   ```
2. اضغط على خيار التشغيل على أي حال.
   ```text
   Run anyway
   ```

يمكنك مطابقة بصمة الملف مع ملف البصمات المرفق أو مراجعة الكود المصدري وبناء التطبيق بنفسك مباشرة من هذا المستودع.
```text
SHA256SUMS.txt
```

---

## ❤️ دعم استمرار المشروع

البرنامج مجاني ومفتوح المصدر للجميع. إذا أفادك المشروع أو وفر عليك وقتك، يمكنك دعم تطويره المستمر عبر الروابط التالية أو وضع نجمة للمستودع لمساعدة المترجمين الآخرين في الوصول إليه:

- ☕ [Ko-fi](https://ko-fi.com/hatli0)
- 🇸🇦 [Creators.sa](https://creators.sa/hat-li)
- ⭐ ضع نجمة للمستودع على المنصة لمساعدة المترجمين الآخرين في الوصول إليه.
- [`LICENSE`](LICENSE)
