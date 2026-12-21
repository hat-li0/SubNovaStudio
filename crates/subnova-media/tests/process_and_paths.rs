use std::fs;
use std::time::Duration;
use subnova_core::fs_atomic::atomic_write_bytes;
use subnova_media::process::{
    apply_no_window, atomic_temp_sibling, commit_temp_file, kill_process_tree, ProcessJobGuard,
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn job_guard_drop_terminates_spawned_child_promptly() {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.args(["/C", "ping -n 30 127.0.0.1 >nul"]);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sleep");
        c.arg("30");
        c
    };

    apply_no_window(&mut cmd);
    let mut child = cmd.spawn().expect("spawn sleeper child");
    let guard = ProcessJobGuard::attach(&child);
    assert!(guard.is_some(), "ProcessJobGuard::attach should succeed");

    // Ensure child is still alive before dropping the guard.
    assert!(
        child.try_wait().expect("try_wait").is_none(),
        "child should still be running"
    );

    let cancel = CancellationToken::new();
    let cancel_child = cancel.clone();
    let trigger = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel_child.cancel();
    });

    let dropped_at = std::time::Instant::now();
    tokio::select! {
        _ = cancel.cancelled() => {
            // Dropping the job guard on Windows immediately terminates the job's process tree.
            drop(guard);
            #[cfg(not(target_os = "windows"))]
            kill_process_tree(&mut child).await;
        }
        _ = tokio::time::sleep(Duration::from_secs(5)) => {
            kill_process_tree(&mut child).await;
            panic!("cancellation token did not fire");
        }
    }

    let _ = trigger.await;

    let status = tokio::time::timeout(Duration::from_secs(3), child.wait())
        .await
        .expect("child process should terminate promptly after job guard drop")
        .expect("wait on terminated child");
    let elapsed = dropped_at.elapsed();
    assert!(
        elapsed < Duration::from_secs(3),
        "child should terminate well before the 30s sleep completes (took {elapsed:?})"
    );
    // Confirm the OS has fully reaped the process (no zombie remaining).
    let _ = status;
    assert!(
        matches!(child.try_wait(), Ok(Some(_))),
        "reaped child should not still be running"
    );
}

#[test]
fn unicode_arabic_spaces_parens_emoji_paths_atomic_commit_and_write() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let nested = dir.path().join("مجلد الفيديوهات (الموسم 1) 🎬");
    fs::create_dir_all(&nested).expect("create nested unicode dir");

    let target = nested.join("الحلقة 01 (ترجمة عربية) ✨.ass");

    // Test atomic_temp_sibling + commit_temp_file on initial write.
    let tmp1 = atomic_temp_sibling(&target);
    assert_eq!(tmp1.parent(), target.parent());
    assert!(tmp1
        .file_name()
        .expect("tmp1 filename")
        .to_string_lossy()
        .starts_with(".tmp_"));
    fs::write(&tmp1, "النسخة الأولى (1) ✅".as_bytes()).expect("write tmp1");
    commit_temp_file(&tmp1, &target).expect("commit tmp1");
    assert!(!tmp1.exists(), "tmp1 should be moved away");
    assert_eq!(
        fs::read_to_string(&target).expect("read target v1"),
        "النسخة الأولى (1) ✅"
    );

    // Test commit_temp_file overwrites an existing target without losing data.
    let tmp2 = atomic_temp_sibling(&target);
    fs::write(&tmp2, "النسخة الثانية (2) 🚀 — 日本語".as_bytes()).expect("write tmp2");
    commit_temp_file(&tmp2, &target).expect("commit tmp2 overwrite");
    assert!(!tmp2.exists(), "tmp2 should be moved away");
    assert_eq!(
        fs::read_to_string(&target).expect("read target v2"),
        "النسخة الثانية (2) 🚀 — 日本語"
    );

    // Test subnova_core::fs_atomic::atomic_write_bytes on the same Unicode path.
    let target2 = nested.join("ملف آخر (اختبار) 📁.srt");
    let payload1 = "1\n00:00:01,000 --> 00:00:02,000\nمرحباً بالعالم 🌍\n".as_bytes();
    atomic_write_bytes(&target2, payload1).expect("atomic_write_bytes create");
    assert_eq!(fs::read(&target2).expect("read target2 v1"), payload1);

    let payload2 = "1\n00:00:01,000 --> 00:00:03,000\nتحديث جديد (v2) 🎉\n".as_bytes();
    atomic_write_bytes(&target2, payload2).expect("atomic_write_bytes overwrite");
    assert_eq!(fs::read(&target2).expect("read target2 v2"), payload2);
}

#[test]
fn commit_temp_file_preserves_existing_file_on_missing_source() {
    let dir = tempfile::tempdir().expect("create tempdir");
    let target = dir.path().join("محفوظ (مهم) 🔒.srt");
    fs::write(&target, b"original content").expect("write original");

    let missing_tmp = atomic_temp_sibling(&target);
    let err = commit_temp_file(&missing_tmp, &target);
    assert!(err.is_err(), "committing a missing temp file must fail");
    assert_eq!(
        fs::read(&target).expect("original should remain intact"),
        b"original content"
    );
}
