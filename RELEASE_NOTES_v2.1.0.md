# SubNova Studio v2.1.0 — Production Studio, Instant Startup & Security Hardening

A major feature, performance, and security update for **SubNova Studio**. v2.1.0 delivers Wave 1–4 production tools (Arabic orphan-safe line breaking, scene-cut snapping, Rust audio auto-sync, GPU hardsub encoding, OpenSubtitles hash fetching, VLM visual context frames, Shorts/Reels karaoke export, speaker diarization, and an interactive ASS typesetting canvas), slashes startup latency and eager bundle size, and closes Phase 1/2 security hardening findings.

> النسخة العربية من ملاحظات الإصدار متوفرة بالأسفل.

---

## Key Features (Waves 1–4)

- **Arabic Orphan-Safe Line Breaking & Smart BiDi**: Cleaner Arabic line wraps without dangling single-word orphans and improved bidirectional punctuation handling.
- **Scene Cut Detection & Snap-to-Scene**: Detects shot boundaries and snaps subtitle cues to nearby cuts automatically.
- **Portable `.subnova-pack` Bundles**: Export and import Series Bible and work data in SHA-256 verified bundles.
- **Keyboard-First QA Review Mode**: Faster keyboard-driven quality inspection and cue fixing.
- **Built-in Rust Audio Auto-Sync**: FFT/RMS envelope alignment to synchronize drifted subtitles without external scripts.
- **GPU Hardsub Encoding & ASS Font Subsetting**: Automatic encoder detection (`h264_nvenc`, `h264_amf`, `h264_qsv`) with automatic `libx264` fallback and leaner font subsets during export.
- **OpenSubtitles 64-bit Hash Fetcher**: Search and download matching reference subtitles directly from inside the studio.
- **Bounded VLM Visual Context Frames**: Extract bounded video preview frames to assist translation and visual verification.
- **Whisper Word-Level Shorts/Reels Karaoke Export**: Export word-timed vertical `.ass` karaoke subtitles with optional vocal isolation.
- **Speaker Diarization & Series Bible Mapping**: Optional ONNX speaker diarization mapped directly to Series Bible character cards, with graceful fallback when models are absent.
- **Interactive Visual ASS Typesetting Canvas**: Drag, position, scale, and fade ASS override tags directly on the live video canvas.

## Startup Performance Gains (Measured)

| Metric | Before (v2.0.x) | After (v2.1.0) | Delta |
| :--- | :--- | :--- | :--- |
| Backend readiness gate | ~600+ ms (`/api/health` blocked by Ollama timeout) | **< 5 ms** (`/api/ready`) | Eliminates startup stall |
| Eager JS bundle (raw / gzip) | 953.24 KB / 243.33 KB | **673.48 KB / 184.62 KB** | **-279.76 KB / -58.71 KB** |
| Total eager JS + CSS (raw / gzip) | 1,005.40 KB / 253.19 KB | **727.12 KB / 194.71 KB** | **-278.28 KB / -58.48 KB** |
| External Google Fonts requests | Render-blocking stylesheet | **0 (local `Cairo.ttf`)** | Offline-ready first paint |
| Lazy modal chunks + overlay | Eagerly preloaded on boot | **15 lazy modal chunks + lazy `AssCanvasOverlay`** | Loaded only when opened |

Additional boot improvements: hardware-accelerated WebView2 defaults (with automatic `RTSS.exe` GPU-disable safety), instant dark studio boot shell during session bootstrap, and an early-return `init_schema()` fast-path for migrated v3 SQLite databases.

## Security Hardening Summary

- **M1 (DB Migration Integrity)**: Fixed premature `user_version` bump to v3 inside `apply_v2_series_bible`; v3 is now recorded only after `apply_v3_multimodal` completes, with regression test coverage.
- **M2 (Subtitle Download Validation)**: Rejected UNC network paths and enforced a strict subtitle extension allowlist (`.srt`, `.ass`, `.ssa`, `.vtt`, `.sub`; extensionless defaults to `.srt`) before atomic write.
- **M3 (Media Path Hardening & Error Redaction)**: Enforced allowed media extensions, path canonicalization, and generic 400 errors (no raw path leakage) on `preview_video_frame` and `diarize_project`.
- **M4 (Whisper Subprocess Timeouts)**: Added explicit timeouts with process-tree termination on timeout (300 s FFmpeg audio extraction, 3,600 s `whisper-cli` / CPU fallback).
- **L1 (Tighter Tauri CSP)**: Removed `https://fonts.googleapis.com` and `https://fonts.gstatic.com` from `style-src` and `font-src`.
- **L2 (Trusted-Host Scoping)**: Gated `"testserver"` and `"test"` host entries behind `#[cfg(test)]` in release builds.

## Upgrade Notes

- **Automatic SQLite WAL v2 -> v3 Migration**: Existing databases migrate automatically on launch with a timestamped pre-migration backup (`*.sqlite3.bak`, retaining the latest 5 backups).
- **Optional ONNX Models**: Speaker diarization and vocal isolation look for optional model directories under `data/models/*`. When absent, both features fall back gracefully without affecting core studio workflows.
- **OpenSubtitles API Key**: Configure your OpenSubtitles API key in Settings (stored via `SecretVault`) or via the `OPENSUBTITLES_API_KEY` environment variable.
- **GPU Hardsub Encoder Detection**: Hardsub export automatically probes `h264_nvenc`, `h264_amf`, and `h264_qsv`, and automatically falls back to `libx264` if no supported hardware encoder is available.

---
---

# إصدار SubNova Studio v2.1.0 — استوديو الإنتاج المتكامل، إقلاع فوري وتحصين أمني

