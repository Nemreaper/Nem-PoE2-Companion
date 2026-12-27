use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui::{self, Pos2, Vec2, ViewportCommand, WindowLevel};
use nem_poe2_core::{AppPaths, PlayerSlot, SessionEvent, load_session};
use nem_poe2_filter::BUILTIN_BASELINE_FILTER;
use nem_poe2_lan::LanConfig;
use nem_poe2_window::app::CompanionApp;
use nem_poe2_window::self_update::{
    InstallCapability, RealFileOps, RetryPolicy, SelfUpdateError, StagedUpdate, TargetPlatform,
    run_startup_cleanup_with,
};
use nem_poe2_window::self_update_config::poe2_companion_self_update_config;
use nem_poe2_window::updater::{
    CheckResult, ReleaseInfo, UpdateStatus, parse_release_json, validate_allowed_url,
    validate_release_page_url,
};
use nem_poe2_window::window_mode::{
    FULL_DEFAULT_HEIGHT, FULL_DEFAULT_WIDTH, MINIBAR_DEFAULT_HEIGHT, MINIBAR_DEFAULT_WIDTH,
    WINDOW_STATE_FILENAME, WindowMode, WindowModeController, WindowPos,
};

fn sample_release_info() -> ReleaseInfo {
    ReleaseInfo {
        version: "0.2.0".to_string(),
        tag: "v0.2.0".to_string(),
        release_url: "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/tag/v0.2.0"
            .to_string(),
        summary: "Test update release".to_string(),
        assets: Vec::new(),
    }
}

fn sample_staged_update(temp_dir: &std::path::Path) -> StagedUpdate {
    StagedUpdate {
        version: "0.2.0".to_string(),
        sha256_hex: "0".repeat(64),
        zip_path: temp_dir.join("Nem-PoE2-Companion-v0.2.0-windows-x64.zip"),
        staging_dir: temp_dir.join("update-staging"),
        install_target: temp_dir.join("NemPoE2Companion.exe"),
        companions_to_swap: Vec::new(),
    }
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp, PathBuf, PathBuf) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir.clone());
    let lan_cfg = LanConfig::loopback_for_tests("TestHost", poe2_dir.clone());
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir.clone()),
        paths,
        lan_cfg,
        Duration::from_millis(15),
        false,
    );
    app.updater
        .set_capability_for_test(InstallCapability::Supported);
    (ctx, app, data_dir, poe2_dir)
}

