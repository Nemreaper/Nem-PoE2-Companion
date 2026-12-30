use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui::{self, Pos2, Vec2, ViewportCommand, WindowLevel};
use nem_poe2_core::{AppPaths, SessionEvent, load_session};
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
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir.clone()),
        paths,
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
    assert!(app.updater.is_check_worker_alive());

    // Mutate session + window geometry before update so we can assert atomic flush BEFORE swap.
    let active_id = app.session.active_build_id.clone();
    app.dispatch_session_event(SessionEvent::ToggleBuildBonus {
        build_id: active_id.clone(),
        bonus_id: "b1".to_string(),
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
            !app_during_swap.updater.is_check_worker_alive(),
            "Updater check worker MUST be dropped strictly before swap"
        );

        // Both state.json and window_state.json must already be flushed on disk before swap.
        let flushed_session = load_session(&data_dir_check)
            .expect("load flushed state.json")
            .expect("state.json must exist before swap");
        assert!(flushed_session.is_build_bonus_claimed(&active_id, "b1"));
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
        app.updater.is_check_worker_alive(),
        "Updater check worker must restart cleanly after swap failure"
    );
    let err_btn = app
        .updater
        .stationary_button()
        .expect("stationary button must remain visible on retryable error");
    assert!(err_btn.is_error);
    assert!(err_btn.enabled);
    assert_eq!(err_btn.label, "Retry Update");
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
    let rollback_btn = app
        .updater
        .stationary_button()
        .expect("stationary button must show non-retryable error state");
    assert!(rollback_btn.is_error);
    assert!(
        rollback_btn.enabled,
        "non-retryable error button remains clickable to re-check for updates"
    );
    assert_eq!(rollback_btn.label, "Update Failed");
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
        Ok(())
    });
    assert!(ok);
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
fn stationary_update_button_triggers_in_place_update_without_dropdown_or_github_option() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app, _, _) = build_isolated_app(&temp);

    // Idle / UpToDate: stationary button is hidden.
    assert!(app.updater.stationary_button().is_none());

    // Available: single stationary "Update v0.2.0" button, enabled, non-error.
    let info = sample_release_info();
    app.updater.status = UpdateStatus::Available(info.clone());
    let btn = app
        .updater
        .stationary_button()
        .expect("stationary button visible when Available");
    assert_eq!(btn.label, "Update v0.2.0");
    assert!(btn.enabled);
    assert!(!btn.is_error);
    assert!(!btn.tooltip.to_ascii_lowercase().contains("github"));

    // Render full shell at standard width to verify stationary top-bar render doesn't panic.
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1280.0, 720.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(&mut app, ui);
    });
    out.textures_delta.clear();

    // Downloading / Verifying / Installing: stationary button is disabled to block double-clicks.
    app.updater.status = UpdateStatus::Downloading {
        info: info.clone(),
        progress: nem_poe2_window::self_update::DownloadProgress {
            downloaded_bytes: 50,
            total_bytes: Some(100),
        },
    };
    let dl_btn = app.updater.stationary_button().expect("downloading button");
    assert_eq!(dl_btn.label, "Updating 50%...");
    assert!(!dl_btn.enabled);
    assert!(!dl_btn.is_error);

    app.updater.status = UpdateStatus::Verifying { info: info.clone() };
    let ver_btn = app.updater.stationary_button().expect("verifying button");
    assert_eq!(ver_btn.label, "Verifying...");
    assert!(!ver_btn.enabled);

    app.updater.status = UpdateStatus::Installing { info: info.clone() };
    let inst_btn = app.updater.stationary_button().expect("installing button");
    assert_eq!(inst_btn.label, "Installing...");
    assert!(!inst_btn.enabled);

    // ReadyToInstall: stationary "Install v0.2.0" button, enabled.
    let staged = sample_staged_update(temp.path());
    app.updater.status = UpdateStatus::ReadyToInstall {
        info: info.clone(),
        staged,
    };
    let ready_btn = app.updater.stationary_button().expect("ready button");
    assert_eq!(ready_btn.label, "Install v0.2.0");
    assert!(ready_btn.enabled);
    assert!(!ready_btn.is_error);

    // Clicking / triggering in-place update on a ReadOnly install transitions directly to
    // stationary error state (no GitHub dropdown or external link).
    app.updater.status = UpdateStatus::Available(info);
    app.updater
        .set_capability_for_test(InstallCapability::ReadOnly(
            "Install folder is read-only.".to_string(),
        ));
    app.trigger_in_place_update(&ctx);
    let ro_btn = app
        .updater
        .stationary_button()
        .expect("readonly error button");
    assert_eq!(ro_btn.label, "Update Failed");
    assert!(ro_btn.enabled);
    assert!(ro_btn.is_error);
    assert!(ro_btn.tooltip.contains("Install folder is read-only."));
    assert!(!ro_btn.tooltip.to_ascii_lowercase().contains("github"));

    app.release_background_workers();
}

