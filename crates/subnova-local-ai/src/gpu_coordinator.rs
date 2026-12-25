use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::LocalAiResult;

/// VRAM threshold below which `llama-server` must be unloaded before Whisper runs.
pub const EXCLUSIVE_WHISPER_VRAM_THRESHOLD_MB: u64 = 12 * 1024;

/// RAII guard representing an active Whisper transcription session.
/// Clears the whisper-active counter when dropped and records whether the LLM should be reloaded.
#[derive(Debug)]
pub struct WhisperSessionGuard {
    active_sessions: Arc<AtomicUsize>,
    #[allow(dead_code)]
    reload_needed: bool,
}

impl WhisperSessionGuard {
    /// Returns `true` if `llama-server` was unloaded for this session and should be reloaded.
    #[allow(dead_code)]
    pub fn needs_llm_reload(&self) -> bool {
        self.reload_needed
    }
}

impl Drop for WhisperSessionGuard {
    fn drop(&mut self) {
        self.active_sessions.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Coordinates GPU memory sharing between Whisper and `llama-server`.
#[derive(Debug, Clone)]
pub struct GpuResourceManager {
    usable_vram_mb: Arc<AtomicU64>,
    active_whisper_sessions: Arc<AtomicUsize>,
    reload_needed: Arc<AtomicBool>,
}

impl GpuResourceManager {
    pub fn new(usable_vram_mb: u64) -> Self {
        Self {
            usable_vram_mb: Arc::new(AtomicU64::new(usable_vram_mb)),
            active_whisper_sessions: Arc::new(AtomicUsize::new(0)),
            reload_needed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns `true` when usable VRAM is below 12 GB (`12288` MB).
    pub fn requires_exclusive_whisper(&self) -> bool {
        self.usable_vram_mb.load(Ordering::Relaxed) < EXCLUSIVE_WHISPER_VRAM_THRESHOLD_MB
    }

    /// Updates the usable VRAM budget in MB.
    pub fn set_usable_vram_mb(&self, mb: u64) {
        self.usable_vram_mb.store(mb, Ordering::Relaxed);
    }

    /// Begins a Whisper session.
    ///
    /// On systems with less than 12 GB usable VRAM, invokes `unload_llm` first and marks that
    /// `llama-server` needs to be reloaded on the next translation request.
    /// No mutex guard is ever held across awaiting `unload_llm`.
    pub async fn begin_whisper_session<F, Fut>(&self, unload_llm: F) -> LocalAiResult<WhisperSessionGuard>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = LocalAiResult<()>>,
    {
        let exclusive = self.requires_exclusive_whisper();
        if exclusive {
            unload_llm().await?;
            self.reload_needed.store(true, Ordering::SeqCst);
        }

        self.active_whisper_sessions.fetch_add(1, Ordering::SeqCst);

        Ok(WhisperSessionGuard {
            active_sessions: Arc::clone(&self.active_whisper_sessions),
            reload_needed: exclusive,
        })
    }

    /// Returns `true` if one or more Whisper sessions are currently active.
    pub fn is_whisper_active(&self) -> bool {
        self.active_whisper_sessions.load(Ordering::SeqCst) > 0
    }

    /// Atomically reads and clears the reload-needed flag.
    pub fn consume_reload_needed(&self) -> bool {
        self.reload_needed.swap(false, Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[tokio::test]
    async fn under_12gb_unloads_llm_and_sets_reload_needed() {
        let mgr = GpuResourceManager::new(8 * 1024);
        assert!(mgr.requires_exclusive_whisper());
        assert!(!mgr.is_whisper_active());

        let unload_calls = Arc::new(AtomicU32::new(0));
        let unload_calls_cb = Arc::clone(&unload_calls);

        {
            let guard = mgr
                .begin_whisper_session(|| async move {
                    unload_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
                .await
                .expect("begin whisper session");

            assert!(mgr.is_whisper_active());
            assert!(guard.needs_llm_reload());
            assert_eq!(unload_calls.load(Ordering::SeqCst), 1);
        }

        assert!(!mgr.is_whisper_active());
        assert!(mgr.consume_reload_needed());
        assert!(!mgr.consume_reload_needed());
    }

    #[tokio::test]
    async fn at_or_above_12gb_allows_coexistence_without_unload() {
        let mgr = GpuResourceManager::new(12 * 1024);
        assert!(!mgr.requires_exclusive_whisper());

        let unload_calls = Arc::new(AtomicU32::new(0));
        let unload_calls_cb = Arc::clone(&unload_calls);

        {
            let guard = mgr
                .begin_whisper_session(|| async move {
                    unload_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
                .await
                .expect("begin whisper session");

            assert!(mgr.is_whisper_active());
            assert!(!guard.needs_llm_reload());
            assert_eq!(unload_calls.load(Ordering::SeqCst), 0);
        }

        assert!(!mgr.is_whisper_active());
        assert!(!mgr.consume_reload_needed());

        // Dropping below 12 GB dynamically switches behavior to exclusive.
        mgr.set_usable_vram_mb(10 * 1024);
        assert!(mgr.requires_exclusive_whisper());
    }
}