#[test]
fn window_mode_controller_round_trip_and_atomic_persistence() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut ctrl = WindowModeController::load_from_dir(temp.path());
    assert_eq!(ctrl.mode(), WindowMode::Full);
    assert_eq!(ctrl.state().full_rect.width, FULL_DEFAULT_WIDTH);
    assert_eq!(ctrl.state().full_rect.height, FULL_DEFAULT_HEIGHT);
    assert_eq!(ctrl.state().minibar_pos, None);

    // Observe full second-monitor geometry.
    ctrl.observe_viewport(
        Some(Pos2::new(1940.0, 48.0)),
        Some(Vec2::new(1360.0, 860.0)),
    );
    assert_eq!(ctrl.state().full_rect.x, Some(1940.0));
    assert_eq!(ctrl.state().full_rect.y, Some(48.0));
    assert_eq!(ctrl.state().full_rect.width, 1360.0);
    assert_eq!(ctrl.state().full_rect.height, 860.0);

    // Toggle to Always-on-Top Compact Mini-Bar (1240x46).
    let to_mini = ctrl.toggle();
    assert_eq!(ctrl.mode(), WindowMode::MiniBar);
    assert!(to_mini.contains(&ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop)));
    assert!(to_mini.contains(&ViewportCommand::InnerSize(Vec2::new(
        MINIBAR_DEFAULT_WIDTH,
        MINIBAR_DEFAULT_HEIGHT
    ))));

    // Moving the Mini-Bar records minibar_pos WITHOUT clobbering full_rect.
    ctrl.observe_viewport(Some(Pos2::new(120.0, 14.0)), Some(Vec2::new(1240.0, 46.0)));
    assert_eq!(
        ctrl.state().minibar_pos,
        Some(WindowPos { x: 120.0, y: 14.0 })
    );
    assert_eq!(ctrl.state().full_rect.width, 1360.0);
    assert_eq!(ctrl.state().full_rect.height, 860.0);

    // Save atomically and reload from TempDir.
    let saved_path = ctrl
        .save_atomic(temp.path())
        .expect("save window_state.json");
    assert_eq!(saved_path, temp.path().join(WINDOW_STATE_FILENAME));
    assert!(!ctrl.is_dirty());

    let mut reloaded = WindowModeController::load_from_dir(temp.path());
    assert_eq!(reloaded.mode(), WindowMode::MiniBar);
    assert_eq!(
        reloaded.state().minibar_pos,
        Some(WindowPos { x: 120.0, y: 14.0 })
    );
    assert_eq!(reloaded.state().full_rect.x, Some(1940.0));
    assert_eq!(reloaded.state().full_rect.y, Some(48.0));
    assert_eq!(reloaded.state().full_rect.width, 1360.0);
    assert_eq!(reloaded.state().full_rect.height, 860.0);

    // Toggle back to Full mode -> restores Normal level, full_rect size & position.
    let to_full = reloaded.toggle();
    assert_eq!(reloaded.mode(), WindowMode::Full);
    assert!(to_full.contains(&ViewportCommand::WindowLevel(WindowLevel::Normal)));
    assert!(to_full.contains(&ViewportCommand::InnerSize(Vec2::new(1360.0, 860.0))));
    assert!(to_full.contains(&ViewportCommand::OuterPosition(Pos2::new(1940.0, 48.0))));

    // Toggle back to Mini-Bar -> restores remembered minibar_pos.
    let back_mini = reloaded.toggle();
    assert!(back_mini.contains(&ViewportCommand::OuterPosition(Pos2::new(120.0, 14.0))));
}

