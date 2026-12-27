use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::task::JoinHandle;
use tracing::{info, warn};
use uuid::Uuid;

use crate::job_object::{attach_child, to_short_windows_path, JobObjectGuard};
use crate::{
    BackendKind, EngineLifecycleState, EngineStatusEvent, LocalAiError, LocalAiResult,
};

pub const DEFAULT_CTX_SIZE: u32 = 4096;
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(600);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(250);
const HEALTH_POLL_TIMEOUT: Duration = Duration::from_secs(60);
const STDERR_TAIL_CAPACITY: usize = 25;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Launch configuration for a local `llama-server` process.
#[derive(Debug, Clone)]
pub struct EngineLaunchConfig {
    pub exe_path: PathBuf,
    pub model_path: PathBuf,
    pub model_id: String,
    pub backend: BackendKind,
    pub ngl: i32,
    pub ctx_size: u32,
    pub extra_args: Vec<String>,
    pub idle_timeout: Duration,
}

impl Default for EngineLaunchConfig {
    fn default() -> Self {
        Self {
            exe_path: PathBuf::new(),
            model_path: PathBuf::new(),
            model_id: String::new(),
            backend: BackendKind::Vulkan,
            ngl: 0,
            ctx_size: DEFAULT_CTX_SIZE,
            extra_args: Vec::new(),
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
        }
    }
}

/// Signal classified from a single stderr line emitted by `llama-server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogSignal {
    OutOfMemory,
    VulkanDeviceLost,
    None,
}

/// Strips ANSI CSI escape sequences (e.g. `\x1b[31m...\x1b[0m`) from stderr lines.
pub fn strip_ansi_codes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next(); // consume '['
            for seq_ch in chars.by_ref() {
                if seq_ch.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// Computes the next safe `-ngl` step-down after an OOM failure.
/// Never multiplies `99 * 0.75 = 74` (which still exceeds real ~30–40 layer counts).
pub fn next_oom_ngl_step(current_ngl: i32, attempt: usize) -> Option<i32> {
    if current_ngl <= 0 {
        return None;
    }
    if current_ngl >= 99 {
        return match attempt {
            0 => Some(24),
            1 => Some(12),
            _ => Some(0),
        };
    }
    match attempt {
        0 => Some(((current_ngl * 2) / 3).max(1).min(current_ngl.saturating_sub(1))),
        1 => Some((current_ngl / 2).min(12)),
        _ => Some(0),
    }
}

/// Classifies a `llama-server` stderr log line into a recovery signal.
pub fn classify_stderr_line(line: &str) -> WatchdogSignal {
    let clean = strip_ansi_codes(line);
    let lower = clean.to_ascii_lowercase();

    if lower.contains("out of memory")
        || lower.contains("erroroutofdevicememory")
        || lower.contains("vk_error_out_of_device_memory")
        || lower.contains("cuda_error_out_of_memory")
        || lower.contains("unable to allocate")
        || lower.contains("failed to allocate")
        || lower.contains("bad_alloc")
    {
        return WatchdogSignal::OutOfMemory;
    }

    if lower.contains("vk_error_device_lost") || lower.contains("device lost") {
        return WatchdogSignal::VulkanDeviceLost;
    }

    WatchdogSignal::None
}

/// Builds the argv list for `llama-server`.
/// Preserves each element in `cfg.extra_args` verbatim without splitting JSON values.
pub fn build_llama_server_args(
    cfg: &EngineLaunchConfig,
    port: u16,
    api_key: &str,
) -> Vec<String> {
    let short_model = to_short_windows_path(&cfg.model_path);
    let is_cpu = matches!(cfg.backend, BackendKind::CpuAvx2 | BackendKind::CpuNoAvx);

    let mut args = vec![
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        port.to_string(),
        "--api-key".to_string(),
        api_key.to_string(),
        "-m".to_string(),
        short_model.to_string_lossy().into_owned(),
        "--ctx-size".to_string(),
        cfg.ctx_size.to_string(),
        "--flash-attn".to_string(),
        "on".to_string(),
        "--cache-type-k".to_string(),
        "q8_0".to_string(),
        "--cache-type-v".to_string(),
        "q8_0".to_string(),
        "--parallel".to_string(),
        "1".to_string(),
    ];

    if is_cpu {
        args.push("--device".to_string());
        args.push("none".to_string());
        args.push("-ngl".to_string());
        args.push("0".to_string());
    } else {
        args.push("-ngl".to_string());
        args.push(cfg.ngl.to_string());
    }

    args.extend(cfg.extra_args.iter().cloned());
    args
}

/// Allocates an available ephemeral localhost TCP port.
pub fn allocate_ephemeral_port() -> LocalAiResult<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    Ok(port)
}

pub type EngineEventCallback = Arc<dyn Fn(EngineStatusEvent) + Send + Sync>;

