#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod error;
pub mod middleware;
pub mod routes;
pub mod state;
pub mod ws;

use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, post};
use axum::Router;
use state::AppState;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

pub fn build_router(state: AppState) -> Router {
    let api_router = Router::new()
        .route("/ready", get(routes::health::get_ready))
        .route("/health", get(routes::health::get_health))
        .route("/health/hardware", get(routes::health::get_hardware_profile))
        .route(
            "/health/support-bundle",
            post(routes::health::export_support_bundle),
        )
        .route(
            "/health/desktop-prefs",
            get(routes::health::get_desktop_prefs).post(routes::health::update_desktop_prefs),
        )
        .route(
            "/projects",
            get(routes::projects::list_projects).post(routes::projects::create_project),
        )
        .route(
            "/projects/:project_id",
            get(routes::projects::get_project)
                .put(routes::projects::update_project)
                .delete(routes::projects::delete_project),
        )
        .route(
            "/projects/:project_id/cues/:cue_id",
            axum::routing::put(routes::projects::update_cue),
        )
        .route(
            "/projects/:project_id/cues/:cue_id/timing",
            axum::routing::patch(routes::phase4_media::patch_cue_timing),
        )
        .route(
            "/projects/:project_id/preview-ass",
            get(routes::phase4_media::get_live_ass_preview),
        )
        .route(
            "/projects/:project_id/export-shorts-ass",
            get(routes::phase4_media::export_shorts_ass),
        )
        .route(
            "/projects/:project_id/speaker-map",
            axum::routing::put(routes::diarization::update_speaker_map),
        )
        .route(
            "/projects/:project_id/classify-speakers/start",
            post(routes::speaker_classify::start_speaker_classification),
        )
        .route(
            "/projects/:project_id/classify-speakers/cancel",
            post(routes::speaker_classify::cancel_speaker_classification),
        )
        .route(
            "/projects/:project_id/cue-labels",
            axum::routing::patch(routes::speaker_classify::patch_cue_labels)
                .delete(routes::speaker_classify::delete_cue_labels),
        )
        .route(
            "/projects/:project_id/import",
            post(routes::projects::import_subtitles_multipart)
                .layer(DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route(
            "/projects/:project_id/import-local",
            post(routes::projects::import_local_subtitle_file),
        )
        .route(
            "/projects/:project_id/save-to-disk",
            post(routes::projects::save_subtitle_to_disk),
        )
        .route(
            "/projects/:project_id/save-destination",
            get(routes::projects::get_save_destination),
        )
        .route(
            "/projects/:project_id/export",
            get(routes::projects::export_subtitle_download),
        )
        .route(
            "/projects/:project_id/snapshots",
            get(routes::projects::list_project_snapshots)
                .post(routes::projects::create_project_snapshot),
        )
        .route(
            "/projects/:project_id/snapshots/:snapshot_id",
            get(routes::projects::get_project_snapshot)
                .delete(routes::projects::delete_project_snapshot),
        )
        .route(
            "/projects/:project_id/snapshots/:snapshot_id/restore",
            post(routes::projects::restore_project_snapshot),
        )
        .route("/media/stream", get(routes::media::stream_media))
        .route(
            "/media/upload",
            post(routes::media::upload_video).layer(DefaultBodyLimit::disable()),
        )
        .route("/media/tasks/cancel", post(routes::media::cancel_task))
        .route("/media/mux/cancel", post(routes::media::cancel_mux))
        .route("/media/inspect", post(routes::media::inspect_media))
        .route("/media/extract-track", post(routes::media::extract_track))
        .route(
            "/media/extract-waveform",
            post(routes::media::extract_waveform),
        )
        .route(
            "/media/waveform",
            get(routes::phase4_media::get_waveform_peaks)
                .post(routes::phase4_media::post_waveform_peaks),
        )
        .route(
            "/media/scene-cuts",
            post(routes::qa_sync::detect_scene_cuts),
        )
        .route(
            "/media/whisper/status",
            get(routes::phase4_media::get_whisper_status),
        )
        .route(
            "/media/whisper/download",
            post(routes::phase4_media::download_whisper_asset),
        )
        .route(
            "/media/whisper/transcribe",
            post(routes::phase4_media::transcribe_with_whisper),
        )
        .route("/media/mux", post(routes::media::mux_video))
        .route("/media/encoders", get(routes::media::get_gpu_encoders))
        .route(
            "/media/frame-preview",
            post(routes::media::preview_video_frame),
        )
        .route(
            "/media/diarize/:project_id",
            post(routes::diarization::diarize_project),
        )
        .route("/media/browse-folder", post(routes::media::browse_folder))
        .route("/media/browse-file", post(routes::media::browse_file))
        .route(
            "/media/save-file-dialog",
            post(routes::media::save_file_dialog),
        )
        .route(
            "/media/open-in-explorer",
            post(routes::media::open_in_explorer),
        )
        .route("/translate/start", post(routes::translate::start_translation))
        .route("/translate/pause", post(routes::translate::pause_translation))
        .route(
            "/translate/resume",
            post(routes::translate::resume_translation),
        )
        .route(
            "/translate/cancel",
            post(routes::translate::cancel_translation),
        )
        .route(
            "/translate/estimate",
            post(routes::translate::estimate_tokens_cost),
        )
        .route(
            "/translate/alternatives",
            post(routes::translate::generate_cue_alternatives),
        )
        .route(
            "/translate/models",
            get(routes::translate::get_models).post(routes::translate::post_models),
        )
        .route(
            "/translate/test-connection",
            post(routes::translate::test_connection),
        )
        .route(
            "/translate/keys",
            get(routes::translate::get_provider_keys).post(routes::translate::save_provider_key),
        )
        .route(
            "/translate/keys/:provider",
            axum::routing::delete(routes::translate::delete_provider_key),
        )
        .route("/translate/presets", get(routes::translate::get_presets))
        .route(
            "/translate/settings",
            get(routes::translate::get_translation_settings)
                .put(routes::translate::update_translation_settings),
        )
        .route(
            "/sessions/:session_id/cache",
            get(routes::sessions::get_session_cache_stats)
                .delete(routes::sessions::clear_session_cache),
        )
        .route(
            "/sessions/:session_id/cache/clear",
            post(routes::sessions::clear_session_cache),
        )
        .route("/batch/scan-folder", post(routes::batch::scan_batch_folder))
        .route("/batch/create-job", post(routes::batch::create_batch_job))
        .route("/batch", get(routes::batch::list_batches))
        .route(
            "/batch/:batch_id",
            get(routes::batch::get_batch).delete(routes::batch::delete_batch),
        )
        .route(
            "/batch/:batch_id/config",
            axum::routing::patch(routes::batch::update_batch_config),
        )
        .route(
            "/batch/:batch_id/retry-failed",
            post(routes::batch::retry_failed_batch),
        )
        .route("/batch/:batch_id/start", post(routes::batch::start_batch))
        .route("/batch/:batch_id/pause", post(routes::batch::pause_batch))
        .route("/batch/:batch_id/resume", post(routes::batch::resume_batch))
        .route("/batch/:batch_id/cancel", post(routes::batch::cancel_batch))
        .route(
            "/batch/:batch_id/season-status",
            get(routes::batch::get_season_queue_status),
        )
        .merge(routes::series_bible::series_bible_router())
        .route("/qa/:project_id/qc-scan", get(routes::qa_sync::scan_qc_project))
        .route("/qa-sync/lint/:project_id", get(routes::qa_sync::lint_project))
        .route(
            "/qa-sync/auto-fix/:project_id",
            post(routes::qa_sync::auto_fix_project),
        )
        .route(
            "/qa-sync/normalize-glossary/:project_id",
            post(routes::qa_sync::normalize_glossary),
        )
        .route(
            "/qa-sync/condense/:project_id",
            post(routes::qa_sync::condense_project_cues),
        )
        .route("/qa-sync/shift", post(routes::qa_sync::shift_project_time))
        .route(
            "/qa-sync/linear-drift",
            post(routes::qa_sync::linear_drift_project),
        )
        .route(
            "/qa-sync/framerate",
            post(routes::qa_sync::convert_project_framerate),
        )
        .route(
            "/qa-sync/min-gap",
            post(routes::qa_sync::enforce_project_min_gap),
        )
        .route(
            "/qa-sync/snap-scenes",
            post(routes::qa_sync::snap_project_to_scenes),
        )
        .route(
            "/qa-sync/audio-auto-sync",
            post(routes::qa_sync::audio_auto_sync_project),
        )
        .route(
            "/research/subtitles/search",
            post(routes::research_subs::search_subtitles),
        )
        .route(
            "/research/subtitles/download",
            post(routes::research_subs::download_subtitle),
        )
        .route("/media/recognize", post(routes::media::recognize_media))
        .route(
            "/works",
            get(routes::works::list_works).post(routes::works::create_work),
        )
        .route("/works/match", post(routes::works::match_work))
        .route(
            "/works/research",
            post(routes::works::research_work_endpoint),
        )
        .route("/works/import", post(routes::works::import_works_json))
        .route(
            "/works/unlink-project/:project_id",
            axum::routing::delete(routes::works::unlink_project_from_work),
        )
        .route(
            "/works/:work_id",
            get(routes::works::get_work)
                .put(routes::works::update_work)
                .delete(routes::works::delete_work),
        )
        .route("/works/:work_id/merge", post(routes::works::merge_work_endpoint))
        .route(
            "/works/:work_id/characters",
            post(routes::works::add_work_character),
        )
        .route(
            "/works/:work_id/characters/:char_id",
            axum::routing::put(routes::works::update_work_character)
                .delete(routes::works::delete_work_character),
        )
        .route("/works/:work_id/terms", post(routes::works::add_work_term))
        .route(
            "/works/:work_id/terms/:term_id",
            axum::routing::put(routes::works::update_work_term)
                .delete(routes::works::delete_work_term),
        )
        .route(
            "/works/:work_id/link-project/:project_id",
            post(routes::works::link_project_to_work),
        )
        .route("/works/:work_id/tm", get(routes::works::search_work_tm))
        .route(
            "/works/:work_id/harvest",
            get(routes::works::harvest_work_glossary),
        )
        .route(
            "/works/:work_id/harvest/promote",
            post(routes::works::promote_harvested_terms),
        )
        .route("/works/:work_id/export", get(routes::works::export_work));

    let mut router = Router::new()
        .nest("/api", api_router)
        .route("/media/stream", get(routes::media::stream_media))
        .route("/ws", get(ws::ws_handler));

    let dist_dir = state.config.frontend_dist_dir.clone();
    let index_html = dist_dir.join("index.html");
    if dist_dir.is_dir() && index_html.is_file() {
        let serve = ServeDir::new(&dist_dir).not_found_service(ServeFile::new(&index_html));
        router = router.fallback_service(serve);
    }

    router
        .layer(from_fn_with_state(
            state.clone(),
            middleware::session_token_middleware,
        ))
        .layer(axum::middleware::from_fn(middleware::trusted_host_middleware))
        .layer(middleware::build_cors_layer())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