#[test]
fn apply_update_releases_workers_and_flushes_state_strictly_before_swap_and_recovers_on_failure() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app, data_dir, _) = build_isolated_app(&temp);

    assert!(app.workers.is_tailer_running());
    assert!(app.workers.is_lan_running());
    assert!(app.updater.is_check_worker_alive());

    // Mutate session + window geometry before update so we can assert atomic flush BEFORE swap.
    app.dispatch_session_event(SessionEvent::ToggleBonus {
        bonus_id: "b1".to_string(),
        player_slot: PlayerSlot::David,
        claimed: true,
        now_ms: 1_700_000_000_000,
    });
    app.window_mode.observe_viewport(
        Some(Pos2::new(200.0, 100.0)),
        Some(Vec2::new(1320.0, 840.0)),
    );

    // Stage an update ready to install.
    let info = sample_release_info();
    let staged = sample_staged_update(temp.path());
    app.updater.status = UpdateStatus::ReadyToInstall {
        info: info.clone(),
        staged: staged.clone(),
    };

    // 1. Simulated retryable SwapFailed: verify strict ordering + flush + clean worker restart.
    let saw_released_before_swap = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&saw_released_before_swap);
    let data_dir_check = data_dir.clone();

    let ok = app.apply_update_with(&ctx, move |app_during_swap, _staged| {
        assert!(
            app_during_swap.updater.install_in_progress(),
            "install_in_progress latch must be true during swap"
        );
        assert!(
            !app_during_swap.workers.is_tailer_running(),
            "LogTailer MUST be joined strictly before swap"
        );
        assert!(
            !app_during_swap.workers.is_lan_running(),
            "LanHandle::shutdown() MUST complete strictly before swap"
        );
        assert!(
            !app_during_swap.updater.is_check_worker_alive(),
            "Updater check worker MUST be dropped strictly before swap"
        );

        // Both state.json and window_state.json must already be flushed on disk before swap.
        let flushed_session = load_session(&data_dir_check)
            .expect("load flushed state.json")
            .expect("state.json must exist before swap");
        assert!(flushed_session.is_bonus_claimed("b1", PlayerSlot::David));
        assert!(
            data_dir_check.join(WINDOW_STATE_FILENAME).is_file(),
            "window_state.json must be flushed before swap"
        );

        flag.store(true, Ordering::Release);
        Err(SelfUpdateError::SwapFailed("simulated file lock".into()))
    });

    assert!(!ok);
    assert!(saw_released_before_swap.load(Ordering::Acquire));
    assert!(
        !app.updater.install_in_progress(),
        "latch must clear after failure"
    );
    assert!(
        app.workers.is_tailer_running(),
        "LogTailer must restart cleanly after swap failure"
    );
    assert!(
        app.workers.is_lan_running(),
        "idle LanNode must restart cleanly after swap failure"
    );
    assert!(
        app.updater.is_check_worker_alive(),
        "Updater check worker must restart cleanly after swap failure"
    );
    assert!(app.updater.drawer_open);
    match &app.updater.status {
        UpdateStatus::Error {
            can_retry,
            retry_info,
            is_rollback_failure,
            ..
        } => {
            assert!(*can_retry, "SwapFailed must allow Retry");
            assert!(retry_info.is_some());
            assert!(!*is_rollback_failure);
        }
        other => panic!("expected Error after SwapFailed, got {other:?}"),
    }

    // 2. Simulated LaunchFailed (retryable): verify recovery.
    app.updater.status = UpdateStatus::ReadyToInstall {
        info: info.clone(),
        staged: staged.clone(),
    };
    let ok = app.apply_update_with(&ctx, |_app, _staged| {
        Err(SelfUpdateError::LaunchFailed(
            "simulated spawn failure".into(),
        ))
    });
    assert!(!ok);
    assert!(!app.updater.install_in_progress());
    assert!(app.workers.is_tailer_running());
    assert!(app.workers.is_lan_running());

    // 3. Simulated RollbackFailed (!is_retryable()): verify Retry is suppressed AND exact paths shown.
    app.updater.status = UpdateStatus::ReadyToInstall {
        info: info.clone(),
        staged: staged.clone(),
    };
    let backup = temp.path().join("NemPoE2Companion.exe.old");
    let target = temp.path().join("NemPoE2Companion.exe");
    let backup_str = backup.display().to_string();
    let target_str = target.display().to_string();

    let ok = app.apply_update_with(&ctx, move |_app, _staged| {
        Err(SelfUpdateError::RollbackFailed {
            backup_path: backup,
            target_path: target,
            cause: "simulated rollback permission error".into(),
            additional_failures: Vec::new(),
        })
    });

    assert!(!ok);
    assert!(!app.updater.install_in_progress());
    assert!(app.workers.is_tailer_running());
    assert!(app.workers.is_lan_running());
    assert!(app.updater.drawer_open);
    match &app.updater.status {
        UpdateStatus::Error {
            message,
            can_retry,
            retry_info,
            is_rollback_failure,
            ..
        } => {
            assert!(
                !*can_retry,
                "Retry MUST be suppressed when !err.is_retryable() (RollbackFailed)"
            );
            assert!(retry_info.is_none());
            assert!(*is_rollback_failure);
            assert!(
                message.contains(&backup_str),
                "RollbackFailed message must include exact backup path: {message}"
            );
            assert!(
                message.contains(&target_str),
                "RollbackFailed message must include exact target path: {message}"
            );
        }
        other => panic!("expected Error after RollbackFailed, got {other:?}"),
    }

    // 4. Simulated success: releases workers, returns true.
    app.updater.status = UpdateStatus::ReadyToInstall { info, staged };
    let ok = app.apply_update_with(&ctx, |app_during_swap, _staged| {
        assert!(app_during_swap.updater.install_in_progress());
        assert!(!app_during_swap.workers.is_tailer_running());
        assert!(!app_during_swap.workers.is_lan_running());
        Ok(())
    });
    assert!(ok);
}