struct RunningEngine {
    generation: u64,
    child: tokio::process::Child,
    _job_guard: JobObjectGuard,
    port: u16,
    api_key: String,
    cfg: EngineLaunchConfig,
    oom_retried: bool,
    vulkan_retried: bool,
    on_event: EngineEventCallback,
    stderr_task: Option<JoinHandle<()>>,
    idle_task: Option<JoinHandle<()>>,
}

/// Manages the lifecycle, health polling, stderr watchdog, and idle auto-unload of `llama-server`.
#[derive(Clone)]
pub struct LlamaServerManager {
    active: Arc<tokio::sync::Mutex<Option<RunningEngine>>>,
    start_lock: Arc<tokio::sync::Mutex<()>>,
    next_generation: Arc<Mutex<u64>>,
    last_activity: Arc<Mutex<Instant>>,
    active_generations: Arc<AtomicUsize>,
    status_event: Arc<Mutex<EngineStatusEvent>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl Default for LlamaServerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LlamaServerManager {
    pub fn new() -> Self {
        Self {
            active: Arc::new(tokio::sync::Mutex::new(None)),
            start_lock: Arc::new(tokio::sync::Mutex::new(())),
            next_generation: Arc::new(Mutex::new(1)),
            last_activity: Arc::new(Mutex::new(Instant::now())),
            active_generations: Arc::new(AtomicUsize::new(0)),
            status_event: Arc::new(Mutex::new(EngineStatusEvent::default())),
            stderr_tail: Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_CAPACITY))),
        }
    }

    pub fn recent_stderr_tail(&self, max_lines: usize) -> String {
        let guard = self.stderr_tail.lock().unwrap_or_else(|e| e.into_inner());
        let len = guard.len();
        let skip = len.saturating_sub(max_lines);
        guard.iter().skip(skip).cloned().collect::<Vec<_>>().join("\n")
    }

    /// Updates the last-activity timestamp to delay idle auto-unload.
    pub fn touch_activity(&self) {
        let mut last = self
            .last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *last = Instant::now();
    }

    /// Marks the start of an active inference generation to prevent idle unload.
    pub fn begin_generation(&self) {
        self.active_generations.fetch_add(1, Ordering::AcqRel);
        self.touch_activity();
    }

    /// Marks the end of an active inference generation and resets the idle timer.
    /// Saturates at zero to guard against unbalanced calls.
    pub fn end_generation(&self) {
        let _ = self
            .active_generations
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                Some(n.saturating_sub(1))
            });
        self.touch_activity();
    }

    /// Returns the number of currently active inference generations.
    pub fn active_generation_count(&self) -> usize {
        self.active_generations.load(Ordering::Acquire)
    }

    /// Returns a snapshot of the most recent engine status event.
    pub fn status_snapshot(&self) -> EngineStatusEvent {
        self.status_event
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Waits for any in-flight startup or auto-recovery transition to complete.
    pub async fn wait_for_start_in_flight(&self) {
        let _guard = self.start_lock.lock().await;
    }

    /// Returns `(port, api_key, model_id)` if an active `llama-server` instance is running.
    pub async fn active_connection(&self) -> Option<(u16, String, String)> {
        let dead_running = {
            let mut guard = self.active.lock().await;
            let exited = guard
                .as_mut()
                .map(|r| matches!(r.child.try_wait(), Ok(Some(_))))
                .unwrap_or(false);
            if exited {
                guard.take()
            } else {
                return guard
                    .as_ref()
                    .map(|r| (r.port, r.api_key.clone(), r.cfg.model_id.clone()));
            }
        };

        if let Some(mut running) = dead_running {
            if let Some(handle) = running.stderr_task.take() {
                handle.abort();
            }
            if let Some(handle) = running.idle_task.take() {
                handle.abort();
            }
            drop(running._job_guard);

            if self.status_snapshot().state != EngineLifecycleState::Stopped {
                let tail = self.recent_stderr_tail(10);
                let notice_en = if tail.is_empty() {
                    "llama-server exited unexpectedly.".to_string()
                } else {
                    format!("llama-server exited unexpectedly:\n{tail}")
                };
                let event = EngineStatusEvent {
                    state: EngineLifecycleState::Error,
                    backend: Some(running.cfg.backend),
                    model_id: Some(running.cfg.model_id),
                    port: None,
                    ctx_size: Some(running.cfg.ctx_size),
                    ngl: Some(running.cfg.ngl),
                    notice_ar: Some("توقف محرك الذكاء الاصطناعي المحلي بشكل غير متوقع.".to_string()),
                    notice_en: Some(notice_en),
                };
                self.record_and_emit(&running.on_event, event);
            }
        }

        None
    }

    /// Starts `llama-server`, waits for `/health` to return HTTP 200, and attaches watchdogs.
    pub async fn start(
        &self,
        cfg: EngineLaunchConfig,
        on_event: EngineEventCallback,
    ) -> LocalAiResult<(u16, String)> {
        self.start_internal(cfg, on_event, false, false, None, None)
            .await
    }

    /// Stops any running `llama-server` instance, terminating its process and Job Object.
    pub async fn stop(&self) {
        self.stop_internal(true).await;
    }

    async fn stop_internal(&self, abort_idle_task: bool) {
        let maybe_running = {
            let mut guard = self.active.lock().await;
            guard.take()
        };

        if let Some(mut running) = maybe_running {
            if let Some(handle) = running.stderr_task.take() {
                handle.abort();
            }
            if abort_idle_task {
                if let Some(handle) = running.idle_task.take() {
                    handle.abort();
                }
            }

            let _ = running.child.kill().await;
            let _ = running.child.wait().await;
            drop(running._job_guard);

            let event = EngineStatusEvent {
                state: EngineLifecycleState::Stopped,
                backend: Some(running.cfg.backend),
                model_id: Some(running.cfg.model_id),
                port: None,
                ctx_size: Some(running.cfg.ctx_size),
                ngl: Some(running.cfg.ngl),
                notice_ar: None,
                notice_en: None,
            };
            self.record_and_emit(&running.on_event, event);
        }
    }

    fn record_and_emit(&self, on_event: &EngineEventCallback, event: EngineStatusEvent) {
        {
            let mut status = self
                .status_event
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *status = event.clone();
        }
        on_event(event);
    }

    fn allocate_generation(&self) -> u64 {
        let mut gen = self
            .next_generation
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let current = *gen;
        *gen = gen.wrapping_add(1);
        current
    }

    #[allow(clippy::type_complexity)]
    fn start_internal<'a>(
        &'a self,
        cfg: EngineLaunchConfig,
        on_event: EngineEventCallback,
        oom_retried: bool,
        vulkan_retried: bool,
        notice_ar: Option<String>,
        notice_en: Option<String>,
    ) -> Pin<Box<dyn Future<Output = LocalAiResult<(u16, String)>> + Send + 'a>> {
        Box::pin(async move {
            let _start_guard = self.start_lock.lock().await;
            self.start_unlocked(
                cfg,
                on_event,
                oom_retried,
                vulkan_retried,
                notice_ar,
                notice_en,
            )
            .await
        })
    }

    #[allow(clippy::type_complexity)]
    fn start_unlocked<'a>(
        &'a self,
        cfg: EngineLaunchConfig,
        on_event: EngineEventCallback,
        oom_retried: bool,
        vulkan_retried: bool,
        notice_ar: Option<String>,
        notice_en: Option<String>,
    ) -> Pin<Box<dyn Future<Output = LocalAiResult<(u16, String)>> + Send + 'a>> {
        Box::pin(async move {
        self.stop().await;
        {
            let mut tail = self.stderr_tail.lock().unwrap_or_else(|e| e.into_inner());
            tail.clear();
        }

        let loading_event = EngineStatusEvent {
            state: EngineLifecycleState::Loading,
            backend: Some(cfg.backend),
            model_id: Some(cfg.model_id.clone()),
            port: None,
            ctx_size: Some(cfg.ctx_size),
            ngl: Some(cfg.ngl),
            notice_ar: notice_ar.clone(),
            notice_en: notice_en.clone(),
        };
        self.record_and_emit(&on_event, loading_event);

        let port = allocate_ephemeral_port()?;
        let api_key = Uuid::new_v4().to_string();
        let short_exe = to_short_windows_path(&cfg.exe_path);
        let args = build_llama_server_args(&cfg, port, &api_key);

        let mut cmd = Command::new(&short_exe);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            let err_event = EngineStatusEvent {
                state: EngineLifecycleState::Error,
                backend: Some(cfg.backend),
                model_id: Some(cfg.model_id.clone()),
                port: None,
                ctx_size: Some(cfg.ctx_size),
                ngl: Some(cfg.ngl),
                notice_ar: Some(format!("تعذّر تشغيل محرك الذكاء الاصطناعي المحلي: {e}")),
                notice_en: Some(format!("Failed to spawn llama-server: {e}")),
            };
            self.record_and_emit(&on_event, err_event);
            LocalAiError::Engine(format!("Failed to spawn llama-server: {e}"))
        })?;

        let job_guard = match attach_child(&child) {
            Ok(g) => g,
            Err(e) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let err_event = EngineStatusEvent {
                    state: EngineLifecycleState::Error,
                    backend: Some(cfg.backend),
                    model_id: Some(cfg.model_id.clone()),
                    port: None,
                    ctx_size: Some(cfg.ctx_size),
                    ngl: Some(cfg.ngl),
                    notice_ar: Some("تعذّر ربط عملية المحرك بنظام إدارة العمليات.".to_string()),
                    notice_en: Some(format!("Failed to attach Job Object: {e}")),
                };
                self.record_and_emit(&on_event, err_event);
                return Err(e);
            }
        };

        let generation = self.allocate_generation();
        let stderr = child.stderr.take();
        let stderr_task = stderr.map(|pipe| {
            let mgr = self.clone();
            let cfg_clone = cfg.clone();
            let on_event_clone = Arc::clone(&on_event);
            tokio::spawn(async move {
                let mut lines = BufReader::new(pipe).lines();
                let mut triggered_recovery = false;
                while let Ok(Some(line)) = lines.next_line().await {
                    let clean_line = strip_ansi_codes(&line);
                    info!(target: "llama_server", "{clean_line}");
                    {
                        let mut tail = mgr.stderr_tail.lock().unwrap_or_else(|e| e.into_inner());
                        tail.push_back(clean_line.clone());
                        while tail.len() > STDERR_TAIL_CAPACITY {
                            tail.pop_front();
                        }
                    }
                    let signal = classify_stderr_line(&clean_line);
                    match signal {
                        WatchdogSignal::OutOfMemory => {
                            let should_retry = {
                                let guard = mgr.active.lock().await;
                                matches!(
                                    guard.as_ref(),
                                    Some(r) if r.generation == generation && !r.oom_retried
                                )
                            };
                            if should_retry {
                                warn!("llama-server stderr OOM detected: {clean_line}");
                                let mut retry_cfg = cfg_clone.clone();
                                retry_cfg.ctx_size = 2048.min(retry_cfg.ctx_size);
                                retry_cfg.ngl = next_oom_ngl_step(retry_cfg.ngl, 0).unwrap_or(0);
                                let notice_ar_msg = "تمت إعادة تشغيل المحرك تلقائياً بإعدادات ذاكرة أقل بعد نفاد ذاكرة الرسوميات (VRAM).".to_string();
                                let notice_en_msg = format!(
                                    "Auto-recovered from OOM: ctx_size={}, ngl={}",
                                    retry_cfg.ctx_size, retry_cfg.ngl
                                );
                                triggered_recovery = true;
                                let retry_mgr = mgr.clone();
                                tokio::spawn(async move {
                                    let _ = retry_mgr
                                        .start_internal(
                                            retry_cfg,
                                            on_event_clone,
                                            true,
                                            vulkan_retried,
                                            Some(notice_ar_msg),
                                            Some(notice_en_msg),
                                        )
                                        .await;
                                });
                                break;
                            }
                        }
                        WatchdogSignal::VulkanDeviceLost => {
                            let should_retry = {
                                let guard = mgr.active.lock().await;
                                matches!(
                                    guard.as_ref(),
                                    Some(r) if r.generation == generation && !r.vulkan_retried
                                )
                            };
                            if should_retry {
                                warn!("llama-server stderr Vulkan device lost: {clean_line}");
                                let mut retry_cfg = cfg_clone.clone();
                                retry_cfg.backend = BackendKind::CpuAvx2;
                                retry_cfg.ngl = 0;
                                let notice_ar_msg = "فُقد الاتصال بمعالج الرسوميات (Vulkan). تمت إعادة التشغيل على المعالج المركزي (CPU). يُنصح بتحديث تعريف بطاقة الرسوميات.".to_string();
                                let notice_en_msg =
                                    "Vulkan device lost; restarted on CPU (cpu_avx2, ngl=0)."
                                        .to_string();
                                triggered_recovery = true;
                                let retry_mgr = mgr.clone();
                                tokio::spawn(async move {
                                    let _ = retry_mgr
                                        .start_internal(
                                            retry_cfg,
                                            on_event_clone,
                                            oom_retried,
                                            true,
                                            Some(notice_ar_msg),
                                            Some(notice_en_msg),
                                        )
                                        .await;
                                });
                                break;
                            }
                        }
                        WatchdogSignal::None => {}
                    }
                }
                if !triggered_recovery {
                    mgr.handle_unexpected_stderr_eof(generation).await;
                }
            })
        });

        if let Err(e) = wait_for_health(&mut child, port, HEALTH_POLL_TIMEOUT, &self.stderr_tail).await {
            if let Some(handle) = stderr_task {
                let _ = tokio::time::timeout(Duration::from_millis(100), handle).await;
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
            drop(job_guard);
            let tail = self.recent_stderr_tail(10);
            let tail_has_oom = tail
                .lines()
                .any(|l| classify_stderr_line(l) == WatchdogSignal::OutOfMemory);
            if tail_has_oom && !oom_retried {
                if let Some(next_ngl) = next_oom_ngl_step(cfg.ngl, 0) {
                    warn!("Startup OOM detected before /health ready; retrying with ngl={next_ngl}, ctx=2048");
                    let mut retry_cfg = cfg.clone();
                    retry_cfg.ctx_size = 2048.min(retry_cfg.ctx_size);
                    retry_cfg.ngl = next_ngl;
                    if next_ngl == 0 {
                        retry_cfg.backend = BackendKind::CpuAvx2;
                    }
                    let notice_ar_msg =
                        format!("تمت إعادة تشغيل المحرك تلقائياً بذاكرة أقل ({next_ngl} طبقة على البطاقة) بعد نفاد ذاكرة الرسوميات.");
                    let notice_en_msg = format!(
                        "Startup OOM auto-recovery: ctx_size={}, ngl={}",
                        retry_cfg.ctx_size, retry_cfg.ngl
                    );
                    return self
                        .start_unlocked(
                            retry_cfg,
                            on_event,
                            true,
                            vulkan_retried,
                            Some(notice_ar_msg),
                            Some(notice_en_msg),
                        )
                        .await;
                }
            }
            let full_err = if tail.is_empty() || e.to_string().contains(&tail) {
                e
            } else {
                LocalAiError::Engine(format!("{e}\n{tail}"))
            };
            let err_event = EngineStatusEvent {
                state: EngineLifecycleState::Error,
                backend: Some(cfg.backend),
                model_id: Some(cfg.model_id.clone()),
                port: None,
                ctx_size: Some(cfg.ctx_size),
                ngl: Some(cfg.ngl),
                notice_ar: Some("لم يستجب محرك الذكاء الاصطناعي المحلي في الوقت المحدد.".to_string()),
                notice_en: Some(full_err.to_string()),
            };
            self.record_and_emit(&on_event, err_event);
            return Err(full_err);
        }

        self.touch_activity();

        let idle_task = self.spawn_idle_task(generation, cfg.idle_timeout);

        let ready_state = if oom_retried || vulkan_retried {
            EngineLifecycleState::AutoRecovered
        } else {
            EngineLifecycleState::Ready
        };

        let status_event = EngineStatusEvent {
            state: ready_state,
            backend: Some(cfg.backend),
            model_id: Some(cfg.model_id.clone()),
            port: Some(port),
            ctx_size: Some(cfg.ctx_size),
            ngl: Some(cfg.ngl),
            notice_ar,
            notice_en,
        };

        if let Ok(Some(exit_status)) = child.try_wait() {
            if let Some(handle) = stderr_task {
                handle.abort();
            }
            if let Some(handle) = idle_task {
                handle.abort();
            }
            drop(job_guard);
            let tail = self.recent_stderr_tail(10);
            let notice_en = if tail.is_empty() {
                format!("llama-server exited immediately after health check ({exit_status}).")
            } else {
                format!(
                    "llama-server exited immediately after health check ({exit_status}):\n{tail}"
                )
            };
            let err_event = EngineStatusEvent {
                state: EngineLifecycleState::Error,
                backend: Some(cfg.backend),
                model_id: Some(cfg.model_id.clone()),
                port: None,
                ctx_size: Some(cfg.ctx_size),
                ngl: Some(cfg.ngl),
                notice_ar: Some(
                    "توقف محرك الذكاء الاصطناعي المحلي بعد بدء التشغيل مباشرة.".to_string(),
                ),
                notice_en: Some(notice_en.clone()),
            };
            self.record_and_emit(&on_event, err_event);
            return Err(LocalAiError::Engine(notice_en));
        }

        {
            let mut guard = self.active.lock().await;
            *guard = Some(RunningEngine {
                generation,
                child,
                _job_guard: job_guard,
                port,
                api_key: api_key.clone(),
                cfg,
                oom_retried,
                vulkan_retried,
                on_event: Arc::clone(&on_event),
                stderr_task,
                idle_task,
            });
        }

        self.record_and_emit(&on_event, status_event);
        Ok((port, api_key))
        })
    }

    fn spawn_idle_task(&self, generation: u64, idle_timeout: Duration) -> Option<JoinHandle<()>> {
        if idle_timeout.is_zero() {
            return None;
        }
        let mgr = self.clone();
        Some(tokio::spawn(async move {
            let tick = Duration::from_secs(15).min(idle_timeout.max(Duration::from_millis(50)));
            loop {
                tokio::time::sleep(tick).await;
                let still_current = {
                    let guard = mgr.active.lock().await;
                    matches!(guard.as_ref(), Some(r) if r.generation == generation)
                };
                if !still_current {
                    break;
                }

                if mgr.active_generation_count() > 0 {
                    mgr.touch_activity();
                    continue;
                }

                let elapsed = {
                    let last = mgr
                        .last_activity
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    last.elapsed()
                };
                if elapsed >= idle_timeout {
                    info!("llama-server idle timeout reached; unloading engine");
                    mgr.stop_internal(false).await;
                    break;
                }
            }
        }))
    }

    async fn handle_unexpected_stderr_eof(&self, generation: u64) {
        let maybe_dead = {
            let mut guard = self.active.lock().await;
            if matches!(guard.as_ref(), Some(r) if r.generation == generation) {
                guard.take()
            } else {
                None
            }
        };

        if let Some(mut running) = maybe_dead {
            if let Some(handle) = running.idle_task.take() {
                handle.abort();
            }
            let _ = running.child.kill().await;
            let _ = running.child.wait().await;
            drop(running._job_guard);

            let tail = self.recent_stderr_tail(10);
            let notice_en = if tail.is_empty() {
                "llama-server exited unexpectedly (stderr EOF).".to_string()
            } else {
                format!("llama-server exited unexpectedly:\n{tail}")
            };
            warn!("{notice_en}");

            let event = EngineStatusEvent {
                state: EngineLifecycleState::Error,
                backend: Some(running.cfg.backend),
                model_id: Some(running.cfg.model_id),
                port: None,
                ctx_size: Some(running.cfg.ctx_size),
                ngl: Some(running.cfg.ngl),
                notice_ar: Some("توقف محرك الذكاء الاصطناعي المحلي بشكل غير متوقع.".to_string()),
                notice_en: Some(notice_en),
            };
            self.record_and_emit(&running.on_event, event);
        }
    }
}

