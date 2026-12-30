#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use nem_poe2_core::AppPaths;
use nem_poe2_window::app::{CompanionApp, parse_cli_args};
use nem_poe2_window::self_update::spawn_startup_cleanup;
use nem_poe2_window::self_update_config::{
    APP_DISPLAY_NAME, CURRENT_VERSION, default_data_dir, poe2_companion_self_update_config,
};
use nem_poe2_window::theme::window_icon_data;
use nem_poe2_window::window_mode::{
    FULL_DEFAULT_HEIGHT, FULL_DEFAULT_WIDTH, FULL_MIN_HEIGHT, FULL_MIN_WIDTH,
};

fn main() -> eframe::Result {
    let cli = parse_cli_args(std::env::args().skip(1));
    if cli.show_version {
        println!("NemPoE2Companion {CURRENT_VERSION}");
        return Ok(());
    }

    let mut paths = AppPaths::resolve_default();
    paths.data_dir = cli.data_dir.clone().unwrap_or_else(default_data_dir);

    let update_config =
        poe2_companion_self_update_config(paths.data_dir.clone(), cli.data_dir.as_deref());
    spawn_startup_cleanup(update_config);

    let [init_w, init_h] = cli
        .initial_size
        .unwrap_or([FULL_DEFAULT_WIDTH, FULL_DEFAULT_HEIGHT]);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_DISPLAY_NAME)
            .with_inner_size([init_w, init_h])
            .with_min_inner_size([FULL_MIN_WIDTH, FULL_MIN_HEIGHT])
            .with_icon(window_icon_data()),
        ..Default::default()
    };

    eframe::run_native(
        APP_DISPLAY_NAME,
        options,
        Box::new(move |cc| {
            let mut app = CompanionApp::new(&cc.egui_ctx, cli.data_dir.clone(), paths);
            app.apply_startup_overrides(&cli);
            Ok(Box::new(app))
        }),
    )
}
