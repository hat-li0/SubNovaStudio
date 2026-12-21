use crate::config::AppConfig;
use crate::fs_atomic::atomic_write_bytes;
use crate::models::{
    now_unix_secs, GpuInfo, HardwareProfile, RecommendedSetupMode, SupportBundleReport,
};
use crate::static_regex;
use regex::{Captures, Regex};
use std::collections::VecDeque;
use std::io::{Cursor, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub const MAX_LOG_ENTRIES: usize = 1_000;
pub const MAX_LOG_BYTES: usize = 512 * 1024;
const GPU_PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);
const REDACTED_MARKER: &str = "[REDACTED]";

/// Bounded in-memory ring buffer for recent tracing log lines.
#[derive(Debug)]
pub struct LogRingBuffer {
    entries: VecDeque<String>,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl LogRingBuffer {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            total_bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    pub fn push(&mut self, line: &str) {
        if self.max_entries == 0 || self.max_bytes == 0 {
            return;
        }
        let cleaned = line.trim_end_matches(['\r', '\n']);
        if cleaned.is_empty() {
            return;
        }

        let entry = truncate_utf8_bytes(cleaned, self.max_bytes).to_string();
        let entry_len = entry.len();

        while self.entries.len() >= self.max_entries
            || self.total_bytes.saturating_add(entry_len) > self.max_bytes
        {
            if let Some(oldest) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(oldest.len());
            } else {
                break;
            }
        }

        self.total_bytes = self.total_bytes.saturating_add(entry_len);
        self.entries.push_back(entry);
    }

    pub fn snapshot(&self) -> Vec<String> {
        self.entries.iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

fn truncate_utf8_bytes(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    &input[..end]
}

fn global_log_buffer() -> &'static Mutex<LogRingBuffer> {
    static BUFFER: OnceLock<Mutex<LogRingBuffer>> = OnceLock::new();
    BUFFER.get_or_init(|| Mutex::new(LogRingBuffer::new(MAX_LOG_ENTRIES, MAX_LOG_BYTES)))
}

/// Pushes a single log line into the global bounded ring buffer.
pub fn push_log_line(line: &str) {
    let mut guard = global_log_buffer()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.push(line);
}

/// Returns a snapshot of recent log lines stored in the global ring buffer.
pub fn snapshot_recent_logs() -> Vec<String> {
    let guard = global_log_buffer()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.snapshot()
}

fn auth_bearer_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)Authorization:\s*Bearer\s+\S+")
}

fn subnova_token_header_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)X-SubNova-Token:\s*\S+")
}

fn cookie_header_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)(Set-)?Cookie:\s*[^\r\n]+")
}

fn query_token_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)([?&]token=)[^&\s\x22']+")
}

fn key_value_secret_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r#"(?i)("?(?:api[_-]?key|access[_-]?token|secret)"?\s*[:=]\s*"?)([^"\s,&}]+)"#,
    )
}

fn known_key_prefix_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?:sk-[A-Za-z0-9_\-]{8,}|AIza[A-Za-z0-9_\-]{12,}|gsk_[A-Za-z0-9_\-]{8,}|xai-[A-Za-z0-9_\-]{8,})",
    )
}

