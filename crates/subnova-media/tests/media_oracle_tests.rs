use std::path::{Path, PathBuf};
use std::process::Command;
use subnova_core::TrackType;
use subnova_media::binary::is_bitmap_codec;
use subnova_media::extractor::{extract_subtitle_track, extract_waveform_audio};
use subnova_media::ffprobe::FfprobeInspector;
use subnova_media::muxer::{escape_ffmpeg_filter_path, resolve_safe_output_path, soft_mux};
use subnova_media::process::{
    atomic_temp_sibling, clamp_monotonic_progress, commit_temp_file, read_capped_stderr,
    ProcessJobGuard, MAX_STDERR_BYTES,
};
use subnova_media::MediaError;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

fn fixture_srt() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("test_sub.srt")
}

fn create_silent_video(out: &Path) {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=160x120:d=1:r=10",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            &out.to_string_lossy(),
        ])
        .status()
        .expect("ffmpeg silent video");
    assert!(status.success(), "ffmpeg failed to create silent video");
}

fn create_av_sub_mkv(out: &Path) {
    let srt = fixture_srt();
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=160x120:d=2:r=10",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=11025:cl=mono",
            "-i",
            &srt.to_string_lossy(),
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-c:s",
            "srt",
            &out.to_string_lossy(),
        ])
        .status()
        .expect("ffmpeg av+sub mkv");
    assert!(status.success(), "ffmpeg failed to create av+sub mkv");
}

#[tokio::test]
async fn test_oracle_15_ffprobe_flags_cache_invalidation_and_corrupted_json() {
    let dir = TempDir::new().unwrap();
    let video = dir.path().join("sample.mkv");
    create_av_sub_mkv(&video);

    let args = FfprobeInspector::build_ffprobe_args(&video);
    assert!(args.windows(2).any(|w| w == ["-probesize", "5000000"]));
    assert!(args.windows(2).any(|w| w == ["-analyzeduration", "2000000"]));

    let inspector = FfprobeInspector::new();
    let res1 = inspector.inspect(&video, None).await.expect("inspect 1");
    assert!(res1.duration > 0.5);
    assert!(res1.tracks.iter().any(|t| t.track_type == TrackType::Subtitle));

    // Cache hit
    let res2 = inspector.inspect(&video, None).await.expect("inspect 2");
    assert_eq!(res1.tracks.len(), res2.tracks.len());

    // Invalidate on file modification (overwrite with silent video)
    std::thread::sleep(std::time::Duration::from_millis(20));
    create_silent_video(&video);
    let res3 = inspector.inspect(&video, None).await.expect("inspect 3");
    assert!(!res3.tracks.iter().any(|t| t.track_type == TrackType::Subtitle));

    // Corrupted JSON graceful handling
    let bad = FfprobeInspector::parse_ffprobe_json("bad.mkv", "{not valid json");
    assert!(bad.error.is_some());
    assert!(bad.tracks.is_empty());
}

#[tokio::test]
async fn test_oracle_16_bitmap_subtitle_rejection() {
    for codec in [
        "hdmv_pgs_subtitle",
        "dvd_subtitle",
        "dvb_subtitle",
        "xsub",
        "vobsub",
        "pgs",
    ] {
        assert!(is_bitmap_codec(codec), "expected bitmap for {codec}");
    }
    assert!(!is_bitmap_codec("subrip"));
    assert!(!is_bitmap_codec("ass"));

    let dir = TempDir::new().unwrap();
    let dummy_vid = dir.path().join("dummy.mkv");
    std::fs::write(&dummy_vid, b"0").unwrap();
    let err = extract_subtitle_track(&dummy_vid, 0, "hdmv_pgs_subtitle", dir.path(), None, |_| {})
        .await
        .expect_err("must reject bitmap");
    assert!(matches!(err, MediaError::BitmapSubtitleUnsupported(_)));
}

#[tokio::test]
async fn test_oracle_17_silent_waveform_fallback_and_disk_cache() {
    let dir = TempDir::new().unwrap();
    let silent = dir.path().join("silent.mp4");
    create_silent_video(&silent);

    let inspector = FfprobeInspector::new();
    let media_dir = dir.path().join("media_cache");

    let w1 = extract_waveform_audio(&inspector, &silent, &media_dir, None, |_| {})
        .await
        .expect("silent waveform");
    assert!(!w1.cached);
    assert!(w1.audio_path.is_file());
    assert!(std::fs::metadata(&w1.audio_path).unwrap().len() > 0);
    assert!(w1.filename.ends_with("_waveform.mp3"));

    let w2 = extract_waveform_audio(&inspector, &silent, &media_dir, None, |_| {})
        .await
        .expect("cached waveform");
    assert!(w2.cached);
    assert_eq!(w1.audio_path, w2.audio_path);
}