fn format_tail_from_buf(buf: &Arc<Mutex<VecDeque<String>>>, max_lines: usize) -> String {
    let guard = buf.lock().unwrap_or_else(|e| e.into_inner());
    let len = guard.len();
    let skip = len.saturating_sub(max_lines);
    guard.iter().skip(skip).cloned().collect::<Vec<_>>().join("\n")
}

async fn wait_for_health(
    child: &mut tokio::process::Child,
    port: u16,
    timeout: Duration,
    stderr_tail: &Arc<Mutex<VecDeque<String>>>,
) -> LocalAiResult<()> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()?;
    let url = format!("http://127.0.0.1:{port}/health");
    let deadline = Instant::now() + timeout;

    loop {
        if let Some(status) = child.try_wait()? {
            let tail = format_tail_from_buf(stderr_tail, 10);
            let msg = if tail.is_empty() {
                format!("llama-server exited early before becoming healthy: {status}")
            } else {
                format!("llama-server exited early before becoming healthy: {status}\n{tail}")
            };
            return Err(LocalAiError::Engine(msg));
        }

        if let Ok(resp) = client.get(&url).send().await {
            if resp.status().as_u16() == 200 {
                return Ok(());
            }
            // HTTP 503 means model is still loading; keep polling until timeout.
        }

        if Instant::now() >= deadline {
            let tail = format_tail_from_buf(stderr_tail, 10);
            let msg = if tail.is_empty() {
                format!("Timed out waiting for llama-server health endpoint at {url}")
            } else {
                format!("Timed out waiting for llama-server health endpoint at {url}\n{tail}")
            };
            return Err(LocalAiError::Engine(msg));
        }

        tokio::time::sleep(HEALTH_POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_args_includes_vram_saving_defaults_and_preserves_json_extra_args() {
        let cfg = EngineLaunchConfig {
            exe_path: PathBuf::from("llama-server.exe"),
            model_path: PathBuf::from("C:\\models\\test.gguf"),
            model_id: "test-model".to_string(),
            backend: BackendKind::Vulkan,
            ngl: 28,
            ctx_size: 4096,
            extra_args: vec![
                "--chat-template-kwargs".to_string(),
                r#"{"enable_thinking":false}"#.to_string(),
            ],
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
        };

        let args = build_llama_server_args(&cfg, 8123, "session-uuid-123");

        assert!(args.windows(2).any(|w| w == ["--host", "127.0.0.1"]));
        assert!(args.windows(2).any(|w| w == ["--port", "8123"]));
        assert!(args.windows(2).any(|w| w == ["--api-key", "session-uuid-123"]));
        assert!(args.windows(2).any(|w| w == ["--ctx-size", "4096"]));
        assert!(args.windows(2).any(|w| w == ["--flash-attn", "on"]));
        assert!(args.windows(2).any(|w| w == ["--cache-type-k", "q8_0"]));
        assert!(args.windows(2).any(|w| w == ["--cache-type-v", "q8_0"]));
        assert!(args.windows(2).any(|w| w == ["--parallel", "1"]));
        assert!(args.windows(2).any(|w| w == ["-ngl", "28"]));
        assert!(args.windows(2).any(|w| {
            w == ["--chat-template-kwargs", r#"{"enable_thinking":false}"#]
        }));
        assert!(!args.iter().any(|a| a == "--device"));
    }

    #[test]
    fn build_args_cpu_backend_uses_device_none_and_ngl_zero() {
        for backend in [BackendKind::CpuAvx2, BackendKind::CpuNoAvx] {
            let cfg = EngineLaunchConfig {
                backend,
                ngl: 99,
                ..EngineLaunchConfig::default()
            };
            let args = build_llama_server_args(&cfg, 9000, "abc");
            assert!(args.windows(2).any(|w| w == ["--device", "none"]));
            assert!(args.windows(2).any(|w| w == ["-ngl", "0"]));
            assert!(!args.windows(2).any(|w| w == ["-ngl", "99"]));
        }
    }

    #[test]
    fn classify_stderr_line_detects_oom_vulkan_loss_and_normal_logs() {
        assert_eq!(
            classify_stderr_line("ggml_vulkan: Out of memory while allocating buffer"),
            WatchdogSignal::OutOfMemory
        );
        assert_eq!(
            classify_stderr_line("llama_model_load: failed to allocate CUDA0 buffer"),
            WatchdogSignal::OutOfMemory
        );
        assert_eq!(
            classify_stderr_line("CUDA_ERROR_OUT_OF_MEMORY"),
            WatchdogSignal::OutOfMemory
        );
        assert_eq!(
            classify_stderr_line("vk_error_out_of_device_memory"),
            WatchdogSignal::OutOfMemory
        );
        assert_eq!(
            classify_stderr_line("std::bad_alloc thrown"),
            WatchdogSignal::OutOfMemory
        );

        assert_eq!(
            classify_stderr_line("Error: VK_ERROR_DEVICE_LOST during submit"),
            WatchdogSignal::VulkanDeviceLost
        );
        assert_eq!(
            classify_stderr_line("GPU device lost unexpectedly"),
            WatchdogSignal::VulkanDeviceLost
        );

        assert_eq!(
            classify_stderr_line("INFO: server listening on http://127.0.0.1:8080"),
            WatchdogSignal::None
        );
        assert_eq!(
            classify_stderr_line("slot print_timing: eval time = 123.45 ms"),
            WatchdogSignal::None
        );
    }

    #[test]
    fn allocate_ephemeral_port_returns_nonzero_port() {
        let port = allocate_ephemeral_port().expect("allocate port");
        assert!(port > 0);
    }

    #[test]
    fn startup_oom_detection_and_bounded_ngl_step_down() {
        assert_eq!(
            classify_stderr_line("ggml_vulkan: ErrorOutOfDeviceMemory"),
            WatchdogSignal::OutOfMemory
        );
        assert_eq!(
            classify_stderr_line("unable to allocate Vulkan0 buffer"),
            WatchdogSignal::OutOfMemory
        );
        // Never step 99 -> 74; step to real layer counts <= 24.
        assert_eq!(next_oom_ngl_step(99, 0), Some(24));
        assert_eq!(next_oom_ngl_step(99, 1), Some(12));
        assert_eq!(next_oom_ngl_step(99, 2), Some(0));
        assert_eq!(next_oom_ngl_step(0, 0), None);
    }

    #[test]
    fn strips_ansi_color_escape_sequences() {
        let raw = "\x1b[31merror:\x1b[0m \x1b[34mVulkan0\x1b[0m out of memory";
        assert_eq!(strip_ansi_codes(raw), "error: Vulkan0 out of memory");
    }

    fn spawn_dummy_child() -> tokio::process::Child {
        #[cfg(windows)]
        let mut cmd = Command::new("cmd");
        #[cfg(windows)]
        cmd.args(["/C", "ping", "-n", "30", "127.0.0.1"]);

        #[cfg(not(windows))]
        let mut cmd = Command::new("sleep");
        #[cfg(not(windows))]
        cmd.arg("30");

        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn dummy child")
    }

    fn insert_dummy_running(
        generation: u64,
        on_event: EngineEventCallback,
        idle_task: Option<JoinHandle<()>>,
    ) -> RunningEngine {
        let child = spawn_dummy_child();
        let job_guard = attach_child(&child).expect("attach job guard");
        RunningEngine {
            generation,
            child,
            _job_guard: job_guard,
            port: 18080,
            api_key: "test-key".to_string(),
            cfg: EngineLaunchConfig {
                model_id: "test-model".to_string(),
                backend: BackendKind::Vulkan,
                ngl: 20,
                ctx_size: 4096,
                ..EngineLaunchConfig::default()
            },
            oom_retried: false,
            vulkan_retried: false,
            on_event,
            stderr_task: None,
            idle_task,
        }
    }

    #[test]
    fn end_generation_saturates_at_zero() {
        let mgr = LlamaServerManager::new();
        assert_eq!(mgr.active_generation_count(), 0);
        mgr.end_generation();
        assert_eq!(mgr.active_generation_count(), 0);
        mgr.begin_generation();
        mgr.begin_generation();
        assert_eq!(mgr.active_generation_count(), 2);
        mgr.end_generation();
        assert_eq!(mgr.active_generation_count(), 1);
        mgr.end_generation();
        mgr.end_generation();
        assert_eq!(mgr.active_generation_count(), 0);
    }

    #[tokio::test]
    async fn idle_task_skips_unload_during_active_generation_and_unloads_after_release() {
        let mgr = LlamaServerManager::new();
        let events = Arc::new(Mutex::new(Vec::<EngineStatusEvent>::new()));
        let events_cb = Arc::clone(&events);
        let on_event: EngineEventCallback = Arc::new(move |evt| {
            events_cb.lock().unwrap().push(evt);
        });

        let generation = mgr.allocate_generation();
        let idle_timeout = Duration::from_millis(80);
        let idle_task = mgr.spawn_idle_task(generation, idle_timeout);
        {
            let mut guard = mgr.active.lock().await;
            *guard = Some(insert_dummy_running(generation, on_event, idle_task));
        }

        mgr.begin_generation();
        tokio::time::sleep(Duration::from_millis(260)).await;
        assert!(
            mgr.active_connection().await.is_some(),
            "idle_task must not unload while a generation lease is active"
        );

        mgr.end_generation();
        tokio::time::sleep(Duration::from_millis(260)).await;
        assert!(
            mgr.active_connection().await.is_none(),
            "idle_task should unload after generation ends and idle timeout elapses"
        );
        assert_eq!(mgr.status_snapshot().state, EngineLifecycleState::Stopped);
    }

    #[tokio::test]
    async fn unexpected_stderr_eof_clears_active_and_transitions_to_error() {
        let mgr = LlamaServerManager::new();
        let events = Arc::new(Mutex::new(Vec::<EngineStatusEvent>::new()));
        let events_cb = Arc::clone(&events);
        let on_event: EngineEventCallback = Arc::new(move |evt| {
            events_cb.lock().unwrap().push(evt);
        });

        let generation = mgr.allocate_generation();
        {
            let mut tail = mgr.stderr_tail.lock().unwrap();
            tail.push_back("fatal: segfault in ggml_backend".to_string());
        }
        {
            let mut guard = mgr.active.lock().await;
            *guard = Some(insert_dummy_running(generation, on_event, None));
        }

        mgr.handle_unexpected_stderr_eof(generation).await;

        assert!(mgr.active_connection().await.is_none());
        let status = mgr.status_snapshot();
        assert_eq!(status.state, EngineLifecycleState::Error);
        assert!(status
            .notice_en
            .as_deref()
            .unwrap_or_default()
            .contains("segfault in ggml_backend"));
    }

    #[tokio::test]
    async fn active_connection_clears_exited_child_and_emits_error() {
        let mgr = LlamaServerManager::new();
        let events = Arc::new(Mutex::new(Vec::<EngineStatusEvent>::new()));
        let events_cb = Arc::clone(&events);
        let on_event: EngineEventCallback = Arc::new(move |evt| {
            events_cb.lock().unwrap().push(evt);
        });

        let mut child = spawn_dummy_child();
        let job_guard = attach_child(&child).expect("attach job guard");
        let _ = child.kill().await;

        let generation = mgr.allocate_generation();
        {
            let mut guard = mgr.active.lock().await;
            *guard = Some(RunningEngine {
                generation,
                child,
                _job_guard: job_guard,
                port: 18081,
                api_key: "dead-key".to_string(),
                cfg: EngineLaunchConfig {
                    model_id: "test-model".to_string(),
                    backend: BackendKind::Vulkan,
                    ngl: 20,
                    ctx_size: 4096,
                    ..EngineLaunchConfig::default()
                },
                oom_retried: false,
                vulkan_retried: false,
                on_event,
                stderr_task: None,
                idle_task: None,
            });
        }

        assert!(mgr.active_connection().await.is_none());
        assert_eq!(mgr.status_snapshot().state, EngineLifecycleState::Error);
        let recorded = events.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].state, EngineLifecycleState::Error);
    }

    #[tokio::test]
    async fn wait_for_start_in_flight_serializes_with_start_lock() {
        let mgr = LlamaServerManager::new();
        let guard = mgr.start_lock.lock().await;

        let waiter_mgr = mgr.clone();
        let waiter = tokio::spawn(async move {
            waiter_mgr.wait_for_start_in_flight().await;
        });

        tokio::time::sleep(Duration::from_millis(40)).await;
        assert!(
            !waiter.is_finished(),
            "wait_for_start_in_flight must block while start_lock is held"
        );

        drop(guard);
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("waiter should complete once start_lock is released")
            .expect("waiter task should not panic");
    }
}