/// Scrubs known vault secrets and common credential/token/cookie patterns from `input`.
/// Returns `(scrubbed_text, redactions_applied)`.
pub fn scrub_secrets(input: &str, extra_secrets: &[String]) -> (String, usize) {
    let mut out = input.to_string();
    let mut redactions: usize = 0;

    // Exact vault secret matches first (longest first to avoid partial leftovers).
    let mut secrets: Vec<&str> = extra_secrets
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    secrets.dedup();

    for secret in secrets {
        let count = out.matches(secret).count();
        if count > 0 {
            out = out.replace(secret, REDACTED_MARKER);
            redactions = redactions.saturating_add(count);
        }
    }

    if let Some(re) = auth_bearer_regex() {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let full = caps.get(0).map(|m| m.as_str()).unwrap_or_default();
                if full.ends_with(REDACTED_MARKER) {
                    full.to_string()
                } else {
                    redactions = redactions.saturating_add(1);
                    format!("Authorization: Bearer {REDACTED_MARKER}")
                }
            })
            .into_owned();
    }

    if let Some(re) = subnova_token_header_regex() {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let full = caps.get(0).map(|m| m.as_str()).unwrap_or_default();
                if full.ends_with(REDACTED_MARKER) {
                    full.to_string()
                } else {
                    redactions = redactions.saturating_add(1);
                    format!("X-SubNova-Token: {REDACTED_MARKER}")
                }
            })
            .into_owned();
    }

    if let Some(re) = cookie_header_regex() {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let full = caps.get(0).map(|m| m.as_str()).unwrap_or_default();
                if full.ends_with(REDACTED_MARKER) {
                    full.to_string()
                } else {
                    redactions = redactions.saturating_add(1);
                    let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
                    format!("{prefix}Cookie: {REDACTED_MARKER}")
                }
            })
            .into_owned();
    }

    if let Some(re) = query_token_regex() {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let full = caps.get(0).map(|m| m.as_str()).unwrap_or_default();
                let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
                if full.ends_with(REDACTED_MARKER) {
                    full.to_string()
                } else {
                    redactions = redactions.saturating_add(1);
                    format!("{prefix}{REDACTED_MARKER}")
                }
            })
            .into_owned();
    }

    if let Some(re) = key_value_secret_regex() {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
                let value = caps.get(2).map(|m| m.as_str()).unwrap_or_default();
                if value == REDACTED_MARKER {
                    caps.get(0)
                        .map(|m| m.as_str())
                        .unwrap_or_default()
                        .to_string()
                } else {
                    redactions = redactions.saturating_add(1);
                    format!("{prefix}{REDACTED_MARKER}")
                }
            })
            .into_owned();
    }

    if let Some(re) = known_key_prefix_regex() {
        let count = re.find_iter(&out).count();
        if count > 0 {
            out = re.replace_all(&out, REDACTED_MARKER).into_owned();
            redactions = redactions.saturating_add(count);
        }
    }

    (out, redactions)
}

#[cfg(target_os = "windows")]
fn probe_ram_mb() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        dwMemoryLoad: 0,
        ullTotalPhys: 0,
        ullAvailPhys: 0,
        ullTotalPageFile: 0,
        ullAvailPageFile: 0,
        ullTotalVirtual: 0,
        ullAvailVirtual: 0,
        ullAvailExtendedVirtual: 0,
    };

    // SAFETY: status is properly initialized with its exact byte size.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return (0, 0);
    }
    const BYTES_PER_MB: u64 = 1024 * 1024;
    (
        status.ullTotalPhys / BYTES_PER_MB,
        status.ullAvailPhys / BYTES_PER_MB,
    )
}

#[cfg(not(target_os = "windows"))]
fn probe_ram_mb() -> (u64, u64) {
    (0, 0)
}

/// Parses JSON output from the Windows GPU probe (64-bit `VramBytes` from
/// `HardwareInformation.qwMemorySize`, falling back to `AdapterRAM`).
pub fn parse_gpu_cim_json(raw: &str) -> Vec<GpuInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return Vec::new();
    };
    let items: Vec<&serde_json::Value> = match &val {
        serde_json::Value::Array(arr) => arr.iter().collect(),
        serde_json::Value::Object(_) => vec![&val],
        _ => return Vec::new(),
    };

    let mut gpus = Vec::new();
    for item in items {
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let Some(name) = name else {
            continue;
        };
        let vram_bytes = item
            .get("VramBytes")
            .and_then(|v| v.as_u64())
            .filter(|&b| b > 0)
            .or_else(|| {
                item.get("AdapterRAM")
                    .and_then(|v| v.as_u64())
                    .filter(|&b| b > 0)
            });
        let vram_mb = vram_bytes.map(|bytes| bytes / (1024 * 1024));
        gpus.push(GpuInfo { name, vram_mb });
    }
    gpus
}

