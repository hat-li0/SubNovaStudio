#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod recognizer;
pub mod research_service;
pub mod sources;
pub mod subtitle_fetcher;

pub mod context_compiler {
    pub use subnova_core::work_context_compiler::*;
}