#[test]
fn extensionless_online_base_filter_loads_compiles_and_writes_in_tempdir() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app, _data_dir, poe2_dir) = build_isolated_app(&temp);

    let online_dir = poe2_dir.join("OnlineFilters");
    fs::create_dir_all(&online_dir).expect("create OnlineFilters");
    let extensionless = online_dir.join("LNvjELiB");
    fs::write(&extensionless, BUILTIN_BASELINE_FILTER).expect("write extensionless base filter");

    app.load_custom_base_filter_from_path(extensionless.clone());
    assert!(app.base_filter_error.is_none());
    assert!(app.compiled_filter.is_some());

    app.write_local_filter_now();
    let written = poe2_dir.join("Nem-CoOp-NeverSink.filter");
    assert!(
        written.is_file(),
        "compiled filter must be written into TempDir"
    );
}

#[test]
fn updater_release_parser_and_url_allowlist_target_nem_poe2_companion() {
    let valid = br###"{
        "tag_name": "v0.2.0",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/tag/v0.2.0",
        "body": "## Highlights\n- Co-Op filter polish."
    }"###;
    match parse_release_json(valid, "0.1.0").expect("parse valid release") {
        CheckResult::Available(info) => {
            assert_eq!(info.version, "0.2.0");
            assert_eq!(
                info.release_url,
                "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/tag/v0.2.0"
            );
        }
        other => panic!("expected Available, got {other:?}"),
    }

    assert_eq!(
        parse_release_json(valid, "0.2.0").expect("same version"),
        CheckResult::UpToDate
    );

    assert!(
        validate_allowed_url(
            "https://api.github.com/repos/Nemreaper/Nem-PoE2-Companion/releases/latest"
        )
        .is_ok()
    );
    assert!(
        validate_allowed_url("http://github.com/Nemreaper/Nem-PoE2-Companion/releases").is_err()
    );
    assert!(validate_allowed_url("https://evil.example/releases").is_err());
    assert!(
        validate_release_page_url(
            "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/tag/v0.2.0"
        )
        .is_ok()
    );
    assert!(
        validate_release_page_url("https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.2.0")
            .is_err()
    );
}

#[test]
fn startup_cleanup_zero_delay_removes_owned_old_binary_and_preserves_unrelated_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let install_dir = temp.path().join("install");
    let data_dir = temp.path().join("data");
    fs::create_dir_all(&install_dir).expect("create install_dir");
    fs::create_dir_all(&data_dir).expect("create data_dir");

    let exe_path = install_dir.join("NemPoE2Companion.exe");
    let owned_old = install_dir.join("NemPoE2Companion.exe.old");
    let unrelated_old = install_dir.join("notes.old");
    fs::write(&exe_path, b"MZcurrent").expect("write exe");
    fs::write(&owned_old, b"MZprevious").expect("write owned old");
    fs::write(&unrelated_old, b"keep me").expect("write unrelated");

    let cfg = poe2_companion_self_update_config(data_dir, None);
    let zero_delay = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::ZERO,
        max_delay: Duration::ZERO,
        cleanup_settle_delay: Duration::ZERO,
    };
    run_startup_cleanup_with(
        &cfg,
        TargetPlatform::Windows,
        &exe_path,
        std::process::id(),
        zero_delay,
        &RealFileOps,
    );

    assert!(!owned_old.exists(), "owned .exe.old should be cleaned up");
    assert!(
        unrelated_old.exists(),
        "unrelated notes.old MUST be preserved"
    );
}