#[cfg(target_os = "windows")]
fn probe_gpus() -> Vec<GpuInfo> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Read 64-bit HardwareInformation.qwMemorySize from the display adapter class
    // registry keys so >4 GB GPUs are not truncated by 32-bit AdapterRAM, then
    // fall back to Win32_VideoController.AdapterRAM.
    const PS_GPU_SCRIPT: &str = r#"$reg = @{}; Get-ItemProperty -Path 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' -ErrorAction SilentlyContinue | ForEach-Object { $n = $_.DriverDesc; $q = $_.'HardwareInformation.qwMemorySize'; if ($n -and $q) { $reg[$n.Trim()] = [uint64]$q } }; Get-CimInstance Win32_VideoController | ForEach-Object { $n = $_.Name; $v = if ($n -and $reg.ContainsKey($n.Trim())) { $reg[$n.Trim()] } else { [uint64]$_.AdapterRAM }; [pscustomobject]@{ Name = $n; VramBytes = $v } } | ConvertTo-Json -Compress"#;

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", PS_GPU_SCRIPT])
    .creation_flags(CREATE_NO_WINDOW)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let Ok(mut child) = cmd.spawn() else {
        return Vec::new();
    };

    let deadline = Instant::now() + GPU_PROBE_TIMEOUT;
    let exited_ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Vec::new();
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Vec::new();
            }
        }
    };

    if !exited_ok {
        return Vec::new();
    }

    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    parse_gpu_cim_json(&out)
}

#[cfg(not(target_os = "windows"))]
fn probe_gpus() -> Vec<GpuInfo> {
    let _ = GPU_PROBE_TIMEOUT;
    let _ = Instant::now();
    Vec::new()
}

/// Probes host RAM/GPU and produces a setup recommendation.
pub fn probe_hardware_profile(
    ollama_reachable: bool,
    lmstudio_reachable: bool,
    lmstudio_auth_required: bool,
) -> HardwareProfile {
    let (total_ram_mb, available_ram_mb) = probe_ram_mb();
    let gpus = probe_gpus();

    let best_vram_mb = gpus.iter().filter_map(|g| g.vram_mb).max().unwrap_or(0);
    let has_dedicated_gpu = best_vram_mb >= 6144;
    let has_ram_and_local_ai = total_ram_mb >= 16384 && (ollama_reachable || lmstudio_reachable);

    let (recommended_mode, recommendation_reason_en, recommendation_reason_ar) =
        if has_dedicated_gpu {
            (
                RecommendedSetupMode::LocalGpu,
                format!(
                    "Detected a GPU with {best_vram_mb} MB VRAM — suitable for fast local AI models."
                ),
                format!(
                    "تم اكتشاف بطاقة رسوميات بذاكرة {best_vram_mb} ميجابايت — مناسبة لتشغيل نماذج الذكاء الاصطناعي المحلية بسرعة."
                ),
            )
        } else if has_ram_and_local_ai {
            (
                RecommendedSetupMode::LocalGpu,
                format!(
                    "Detected {total_ram_mb} MB RAM with an active local AI server — ready for local translation."
                ),
                format!(
                    "تم اكتشاف ذاكرة {total_ram_mb} ميجابايت مع خادم ذكاء اصطناعي محلي نشط — جاهز للترجمة المحلية."
                ),
            )
        } else {
            (
                RecommendedSetupMode::CloudByok,
                "Cloud API keys (BYOK) are recommended for best speed and quality on this system."
                    .to_string(),
                "يوصى باستخدام مفاتيح واجهات السحابة للحصول على أفضل سرعة وجودة على هذا الجهاز."
                    .to_string(),
            )
        };

    HardwareProfile {
        total_ram_mb,
        available_ram_mb,
        gpus,
        ollama_reachable,
        lmstudio_reachable,
        lmstudio_auth_required,
        recommended_mode,
        recommendation_reason_en,
        recommendation_reason_ar,
    }
}

