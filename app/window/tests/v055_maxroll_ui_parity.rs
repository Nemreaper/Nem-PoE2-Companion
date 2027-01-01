//! Headless UI verification tests for `v0.5.5` Maxroll importer UI touchpoints:
//! - `WS II` weapon set badge on Tab 1 skill cards (`F2`)
//! - `SOCKETED:` runes/soul cores on Tab 3 equipped item cards via reference gear load (`F13`)
//! - Maxroll import warnings banner surfacing (`F16`)

use std::time::Duration;

use eframe::egui::{self, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{
    AppPaths, EquippedSlot, MaxrollImportReceipt, parse_maxroll_planner_json_with_warnings,
};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::tabs::render_full_shell;

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let ctx = egui::Context::default();
    let paths = AppPaths {
        data_dir: temp.path().join("data"),
        poe2_user_dir: temp.path().join("poe2"),
        client_log_path: None,
    };
    let app = CompanionApp::new_with_config(&ctx, None, paths, Duration::from_secs(60), false);
    (ctx, app)
}

fn collect_texts_from_shape(shape: &Shape, out: &mut Vec<String>) {
    match shape {
        Shape::Text(ts) => {
            out.push(ts.galley.text().to_string());
        }
        Shape::Vec(list) => {
            for s in list {
                collect_texts_from_shape(s, out);
            }
        }
        _ => {}
    }
}

fn render_collect_texts(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        render_full_shell(app, ui);
    });
    out.textures_delta.clear();
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        collect_texts_from_shape(&clipped.shape, &mut texts);
    }
    texts
}

#[test]
fn v055_ui_renders_weapon_set_badge_socketed_runes_and_maxroll_warning_banner() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    let data = serde_json::json!({
        "activeProfile": 0,
        "items": {
            "1": {
                "base": "Seaglass Spear",
                "ilvl": 60,
                "rarity": "rare",
                "name": "Storm Fang",
                "sockets": ["Metadata/Items/SoulCores/RuneLightningGreater"],
                "stats": {
                    "implicit": {},
                    "explicit": {
                        "local_minimum_added_physical_damage": 12,
                        "local_maximum_added_physical_damage": 24
                    }
                }
            }
        },
        "profiles": [{
            "name": "Maps",
            "buildMetadata": { "minLevel": 60 },
            "widgetNotes": {
                "skills": { "root": { "children": [{ "type": "paragraph", "children": [{ "type": "text", "text": "Use Weapon Set 2 for bossing." }] }] } }
            },
            "passives": { "active": 0, "variants": [] },
            "skills": {
                "step": 0,
                "steps": [{
                    "name": "Set 1",
                    "skills": [{
                        "weaponSet": 2,
                        "gems": [
                            { "id": "Metadata/Items/Gems/SkillGemLightningSpear" },
                            { "id": "Metadata/Items/Gems/SupportGemMartialTempo" }
                        ]
                    }]
                }]
            },
            "equipment": {
                "active": 0,
                "variants": [{
                    "name": "Set 1",
                    "items": { "Weapon": 1 },
                    "priority": {
                        "Weapon": {
                            "required": [{ "id": "local_physical_damage_+%", "rank": 0 }],
                            "optional": []
                        }
                    }
                }]
            }
        }]
    });
    let env = serde_json::json!({
        "id": "ui_parity",
        "name": "UI Parity Amazon",
        "class": "Huntress1",
        "data": serde_json::to_string(&data).unwrap()
    });

    let parsed = parse_maxroll_planner_json_with_warnings(&env.to_string(), None, None)
        .expect("parse ui parity build");
    let receipt = MaxrollImportReceipt {
        pack: parsed.pack,
        source_url: "https://maxroll.gg/poe2/planner/ui_parity".to_string(),
        from_cache: false,
        cache_ttl_secs: 300,
        warnings: parsed.warnings,
    };
    assert!(!receipt.warnings.is_empty());

    let (build_id, _fx) = app.session.register_imported_build(receipt.pack, false);
    app.select_build_and_sync(build_id);
    app.startup_notice = Some(format!(
        "Maxroll import warnings ({}): {}",
        receipt.warnings.len(),
        receipt.warnings.join(" | ")
    ));

    // Load Maxroll reference gear onto the Paper Doll (preserving socketed_items!).
    let loaded = app.apply_load_pob2_reference_gear(false);
    assert_eq!(loaded, 1);

    let size = Vec2::new(1280.0, 820.0);

    // Tab 1: renders WS II badge AND warning banner!
    app.active_tab = AppTab::LevelingGuide;
    let _ = render_collect_texts(&ctx, &mut app, size);
    let tab1_texts = render_collect_texts(&ctx, &mut app, size);
    assert!(
        tab1_texts.iter().any(|t| t.contains("WS II")),
        "F2 UI: Tab 1 must render WS II badge on weaponSet=2 skill card"
    );
    assert!(
        tab1_texts
            .iter()
            .any(|t| t.contains("Maxroll import warnings")),
        "F16 UI: warning banner must render visibly when receipt has warnings"
    );

    // Tab 3: renders SOCKETED: Greater Lightning Rune on equipped weapon card!
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;
    let _ = render_collect_texts(&ctx, &mut app, size);
    let tab3_texts = render_collect_texts(&ctx, &mut app, size);
    assert!(
        tab3_texts
            .iter()
            .any(|t| t.contains("SOCKETED: Greater Lightning Rune")),
        "F13 UI: Tab 3 equipped item card must render socketed runes/soul cores, got: {tab3_texts:?}"
    );
}