#[test]
fn base_filter_path_persists_across_restart_and_refuses_silent_downgrade_when_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let online_dir = poe2_dir.join("OnlineFilters");
    fs::create_dir_all(&online_dir).expect("create OnlineFilters");
    let saved_base_path = online_dir.join("LNvjELiB");
    let custom_neversink = format!("# CUSTOM_NEVERSINK_MARKER_F4\n{BUILTIN_BASELINE_FILTER}");
    fs::write(&saved_base_path, &custom_neversink).expect("write custom NeverSink base");

    // 1. Load custom NeverSink base filter, verify persistence to state.json, and write filter.
    {
        let paths =
            AppPaths::with_roots(data_dir.clone(), Some(log_path.clone()), poe2_dir.clone());
        let lan_cfg = LanConfig::loopback_for_tests("TestHost", poe2_dir.clone());
        let ctx = egui::Context::default();
        let mut app = CompanionApp::new_with_config(
            &ctx,
            Some(data_dir.clone()),
            paths,
            lan_cfg,
            Duration::from_millis(15),
            false,
        );
        app.load_custom_base_filter_from_path(saved_base_path.clone());
        assert!(app.base_filter_error.is_none());
        assert_eq!(
            app.base_filter_path.as_deref(),
            Some(saved_base_path.as_path())
        );
        assert!(
            app.compiled_filter
                .as_ref()
                .expect("compiled")
                .content
                .contains("CUSTOM_NEVERSINK_MARKER_F4")
        );
        app.write_local_filter_now();
    }

    // 2. Restart app -> saved base filter path MUST reload automatically from state.json.
    {
        let paths =
            AppPaths::with_roots(data_dir.clone(), Some(log_path.clone()), poe2_dir.clone());
        let lan_cfg = LanConfig::loopback_for_tests("TestHost", poe2_dir.clone());
        let ctx = egui::Context::default();
        let app = CompanionApp::new_with_config(
            &ctx,
            Some(data_dir.clone()),
            paths,
            lan_cfg,
            Duration::from_millis(15),
            false,
        );
        assert_eq!(
            app.base_filter_path.as_deref(),
            Some(saved_base_path.as_path())
        );
        assert!(app.base_filter_error.is_none());
        assert!(
            app.compiled_filter
                .as_ref()
                .expect("compiled after reload")
                .content
                .contains("CUSTOM_NEVERSINK_MARKER_F4")
        );
    }

    // 3. Delete the saved base filter on disk and restart -> MUST warn loudly and
    //    NEVER silently downgrade to the small built-in baseline or overwrite NeverSink output!
    let written_filter = poe2_dir.join("Nem-CoOp-NeverSink.filter");
    let prior_output = fs::read_to_string(&written_filter).expect("prior output exists");
    assert!(prior_output.contains("CUSTOM_NEVERSINK_MARKER_F4"));

    fs::remove_file(&saved_base_path).expect("delete saved base filter");

    {
        let paths =
            AppPaths::with_roots(data_dir.clone(), Some(log_path.clone()), poe2_dir.clone());
        let lan_cfg = LanConfig::loopback_for_tests("TestHost", poe2_dir.clone());
        let ctx = egui::Context::default();
        let mut app = CompanionApp::new_with_config(
            &ctx,
            Some(data_dir.clone()),
            paths,
            lan_cfg,
            Duration::from_millis(15),
            false,
        );
        assert_eq!(
            app.base_filter_path.as_deref(),
            Some(saved_base_path.as_path())
        );
        assert!(
            app.base_filter_error.is_some(),
            "missing saved base filter MUST surface base_filter_error"
        );
        assert!(
            app.startup_notice.is_some(),
            "missing saved base filter MUST surface loud startup_notice banner"
        );
        assert!(
            app.compiled_filter.is_none(),
            "MUST NOT silently compile built-in baseline when saved base filter is missing"
        );

        // Attempting to write while saved base filter is missing must leave existing output intact.
        app.write_local_filter_now();
        let after_blocked_write =
            fs::read_to_string(&written_filter).expect("read existing filter");
        assert_eq!(
            after_blocked_write, prior_output,
            "existing NeverSink filter MUST NOT be overwritten with built-in baseline"
        );

        // Explicit user reset to built-in baseline clears the warning and compiles cleanly.
        app.reset_to_builtin_base_filter();
        assert!(app.base_filter_path.is_none());
        assert!(app.base_filter_error.is_none());
        assert!(app.compiled_filter.is_some());
    }
}