fn collect_painted_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut out = Vec::new();
    for clipped in shapes {
        collect_shape_text(&clipped.shape, &mut out);
    }
    out
}

fn collect_shape_text(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(text_shape) => {
            out.push(text_shape.galley.job.text.clone());
        }
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                collect_shape_text(child, out);
            }
        }
        _ => {}
    }
}

#[test]
fn deferred_install_paints_installing_frame_before_running_synchronous_swap() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app, _, _) = build_isolated_app(&temp);

    let info = sample_release_info();
    let staged = sample_staged_update(temp.path());
    app.updater.status = UpdateStatus::ReadyToInstall { info, staged };

    // Arming deferred install transitions to Installing... without running the swap yet.
    assert!(app.request_deferred_install(&ctx));
    assert!(app.updater.install_in_progress());
    assert!(app.updater.has_deferred_install());
    assert_eq!(
        app.updater
            .stationary_button()
            .expect("installing button")
            .label,
        "Installing..."
    );

    // Before the Installing... frame has painted, run_deferred_install_with is a no-op.
    let swap_ran = Arc::new(AtomicBool::new(false));
    let swap_flag = Arc::clone(&swap_ran);
    assert!(!app.run_deferred_install_with(&ctx, move |_app, _staged| {
        swap_flag.store(true, Ordering::Release);
        Ok(())
    }));
    assert!(
        !swap_ran.load(Ordering::Acquire),
        "synchronous swap must NOT run before Installing... has painted"
    );

    // Paint 1 frame and confirm "Installing..." is visibly drawn.
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1280.0, 720.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(&mut app, ui);
    });
    let painted = collect_painted_text(&out.shapes);
    out.textures_delta.clear();
    assert!(
        painted.iter().any(|t| t.contains("Installing...")),
        "expected Installing... to paint before swap; painted={painted:?}"
    );

    // After the painted frame, mark painted and verify the next frame executes the swap.
    app.updater.mark_deferred_install_painted();
    let swap_flag2 = Arc::clone(&swap_ran);
    assert!(app.run_deferred_install_with(&ctx, move |_app, _staged| {
        swap_flag2.store(true, Ordering::Release);
        Ok(())
    }));
    assert!(
        swap_ran.load(Ordering::Acquire),
        "synchronous swap must run on the frame after Installing... painted"
    );
    assert!(!app.updater.has_deferred_install());
}

#[test]
fn rollback_failed_renders_persistent_visible_manual_restore_banner_naming_backup_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app, _, _) = build_isolated_app(&temp);

    let info = sample_release_info();
    let staged = sample_staged_update(temp.path());
    app.updater.status = UpdateStatus::ReadyToInstall { info, staged };

    let backup = temp.path().join("NemPoE2Companion.exe.old");
    let target = temp.path().join("NemPoE2Companion.exe");
    let ok = app.apply_update_with(&ctx, move |_app, _staged| {
        Err(SelfUpdateError::RollbackFailed {
            backup_path: backup,
            target_path: target,
            cause: "simulated rollback permission error".into(),
            additional_failures: Vec::new(),
        })
    });
    assert!(!ok);
    assert!(app.updater.rollback_failure_message().is_some());

    // Render full shell with zero hover input and confirm manual-restore text is visibly painted.
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1280.0, 720.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(&mut app, ui);
    });
    let painted = collect_painted_text(&out.shapes);
    out.textures_delta.clear();

    assert!(
        painted
            .iter()
            .any(|t| t.contains("MANUAL RESTORE REQUIRED")),
        "expected persistent MANUAL RESTORE REQUIRED heading in painted shapes"
    );
    assert!(
        painted
            .iter()
            .any(|t| t.contains("NemPoE2Companion.exe.old")),
        "expected exact .old backup filename in persistent painted banner"
    );

    app.release_background_workers();
}

#[test]
fn non_retryable_update_error_allows_recheck_without_restart() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app, _, _) = build_isolated_app(&temp);

    // Put updater into a non-retryable ReadOnly error state.
    let info = sample_release_info();
    app.updater.status = UpdateStatus::Available(info);
    app.updater
        .set_capability_for_test(InstallCapability::ReadOnly(
            "Install folder is read-only.".to_string(),
        ));
    app.trigger_in_place_update(&ctx);
    assert!(matches!(
        app.updater.status,
        UpdateStatus::Error {
            can_retry: false,
            ..
        }
    ));

    // Clicking the stationary control (or Settings Check Updates) triggers a fresh manual check
    // without requiring an app restart.
    app.trigger_in_place_update(&ctx);
    assert!(
        matches!(app.updater.status, UpdateStatus::Checking { manual: true }),
        "expected non-retryable error to allow manual re-check, got {:?}",
        app.updater.status
    );

    app.release_background_workers();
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