#[tokio::test]
async fn test_oracle_18_same_file_overwrite_protection_and_filter_escaping() {
    let escaped = escape_ffmpeg_filter_path(Path::new(r"C:\My [Anime]\sub's,1;2=a.ass"));
    assert_eq!(escaped, r"C\:/My \[Anime\]/sub'\\\''s\,1\;2\=a.ass");

    let dir = TempDir::new().unwrap();
    let video = dir.path().join("episode.mkv");
    create_silent_video(&video);

    let safe = resolve_safe_output_path(&video, &video, "_muxed");
    assert_ne!(safe, video);
    assert!(safe.file_name().unwrap().to_string_lossy().contains("_muxed"));

    let out = soft_mux(
        &video,
        &fixture_srt(),
        &video,
        "mkv",
        "ara",
        "SubNova Arabic",
        1.0,
        None,
        |_| {},
    )
    .await
    .expect("soft mux");
    assert_ne!(out, video);
    assert!(out.is_file());
}

#[tokio::test]
async fn test_oracle_19_cancellation_kills_and_cleans_partial_output() {
    let dir = TempDir::new().unwrap();
    let video = dir.path().join("ep.mkv");
    create_av_sub_mkv(&video);

    let cancel = CancellationToken::new();
    cancel.cancel();

    let desired = dir.path().join("cancelled_out.mkv");
    let res = soft_mux(
        &video,
        &fixture_srt(),
        &desired,
        "mkv",
        "ara",
        "SubNova Arabic",
        2.0,
        Some(cancel),
        |_| {},
    )
    .await;
    assert!(matches!(res, Err(MediaError::Cancelled)));
    assert!(!desired.exists());
}

#[tokio::test]
async fn test_oracle_20_read_capped_stderr_caps_and_keeps_tail() {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = tokio::process::Command::new("powershell");
        c.args([
            "-NoProfile",
            "-Command",
            "$prefix = 'HEAD_MARKER_' + ('X' * 80000); [Console]::Error.WriteLine($prefix + 'TAIL_MARKER_END')",
        ]);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.args([
            "-c",
            "printf 'HEAD_MARKER_'; head -c 80000 /dev/zero | tr '\\0' 'X'; printf 'TAIL_MARKER_END\\n' >&2",
        ]);
        c
    };
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().expect("spawn stderr emitter");
    let stderr = child.stderr.take();
    let tail = read_capped_stderr(stderr, 4096).await;
    let status = child.wait().await.expect("wait stderr emitter");
    assert!(status.success());

    assert!(tail.len() <= 4096, "tail exceeded cap: {}", tail.len());
    assert!(tail.len() <= MAX_STDERR_BYTES);
    assert!(tail.contains("TAIL_MARKER_END"), "missing tail marker");
    assert!(!tail.contains("HEAD_MARKER_"), "head marker should be evicted");
}

#[tokio::test]
async fn test_oracle_21_process_job_guard_terminates_on_drop() {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = tokio::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"]);
        c
    } else {
        let mut c = tokio::process::Command::new("sleep");
        c.arg("30");
        c
    };
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(false);

    let mut child = cmd.spawn().expect("spawn sleeper");
    let guard = ProcessJobGuard::attach(&child);
    assert!(guard.is_some(), "ProcessJobGuard::attach should succeed");

    #[cfg(target_os = "windows")]
    {
        drop(guard);
        let waited = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
        assert!(waited.is_ok(), "child should terminate promptly when job guard drops");
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
        drop(guard);
    }
}

#[test]
fn test_oracle_22_atomic_temp_sibling_preserves_extension_and_commits() {
    let dir = TempDir::new().unwrap();
    for name in ["ep_muxed.mkv", "ep_hardsub.mp4", "extract.srt", "style.ass"] {
        let final_path = dir.path().join(name);
        let tmp = atomic_temp_sibling(&final_path);
        assert_eq!(tmp.parent(), final_path.parent());
        assert_eq!(tmp.extension(), final_path.extension());
        assert!(tmp
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".tmp_"));
        assert_ne!(tmp, final_path);

        std::fs::write(&final_path, b"old").unwrap();
        std::fs::write(&tmp, b"new").unwrap();
        commit_temp_file(&tmp, &final_path).expect("commit_temp_file");
        assert!(!tmp.exists());
        assert_eq!(std::fs::read(&final_path).unwrap(), b"new");
    }
}

#[test]
fn test_oracle_23_monotonic_progress_clamping_never_regresses() {
    let samples = [0u8, 10, 5, 10, 42, 40, 99, 50, 100, 99];
    let mut max_pct: u8 = 0;
    let mut emitted = Vec::new();
    for s in samples {
        if let Some(next) = clamp_monotonic_progress(&mut max_pct, s) {
            emitted.push(next);
        }
    }
    assert_eq!(emitted, vec![10, 42, 99, 100]);
    assert_eq!(max_pct, 100);
}