تحديث رئيسي يضيف ميزات الموجات من الأولى حتى الرابعة، ويقلص زمن الإقلاع وحجم الحزم الأولية بشكل ملحوظ، ويعالج نقاط التحصين الأمني للمرحلتين الأولى والثانية.

## أبرز الميزات الجديدة

- تقسيم الأسطر العربية بدون كلمات يتيمة وتحسين معالجة الاتجاه الثنائي للنص العربي.
- كشف انتقالات المشاهد ومحاذاة توقيت الترجمة تلقائياً مع حدود المشاهد.
- حزم قابلة للنقل لدليل السلسلة والأعمال مع تحقق بصمة التجزئة.
- وضع مراجعة الجودة السريع المعتمد على اختصارات لوحة المفاتيح.
- مزامنة صوتية تلقائية مدمجة داخل نواة راست عبر مطابقة الغلاف الصوتي.
- كشف تلقائي لترميز كرت الشاشة لحرق الترجمة مع تراجع تلقائي للترميز البرمجي وتقليص حجم الخطوط المضمنة.
- جلب ملفات الترجمة المرجعية ببصمة الفيديو عبر خدمة الترجمات المفتوحة.
- استخراج إطارات معاينة محدودة لتزويد نماذج الذكاء الاصطناعي بسياق بصري.
- تصدير ترجمات كاريوكي عمودية بمستوى الكلمة للمقاطع القصيرة مع دعم عزل الصوت الاختياري.
- فصل المتحدثين الاختياري وربطهم ببطاقات شخصيات دليل السلسلة مع تراجع سلس عند غياب النماذج.
- طبقة لوحة بصرية تفاعلية لتحريك وتعديل وسوم التنسيق المتقدم مباشرة فوق الفيديو.

## تحسينات سرعة الإقلاع المقاسة

| المؤشر | قبل التحديث | بعد التحديث | التحسن |
| :--- | :--- | :--- | :--- |
| فحص جاهزية الخلفية | أكثر من 600 مللي ثانية | أقل من 5 مللي ثانية | إزالة تعليق الإقلاع |
| حجم حزمة جافاسكربت الأولية | 953.24 KB خام / 243.33 KB مضغوط | 673.48 KB خام / 184.62 KB مضغوط | توفير 279.76 KB خام / 58.71 KB مضغوط |
| إجمالي الحزم الأولية مع الأنماط | 1,005.40 KB خام / 253.19 KB مضغوط | 727.12 KB خام / 194.71 KB مضغوط | توفير 278.28 KB خام / 58.48 KB مضغوط |
| طلبات الخطوط الخارجية | كانت تعيق الرسم الأولي | صفر طلبات خارجية | إقلاع كامل بدون إنترنت |
| النوافذ والطبقة البصرية | تحميل فوري عند البدء | 15 حزمة كسولة وطبقة بصرية كسولة | تحميل عند الفتح فقط |

```text
GET /api/ready (< 5 ms) vs /api/health (~600+ ms)
Local font: /fonts/Cairo.ttf (font-display: swap)
Lazy overlay: AssCanvasOverlay
```

تشمل التحسينات أيضاً تفعيل تسريع الرسوميات افتراضياً مع حماية تلقائية عند تشغيل برامج القياس المتداخلة، وعرض هيكل إقلاع داكن فوري أثناء تهيئة الجلسة، وتجاوز فحوص المخطط المكررة لقاعدة البيانات المحدثة.

## ملخص التحصين الأمني

- تصحيح ترقية رقم نسخة قاعدة البيانات بحيث لا يُسجل الإصدار الثالث إلا بعد اكتمال إنشاء الأعمدة الجديدة.
- منع مسارات الشبكة وتقييد امتدادات ملفات الترجمة المسموح بحفظها عند التنزيل المرجعي.
- فرض التحقق من امتدادات الوسائط وتطبيع المسارات وإزالة المسارات الكاملة من رسائل الأخطاء.
- إضافة مهلات زمنية صريحة مع إنهاء شجرة العمليات عند انتهاء المهلة أثناء معالجة الصوت والتفريغ.
- تشديد سياسة أمان المحتوى بإزالة مصادر الخطوط الخارجية بعد الانتقال للخط المحلي.
- حصر أسماء نطاقات الاختبار في بيئة الاختبارات فقط ومنعها في نسخ الإصدار.

```text
Security fixes: M1, M2, M3, M4, L1, L2
Allowed subtitle extensions: .srt, .ass, .ssa, .vtt, .sub
Whisper timeouts: 300s (FFmpeg), 3600s (whisper-cli)
```

## ملاحظات الترقية

- تتم ترقية قاعدة البيانات تلقائياً عند التشغيل مع إنشاء نسخة احتياطية مؤقتة مسبقة والاحتفاظ بآخر خمس نسخ:

```text
SQLite WAL: v2 -> v3
Pre-migration backup: *.sqlite3.bak (retains latest 5)
```

- يبحث فصل المتحدثين وعزل الصوت عن مجلدات النماذج الاختيارية في المسار أدناه، ويتراجعان بسلاسة عند عدم وجودها:

```text
data/models/*
```

- يمكن ضبط مفتاح خدمة الترجمات المفتوحة عبر إعدادات التطبيق أو متغير البيئة التالي:

```text
Settings / SecretVault
OPENSUBTITLES_API_KEY
```

- يتم كشف مرمّزات كرت الشاشة تلقائياً لحرق الترجمة مع التراجع التلقائي إلى المرمّز البرمجي عند الحاجة:

```text
GPU encoders: h264_nvenc, h264_amf, h264_qsv
Fallback: libx264
```