#[test]
fn joiner_retry_status_is_surfaced_and_cancel_stops_reconnect_loop() {
    use std::net::TcpListener;

    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app, _data_dir, _poe2_dir) = build_isolated_app(&temp);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind temp listener");
    let closed_addr = listener.local_addr().expect("addr");
    drop(listener);

    app.join_lan_host(closed_addr, "1234".to_string());
    assert!(app.lan_ui.joining);
    assert!(app.lan_ui.reconnecting_status.is_some());

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        app.poll_all();
        if app
            .lan_ui
            .reconnecting_status
            .as_deref()
            .is_some_and(|s| s.contains("attempt #"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        app.lan_ui
            .reconnecting_status
            .as_deref()
            .is_some_and(|s| s.contains("attempt #")),
        "expected Join UI to surface live Reconnecting attempt status, got: {:?}",
        app.lan_ui.reconnecting_status
    );

    // Clicking Cancel invokes disconnect_lan() and exits the retry state cleanly.
    app.disconnect_lan();
    assert!(!app.lan_ui.joining);
    assert!(app.lan_ui.reconnecting_status.is_none());
    assert!(app.lan_ui.connected_peer.is_none());
}

#[test]
fn chimes_plus_wav_populates_real_wav_attachments_writes_to_disk_and_syncs_over_lan() {
    use nem_poe2_filter::{COOP_SLOT1_WAV, COOP_SLOT2_WAV, FilterMode, SoundMode};

    let host_temp = tempfile::tempdir().expect("host tempdir");
    let joiner_temp = tempfile::tempdir().expect("joiner tempdir");
    let (_ctx_h, mut host_app, _hd, host_poe2_dir) = build_isolated_app(&host_temp);
    let (_ctx_j, mut joiner_app, _jd, joiner_poe2_dir) = build_isolated_app(&joiner_temp);

    host_app.filter_mode = FilterMode::CoOp;
    host_app.filter_sound_mode = SoundMode::ChimesPlusWav;
    host_app.recompile_preview_filter();

    let compiled = host_app
        .compiled_filter
        .as_ref()
        .expect("compiled Co-Op ChimesPlusWav filter");
    assert_eq!(compiled.wav_attachments.len(), 2);
    assert_eq!(compiled.wav_attachments[0].filename, COOP_SLOT1_WAV);
    assert_eq!(compiled.wav_attachments[1].filename, COOP_SLOT2_WAV);
    assert_eq!(&compiled.wav_attachments[0].bytes[0..4], b"RIFF");
    assert_eq!(&compiled.wav_attachments[1].bytes[0..4], b"RIFF");

    // 1. Local write installs both .filter and both nem_*.wav files side-by-side.
    host_app.write_local_filter_now();
    assert!(host_poe2_dir.join("Nem-CoOp-NeverSink.filter").is_file());
    assert!(host_poe2_dir.join(COOP_SLOT1_WAV).is_file());
    assert!(host_poe2_dir.join(COOP_SLOT2_WAV).is_file());

    // 2. End-to-end LAN push transfers both .filter and both nem_*.wav files to Joiner.
    host_app.start_lan_host(true);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline && host_app.lan_ui.host_tcp_addr.is_none() {
        host_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    let host_addr = host_app.lan_ui.host_tcp_addr.expect("host started");
    let pin = host_app.lan_ui.active_pin.clone().expect("host pin");

    joiner_app.join_lan_host(host_addr, pin);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline
        && (host_app.lan_ui.connected_peer.is_none() || joiner_app.lan_ui.connected_peer.is_none())
    {
        host_app.poll_all();
        joiner_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(host_app.lan_ui.connected_peer.is_some());
    assert!(joiner_app.lan_ui.connected_peer.is_some());

    host_app.push_filter_to_peer();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline && host_app.last_filter_sync_ack.is_none() {
        host_app.poll_all();
        joiner_app.poll_all();
        std::thread::sleep(Duration::from_millis(10));
    }
    let ack = host_app
        .last_filter_sync_ack
        .as_ref()
        .expect("received FilterSyncAck");
    assert!(ack.accepted, "WAV bundle ack must be accepted: {ack:?}");
    assert!(joiner_poe2_dir.join("Nem-CoOp-NeverSink.filter").is_file());
    assert!(joiner_poe2_dir.join(COOP_SLOT1_WAV).is_file());
    assert!(joiner_poe2_dir.join(COOP_SLOT2_WAV).is_file());
}

#[test]
fn theme_installs_complete_non_tofu_fonts_for_ui_and_monospace() {
    use eframe::egui::{Color32, FontDefinitions, FontFamily, FontId};
    use nem_poe2_window::theme::{build_font_definitions, install_theme};

    let defs = build_font_definitions();
    assert!(
        !defs.font_data.is_empty(),
        "FontDefinitions must contain non-empty font_data"
    );
    assert!(
        !defs
            .families
            .get(&FontFamily::Proportional)
            .map(|v| v.is_empty())
            .unwrap_or(true),
        "Proportional font family must be non-empty"
    );
    assert!(
        !defs
            .families
            .get(&FontFamily::Monospace)
            .map(|v| v.is_empty())
            .unwrap_or(true),
        "Monospace font family must be non-empty"
    );

    let prop_sample = "Nem PoE2 Companion · Lv 1–12 — Act 1 • Push .filter → OK ↔ 100%";
    let mono_sample = "\"movement speed\"|\"lightning\"|\"resist\" · — → OK";

    let ctx = egui::Context::default();
    install_theme(&ctx);

    let mut checked_glyphs = 0usize;
    let mut output =
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            ctx.fonts_mut(|fonts| {
            for (family_name, font_id, sample) in [
                ("Proportional", FontId::new(14.0, FontFamily::Proportional), prop_sample),
                ("Monospace", FontId::new(12.0, FontFamily::Monospace), mono_sample),
            ] {
                for ch in sample.chars().filter(|c| !c.is_whitespace()) {
                    assert!(
                        fonts.has_glyph(&font_id, ch),
                        "Missing {family_name} glyph for U+{:04X} ('{ch}') — would render as tofu",
                        ch as u32
                    );
                    checked_glyphs += 1;
                }

                let galley = fonts.layout_no_wrap(sample.to_string(), font_id, Color32::WHITE);
                assert!(
                    !galley.rows.is_empty(),
                    "{family_name} galley must have laid-out rows"
                );
                assert!(
                    galley.rect.width() > 0.0 && galley.rect.height() > 0.0,
                    "{family_name} galley must have positive dimensions: {:?}",
                    galley.rect
                );
                let laid_out_non_ws: usize = galley
                    .rows
                    .iter()
                    .flat_map(|r| r.glyphs.iter())
                    .filter(|g| !g.chr.is_whitespace())
                    .count();
                assert!(
                    laid_out_non_ws > 0,
                    "{family_name} galley must contain laid-out non-whitespace glyphs"
                );
            }
        });
        });
    output.textures_delta.clear();
    assert!(checked_glyphs > 40, "expected to verify >40 glyphs");

    // Negative control: an empty FontDefinitions has no glyphs and fails `has_glyph`.
    let empty_ctx = egui::Context::default();
    empty_ctx.set_fonts(FontDefinitions::empty());
    let mut empty_output = empty_ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.ctx().fonts_mut(|fonts| {
            assert!(
                !fonts.has_glyph(&FontId::proportional(14.0), 'A'),
                "empty FontDefinitions must report missing glyph for 'A'"
            );
        });
    });
    empty_output.textures_delta.clear();
}
