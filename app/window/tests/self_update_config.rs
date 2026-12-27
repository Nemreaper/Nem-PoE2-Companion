use std::path::Path;

use nem_poe2_window::self_update::{TargetPlatform, validate_asset_hop0_url};
use nem_poe2_window::self_update_config::{
    APP_DISPLAY_NAME, CURRENT_VERSION, DATA_DIR_NAME, REPO_NAME, build_relaunch_args,
    default_data_dir, poe2_companion_self_update_config,
};

#[test]
fn self_update_config_matches_nem_poe2_companion_contract() {
    let temp = tempfile::tempdir().expect("tempdir");
    let cfg = poe2_companion_self_update_config(temp.path().to_path_buf(), None);

    assert_eq!(cfg.repo_name, REPO_NAME);
    assert_eq!(cfg.repo_name, "Nem-PoE2-Companion");
    assert_eq!(cfg.app_display_name, APP_DISPLAY_NAME);
    assert_eq!(cfg.app_display_name, "Nem PoE2 Companion");
    assert_eq!(
        cfg.windows_zip_pattern,
        "Nem-PoE2-Companion-v{version}-windows-x64.zip"
    );
    assert_eq!(
        cfg.macos_zip_pattern,
        "Nem-PoE2-Companion-v{version}-macos-universal.zip"
    );
    assert_eq!(cfg.windows_primary_exe, "NemPoE2Companion.exe");
    assert!(cfg.windows_companion_exes.is_empty());
    assert_eq!(cfg.macos_app_bundle, "Nem PoE2 Companion.app");
    assert_eq!(cfg.macos_primary_exe, "NemPoE2Companion");
    assert_eq!(cfg.data_dir, temp.path());
    assert_eq!(
        cfg.user_agent,
        format!("Nem-PoE2-Companion/{CURRENT_VERSION}")
    );
    assert!(cfg.relaunch_args.is_empty());
}

#[test]
fn expected_asset_names_and_hop0_urls_match_release_layout() {
    let temp = tempfile::tempdir().expect("tempdir");
    let cfg = poe2_companion_self_update_config(temp.path().to_path_buf(), None);

    let win_asset = cfg
        .expected_asset_name(TargetPlatform::Windows, "0.2.0")
        .expect("windows asset name");
    assert_eq!(win_asset, "Nem-PoE2-Companion-v0.2.0-windows-x64.zip");

    let mac_asset = cfg
        .expected_asset_name(TargetPlatform::MacOs, "0.2.0")
        .expect("macos asset name");
    assert_eq!(mac_asset, "Nem-PoE2-Companion-v0.2.0-macos-universal.zip");

    assert_eq!(
        cfg.expected_asset_name(TargetPlatform::Other, "0.2.0"),
        None
    );

    let hop0 = cfg.hop0_asset_url("0.2.0", &win_asset);
    assert_eq!(
        hop0,
        "https://github.com/Nemreaper/Nem-PoE2-Companion/releases/download/v0.2.0/Nem-PoE2-Companion-v0.2.0-windows-x64.zip"
    );

    validate_asset_hop0_url(&hop0, cfg.repo_name, "0.2.0", &win_asset)
        .expect("canonical hop-0 URL must pass verification");
}

#[test]
fn relaunch_args_absolutize_relative_data_dir() {
    let relative = Path::new("relative-poe2-data");
    let args = build_relaunch_args(Some(relative));
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], "--data-dir");
    let resolved = Path::new(&args[1]);
    assert!(
        resolved.is_absolute(),
        "expected absolute path, got: {}",
        args[1]
    );
    assert!(resolved.ends_with("relative-poe2-data"));

    let temp = tempfile::tempdir().expect("tempdir");
    let cfg = poe2_companion_self_update_config(temp.path().to_path_buf(), Some(relative));
    assert_eq!(cfg.relaunch_args, args);
}

#[test]
fn default_data_dir_ends_with_nem_poe2_companion() {
    let dir = default_data_dir();
    assert_eq!(
        dir.file_name().and_then(|s| s.to_str()),
        Some(DATA_DIR_NAME)
    );
}