/// Builds a scrubbed diagnostic ZIP archive under `<data_dir>/support_bundles/`.
/// Raw vault secrets are used ONLY to scrub entries and are never written to the archive.
pub fn export_support_bundle_zip(
    config: &AppConfig,
    hardware: &HardwareProfile,
    known_secrets: &[String],
) -> anyhow::Result<SupportBundleReport> {
    let created_at_unix = now_unix_secs();
    let ts_secs = created_at_unix as u64;
    let filename = format!("subnova-support-{ts_secs}.zip");
    let bundle_dir = config.data_dir.join("support_bundles");
    let bundle_path = bundle_dir.join(&filename);

    let recent_logs = snapshot_recent_logs();
    let log_entries_included = recent_logs.len();
    let raw_logs = recent_logs.join("\n");

    let raw_hardware = serde_json::to_string_pretty(hardware)?;

    // Strictly non-secret configuration summary only.
    let safe_config = serde_json::json!({
        "app_name": config.app_name,
        "app_version": config.app_version,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "data_dir_exists": config.data_dir.exists(),
        "db_exists": config.db_path().exists(),
        "vault_file_present": config.vault_path().exists(),
        "desktop_prefs_present": config.desktop_prefs_path().exists(),
        "translation_settings_present": config.translation_settings_path().exists(),
    });
    let raw_config = serde_json::to_string_pretty(&safe_config)?;

    let (scrubbed_hardware, r_hw) = scrub_secrets(&raw_hardware, known_secrets);
    let (scrubbed_config, r_cfg) = scrub_secrets(&raw_config, known_secrets);
    let (scrubbed_logs, r_logs) = scrub_secrets(&raw_logs, known_secrets);
    let mut total_redactions = r_hw.saturating_add(r_cfg).saturating_add(r_logs);

    let manifest = serde_json::json!({
        "app_name": config.app_name,
        "app_version": config.app_version,
        "filename": filename,
        "created_at_unix": created_at_unix,
        "log_entries_included": log_entries_included,
        "redactions_applied": total_redactions,
        "entries": [
            "manifest.json",
            "hardware.json",
            "config_summary.json",
            "recent_logs.txt",
        ],
    });
    let raw_manifest = serde_json::to_string_pretty(&manifest)?;
    let (scrubbed_manifest, r_manifest) = scrub_secrets(&raw_manifest, known_secrets);
    total_redactions = total_redactions.saturating_add(r_manifest);

    let mut buffer = Cursor::new(Vec::<u8>::new());
    {
        let mut zip = ZipWriter::new(&mut buffer);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        zip.start_file("manifest.json", opts)?;
        zip.write_all(scrubbed_manifest.as_bytes())?;

        zip.start_file("hardware.json", opts)?;
        zip.write_all(scrubbed_hardware.as_bytes())?;

        zip.start_file("config_summary.json", opts)?;
        zip.write_all(scrubbed_config.as_bytes())?;

        zip.start_file("recent_logs.txt", opts)?;
        zip.write_all(scrubbed_logs.as_bytes())?;

        zip.finish()?;
    }

    let zip_bytes = buffer.into_inner();
    let size_bytes = zip_bytes.len() as u64;
    atomic_write_bytes(&bundle_path, &zip_bytes)?;

    Ok(SupportBundleReport {
        bundle_path: bundle_path.to_string_lossy().to_string(),
        filename,
        size_bytes,
        log_entries_included,
        redactions_applied: total_redactions,
        created_at_unix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn static_regexes_compile() {
        assert!(auth_bearer_regex().is_some());
        assert!(subnova_token_header_regex().is_some());
        assert!(cookie_header_regex().is_some());
        assert!(query_token_regex().is_some());
        assert!(key_value_secret_regex().is_some());
        assert!(known_key_prefix_regex().is_some());
    }

    #[test]
    fn log_ring_buffer_respects_entry_and_byte_caps() {
        let mut buf = LogRingBuffer::new(3, 20);
        buf.push("12345678");
        buf.push("abcdefgh");
        buf.push("ijklmnop");
        assert!(buf.total_bytes() <= 20);
        assert!(buf.len() <= 3);
        assert_eq!(buf.snapshot(), vec!["abcdefgh", "ijklmnop"]);

        let mut huge = LogRingBuffer::new(1000, 10);
        huge.push("0123456789abcdef");
        assert_eq!(huge.len(), 1);
        assert_eq!(huge.total_bytes(), 10);
    }

    #[test]
    fn scrub_secrets_redacts_headers_cookies_tokens_and_keys() {
        let sample = [
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig",
            "X-SubNova-Token: tok_abc123",
            "Cookie: session=abc; theme=dark",
            "Set-Cookie: sid=xyz; HttpOnly",
            "ws://127.0.0.1:8080/ws?token=my_ws_token&v=1",
            r#"{"api_key":"custom-json-val","secret": "s3cr3tVal"}"#,
            "key sk-testsecret123456 AIzaSyA1234567890abcd gsk_1234567890 xai-1234567890",
            "vault value: super-vault-secret-99",
        ]
        .join("\n");

        let extras = vec!["super-vault-secret-99".to_string()];
        let (scrubbed, count) = scrub_secrets(&sample, &extras);

        assert!(count >= 10, "expected >= 10 redactions, got {count}");
        assert!(!scrubbed.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!scrubbed.contains("tok_abc123"));
        assert!(!scrubbed.contains("session=abc"));
        assert!(!scrubbed.contains("sid=xyz"));
        assert!(!scrubbed.contains("my_ws_token"));
        assert!(!scrubbed.contains("custom-json-val"));
        assert!(!scrubbed.contains("s3cr3tVal"));
        assert!(!scrubbed.contains("sk-testsecret123456"));
        assert!(!scrubbed.contains("AIzaSyA1234567890abcd"));
        assert!(!scrubbed.contains("gsk_1234567890"));
        assert!(!scrubbed.contains("xai-1234567890"));
        assert!(!scrubbed.contains("super-vault-secret-99"));
        assert!(scrubbed.contains("[REDACTED]"));
    }

    #[test]
    fn parse_gpu_cim_json_handles_object_and_array() {
        let single = r#"{"Name":"NVIDIA RTX 4090","AdapterRAM":4293918720}"#;
        let gpus = parse_gpu_cim_json(single);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "NVIDIA RTX 4090");
        assert_eq!(gpus[0].vram_mb, Some(4095));

        let multi = r#"[{"Name":"GPU A","AdapterRAM":8589934592},{"Name":"GPU B","AdapterRAM":0}]"#;
        let gpus = parse_gpu_cim_json(multi);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vram_mb, Some(8192));
        assert_eq!(gpus[1].vram_mb, None);

        assert!(parse_gpu_cim_json("").is_empty());
        assert!(parse_gpu_cim_json("not json").is_empty());
    }

    #[test]
    fn export_support_bundle_zip_scrubs_all_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = AppConfig::for_test(dir.path(), Some("sess_tok".to_string()));
        config.ensure_dirs().expect("ensure dirs");

        let vault_secret = "my-custom-vault-secret-xyz";
        push_log_line("ERROR auth failed sk-testsecret123456");
        push_log_line("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.aaa.bbb");
        push_log_line("Cookie: session=abc");
        push_log_line("X-SubNova-Token: tok123");
        push_log_line(&format!("Loaded key {vault_secret}"));

        let hw = HardwareProfile {
            total_ram_mb: 32768,
            available_ram_mb: 16384,
            gpus: vec![GpuInfo {
                name: "Test GPU".to_string(),
                vram_mb: Some(8192),
            }],
            ollama_reachable: false,
            lmstudio_reachable: false,
            lmstudio_auth_required: false,
            recommended_mode: RecommendedSetupMode::LocalGpu,
            recommendation_reason_en: "ok".to_string(),
            recommendation_reason_ar: "جيد".to_string(),
        };

        let report =
            export_support_bundle_zip(&config, &hw, &[vault_secret.to_string()]).expect("zip");
        assert!(report.size_bytes > 0);
        assert!(report.redactions_applied >= 5);
        assert!(std::path::Path::new(&report.bundle_path).is_file());
        assert!(report.bundle_path.contains("support_bundles"));

        let file = std::fs::File::open(&report.bundle_path).expect("open zip");
        let mut archive = ZipArchive::new(file).expect("read zip");
        assert_eq!(archive.len(), 4);

        let forbidden = [
            "sk-testsecret123456",
            "eyJhbGciOiJIUzI1NiJ9.aaa.bbb",
            "session=abc",
            "tok123",
            vault_secret,
        ];
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).expect("entry");
            let mut content = String::new();
            entry.read_to_string(&mut content).expect("read entry");
            for secret in forbidden {
                assert!(
                    !content.contains(secret),
                    "entry {} leaked secret {secret}",
                    entry.name()
                );
            }
        }
    }

    #[test]
    fn parse_gpu_cim_json_handles_64bit_vram_above_4gb() {
        let json = r#"{"Name":"NVIDIA GeForce RTX 4090","VramBytes":25769803776}"#;
        let gpus = parse_gpu_cim_json(json);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 4090");
        assert_eq!(gpus[0].vram_mb, Some(24576));
    }
}
