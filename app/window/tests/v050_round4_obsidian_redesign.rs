//! Regression & design-contract tests locking the Approved C2 Forged Skill Gem Icon
//! and Locked Round 4 Nem-Obsidian Orange UI Redesign (`v0.5.0`).

use std::fs;
use std::path::Path;
use std::time::Duration;

use eframe::egui::{self, Color32, Pos2, RawInput, Rect, Vec2};
use nem_poe2_core::{
    AppPaths, EquippedSlot, GearSlot, GearSlotPriority, MAX_BUILD_PRIORITY_STATS, Trade2Status,
};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::gear_doll::{PAPER_DOLL_STAGE_BG, compute_paper_doll_layout};
use nem_poe2_window::paper_doll_icons::{PaperDollIconKey, decode_empty_paper_doll_color_image};
use nem_poe2_window::tabs::TOPBAR_HEIGHT;
use nem_poe2_window::theme::{
    self, APP_ICON_PNG_BYTES, BG_BASE, BG_CHIP, BG_ELEVATED, BG_INPUT, BG_OBSIDIAN,
    BG_PANEL_HEADER, BG_PLATE, BG_PLATE_ALT, BG_PLATE_HI, BG_STAGE, BG_SURFACE, BG_TOPBAR, BG_VOID,
    BG_WELL, BORDER, BORDER_HI, BORDER_STRONG, BORDER_SUBTLE, BRAND, BRAND_SOFT, BRONZE, INK,
    INK_BODY, INK_DIM, INK_MUTED, INK_ON_BRAND, INK_SECONDARY, MIN_FONT_SIZE,
    WINDOW_ICON_RGBA_BYTES, WINDOW_ICON_SIZE, is_achromatic, window_icon_data,
};
use nem_poe2_window::tree_canvas::{place_callout_pill_avoiding_obstacles, rect_intersects_circle};

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2_user");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    fs::create_dir_all(&poe2_dir).expect("create poe2_dir");
    fs::write(&log_path, "").expect("create Client.txt");

    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path), poe2_dir);
    let ctx = egui::Context::default();
    let app = CompanionApp::new_with_config(
        &ctx,
        Some(data_dir),
        paths,
        Duration::from_millis(20),
        false,
    );
    (ctx, app)
}

fn collect_bounds_and_rects(
    shape: &egui::Shape,
    clip_rect: Rect,
    max_right: &mut f32,
    rects: &mut Vec<(Rect, Color32)>,
    texts: &mut Vec<(String, Rect)>,
) {
    match shape {
        egui::Shape::Vec(children) => {
            for child in children {
                collect_bounds_and_rects(child, clip_rect, max_right, rects, texts);
            }
        }
        egui::Shape::Noop => {}
        egui::Shape::Text(t) => {
            let r = shape.visual_bounding_rect().intersect(clip_rect);
            if r.is_finite() && r.width() > 0.0 && r.height() > 0.0 {
                *max_right = max_right.max(r.max.x);
                let s = t.galley.text();
                if !s.is_empty() {
                    texts.push((s.to_string(), r));
                }
            }
        }
        egui::Shape::Rect(rs) => {
            let r = shape.visual_bounding_rect().intersect(clip_rect);
            if r.is_finite() && r.width() > 0.0 && r.height() > 0.0 {
                *max_right = max_right.max(r.max.x);
                rects.push((rs.rect, rs.fill));
            }
        }
        other => {
            let r = other.visual_bounding_rect().intersect(clip_rect);
            if r.is_finite() && r.width() > 0.0 && r.height() > 0.0 {
                *max_right = max_right.max(r.max.x);
            }
        }
    }
}

type RenderPassOutput = (f32, Vec<(Rect, Color32)>, Vec<(String, Rect)>);

fn render_pass(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2) -> RenderPassOutput {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_full_shell(app, ui);
            nem_poe2_window::modals::render_campaign_bonuses_drawer(app, ctx);
        },
    );
    let mut max_right = 0.0_f32;
    let mut rects = Vec::new();
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_bounds_and_rects(
            &clipped.shape,
            clipped.clip_rect,
            &mut max_right,
            &mut rects,
            &mut texts,
        );
    }
    output.textures_delta.clear();
    (max_right, rects, texts)
}

#[test]
fn round4_nem_obsidian_neutral_ladder_topbar_height_and_brand_tokens_are_locked() {
    let neutrals: [(&str, Color32); 23] = [
        ("BG_VOID", BG_VOID),
        ("BG_WELL", BG_WELL),
        ("BG_BASE", BG_BASE),
        ("BG_INPUT", BG_INPUT),
        ("BG_TOPBAR", BG_TOPBAR),
        ("BG_OBSIDIAN", BG_OBSIDIAN),
        ("BG_STAGE", BG_STAGE),
        ("BG_PLATE_ALT", BG_PLATE_ALT),
        ("BG_PLATE", BG_PLATE),
        ("BG_PANEL_HEADER", BG_PANEL_HEADER),
        ("BG_ELEVATED", BG_ELEVATED),
        ("BG_PLATE_HI", BG_PLATE_HI),
        ("BG_SURFACE", BG_SURFACE),
        ("BG_CHIP", BG_CHIP),
        ("BORDER_SUBTLE", BORDER_SUBTLE),
        ("BORDER", BORDER),
        ("BORDER_STRONG", BORDER_STRONG),
        ("BORDER_HI", BORDER_HI),
        ("INK", INK),
        ("INK_BODY", INK_BODY),
        ("INK_SECONDARY", INK_SECONDARY),
        ("INK_MUTED", INK_MUTED),
        ("INK_DIM", INK_DIM),
    ];

    for (name, col) in neutrals {
        assert!(
            is_achromatic(col),
            "Nem-Obsidian neutral token {name} must be strictly achromatic (R==G==B), got {col:?}"
        );
    }

    assert_eq!(BRAND, Color32::from_rgb(0xFF, 0x6A, 0x00));
    assert_eq!(INK_ON_BRAND, Color32::from_rgb(0x0B, 0x0B, 0x0B));
    assert_eq!(BRONZE, Color32::from_rgb(0xE0, 0x95, 0x48));
    assert_eq!(BRAND_SOFT, Color32::from_rgb(0x26, 0x18, 0x10));
    assert_eq!(TOPBAR_HEIGHT, 52.0);
    assert_eq!(MIN_FONT_SIZE, 12.0);
    assert!(is_achromatic(PAPER_DOLL_STAGE_BG));
}

#[test]
fn c2_forged_skill_gem_icon_assets_decode_cleanly_and_have_valid_rgba_dimensions() {
    // 256x256 PNG master embedded for 28x28 top-left header chrome.
    let img = eframe::icon_data::from_png_bytes(APP_ICON_PNG_BYTES)
        .expect("embedded C2 AppIcon.png must decode cleanly");
    assert_eq!(img.width, 256);
    assert_eq!(img.height, 256);
    let opaque_amethyst_pixels = img
        .rgba
        .chunks_exact(4)
        .filter(|p| {
            p[3] > 200
                && p[2] > 180
                && p[0] > 110
                && p[2] > p[1].saturating_add(40)
                && p[0] > p[1].saturating_add(20)
        })
        .count();
    assert!(
        opaque_amethyst_pixels >= 100,
        "Vaal Amethyst (#A855F7) AppIcon.png must contain amethyst-purple core pixels (got {opaque_amethyst_pixels})"
    );

    // 64x64 RGBA master embedded for Windows taskbar / viewport IconData.
    assert_eq!(
        WINDOW_ICON_RGBA_BYTES.len(),
        (WINDOW_ICON_SIZE * WINDOW_ICON_SIZE * 4) as usize
    );
    let icon_data = window_icon_data();
    assert_eq!(icon_data.width, 64);
    assert_eq!(icon_data.height, 64);
    assert_eq!(icon_data.rgba.len(), 64 * 64 * 4);
    assert!(icon_data.rgba.chunks_exact(4).any(|px| px[3] > 200));

    // Also verify theme::load_brand_icon_texture succeeds inside an egui Context.
    let ctx = egui::Context::default();
    let tex = theme::load_brand_icon_texture(&ctx).expect("brand icon texture must upload");
    assert_eq!(tex.resolution(), [256, 256]);
}

#[test]
fn empty_paper_doll_icons_are_neutralized_to_warm_forged_gunmetal_with_zero_blue_cast() {
    for key in PaperDollIconKey::ALL {
        let img = decode_empty_paper_doll_color_image(key.png_bytes(false))
            .unwrap_or_else(|err| panic!("empty paper-doll icon {key:?} must decode: {err}"));
        let mut non_transparent = 0usize;
        for px in img.pixels() {
            if px.a() > 24 {
                non_transparent += 1;
                assert!(
                    px.r() >= px.g() && px.g() >= px.b(),
                    "empty icon {key:?} must carry warm forged gunmetal (R>=G>=B, zero blue tint), found {px:?}"
                );
            }
        }
        assert!(
            non_transparent > 10,
            "empty icon {key:?} must have visible silhouette pixels"
        );
    }
}

#[test]
fn round4_tabs_drawer_trade2_use_checkboxes_and_responsive_scale_hold_at_1080p_and_1280x820() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4); // Act 3 (Lv 33-45)

    // 1. Verify zero overflow across Tabs 1, 2, 3 and Act Bonuses Drawer at 1920x1080 and 1280x820.
    for size in [Vec2::new(1920.0, 1080.0), Vec2::new(1280.0, 820.0)] {
        for tab in [
            AppTab::LevelingGuide,
            AppTab::PassiveTree,
            AppTab::GearAndTrade,
        ] {
            app.active_tab = tab;
            app.bonus_drawer_open = false;
            let _ = render_pass(&ctx, &mut app, size);
            let (max_r, rects, texts) = render_pass(&ctx, &mut app, size);
            assert!(
                max_r <= size.x + 0.5,
                "Tab {tab:?} overflowed {size:?}: max_right={max_r:.2}"
            );

            // Verify 52px TopBar renders cleanly in y=0..52 and Left Rail starts strictly below y>=52!
            let title_rect = texts
                .iter()
                .find(|(t, _)| t == "PoE2")
                .map(|(_, r)| *r)
                .expect("52px topbar brand title 'PoE2' must render visibly");
            assert!(
                title_rect.bottom() <= TOPBAR_HEIGHT,
                "topbar title must sit strictly inside y=0..52 (got {title_rect:?})"
            );
            let rail_title_rect = texts
                .iter()
                .find(|(t, _)| t == "Deadeye")
                .map(|(_, r)| *r)
                .expect("Left Command Rail title 'Deadeye' must render visibly");
            assert!(
                rail_title_rect.top() >= TOPBAR_HEIGHT,
                "Left Command Rail must render strictly below 52px topbar (got {rail_title_rect:?})"
            );

            // Topbar must not paint any legacy cyan/purple 5-color rainbow strip at y=0..3.
            let rainbow_strip = rects.iter().any(|(r, fill)| {
                r.top() <= 3.0
                    && r.height() <= 4.0
                    && (*fill == Color32::from_rgb(0x4C, 0xAF, 0xF0)
                        || *fill == Color32::from_rgb(0x9C, 0x6A, 0xDE))
            });
            assert!(
                !rainbow_strip,
                "legacy 5-color rainbow top bar must stay completely removed"
            );

            if tab == AppTab::GearAndTrade {
                let stage_rect = rects
                    .iter()
                    .filter(|(r, fill)| {
                        *fill == PAPER_DOLL_STAGE_BG && r.width() >= 440.0 && r.height() >= 340.0
                    })
                    .max_by(|a, b| {
                        (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height()))
                    })
                    .map(|(r, _)| *r)
                    .expect("Paper Doll stage rect on Tab 3");
                let layout = compute_paper_doll_layout(stage_rect, app.active_weapon_set());
                if size.x >= 1900.0 {
                    assert!(
                        layout.scale >= 1.0,
                        "Paper Doll scale at 1920x1080 must be >= 1.0 (got {:.3})",
                        layout.scale
                    );
                } else {
                    assert!(
                        layout.scale >= 0.78,
                        "Paper Doll scale at 1280x820 must be >= 0.78 (got {:.3})",
                        layout.scale
                    );
                }
                assert!(texts.iter().any(|(t, _)| t == "Find Upgrade on Trade2"));
                assert!(texts.iter().any(|(t, _)| t.starts_with("Instant Buyout:")));
                // Verify [Set I | Set II] renders strictly left-to-right!
                let set1_r = texts
                    .iter()
                    .find(|(t, _)| t == "Set I")
                    .map(|(_, r)| *r)
                    .expect("Set I button");
                let set2_r = texts
                    .iter()
                    .find(|(t, _)| t == "Set II")
                    .map(|(_, r)| *r)
                    .expect("Set II button");
                assert!(
                    set1_r.left() < set2_r.left(),
                    "[Set I | Set II] must render left-to-right (Set I={set1_r:?}, Set II={set2_r:?})"
                );
            }
        }

        // Act Bonuses Drawer at both viewports.
        app.active_tab = AppTab::LevelingGuide;
        app.bonus_drawer_open = true;
        let _ = render_pass(&ctx, &mut app, size);
        let (max_r, _, texts) = render_pass(&ctx, &mut app, size);
        assert!(
            max_r <= size.x + 0.5,
            "Act Bonuses drawer overflowed {size:?}: max_right={max_r:.2}"
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.contains("Campaign Permanent Bonuses"))
        );
        assert!(texts.iter().any(|(t, _)| t.contains("/16 completed")));
    }

    // 2. Verify interactive USE stat priority toggles update Trade2 query stat count.
    let slot = EquippedSlot::Weapon;
    let plan_before = app.build_trade2_plan_for_equipped_slot(slot);
    assert!(
        !plan_before.mapped_stats.is_empty(),
        "default Trade2 plan for Weapon must include checked priority stats"
    );
    app.toggle_trade2_stat_included(slot, 0, 6);
    assert!(!app.is_trade2_stat_included(slot, 0));
    let plan_after = app.build_trade2_plan_for_equipped_slot(slot);
    assert!(
        plan_after.mapped_stats.len() < plan_before.mapped_stats.len(),
        "unchecking #1 USE priority stat must remove it from Trade2 plan ({} -> {})",
        plan_before.mapped_stats.len(),
        plan_after.mapped_stats.len()
    );

    // 3. Verify Instant Buyout toggle flips Trade2Status cleanly.
    let initial_status = app.session.trade2_settings.status;
    app.toggle_trade2_instant_buyout_only();
    assert_ne!(app.session.trade2_settings.status, initial_status);
    assert!(matches!(
        app.session.trade2_settings.status,
        Trade2Status::Securable | Trade2Status::Online
    ));

    app.release_background_workers();
}

/// Helper: scans `line` for occurrences of `needle` followed by a numeric literal and returns
/// all parsed `f32` values found immediately after `needle`.
fn extract_numeric_args_after(line: &str, needle: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(pos) = rest.find(needle) {
        let after = &rest[pos + needle.len()..];
        let trimmed = after.trim_start();
        let num_len = trimmed
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        if num_len > 0
            && let Ok(val) = trimmed[..num_len].parse::<f32>()
        {
            out.push(val);
        }
        rest = after;
    }
    out
}

/// F1 + F4 source-tree guard: walks EVERY `.rs` file under `app/window/src/` and asserts:
/// 1. ZERO sub-12px font size literals (`.size(x)`, `FontId::*(x)`, `body/semi/display/mono/monob(x)`)
///    and ZERO sub-12px font `.clamp(x, ...)` lower bounds anywhere in the UI crate.
/// 2. ZERO residual cool-blue `#182024` live-row fill or cyan UI chrome in `left_rail.rs` / `modals.rs`.
#[test]
fn f1_and_f4_source_tree_guard_blocks_sub_12px_fonts_and_residual_blue_cyan_chrome() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked_files = 0usize;
    let mut violations = Vec::new();

    for entry in fs::read_dir(&src_dir).expect("read app/window/src") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        if file_name == "self_update.rs" {
            continue;
        }
        checked_files += 1;
        let content = fs::read_to_string(&path).expect("read ui source file");

        for (line_idx, raw_line) in content.lines().enumerate() {
            let line_no = line_idx + 1;
            let code = raw_line.split("//").next().unwrap_or("");
            let trimmed = code.trim();
            if trimmed.is_empty() {
                continue;
            }

            // F1: scan explicit font constructors / size calls.
            for needle in [
                ".size(",
                "FontId::monospace(",
                "FontId::proportional(",
                "FontId::new(",
            ] {
                for val in extract_numeric_args_after(code, needle) {
                    if val < MIN_FONT_SIZE {
                        violations.push(format!(
                            "{file_name}:{line_no}: sub-12px font literal {needle}{val})"
                        ));
                    }
                }
            }

            // F1: scan theme typography helpers `body(x)`, `semi(x)`, `display(x)`, `mono(x)`, `monob(x)`.
            for helper in ["body(", "semi(", "display(", "mono(", "monob("] {
                let mut rest = code;
                while let Some(pos) = rest.find(helper) {
                    let prev_byte = if pos > 0 {
                        rest.as_bytes()[pos - 1]
                    } else {
                        b' '
                    };
                    let after = &rest[pos + helper.len()..];
                    // Ensure standalone helper call (not `fn body(` or `.body(` or `my_body(`).
                    let is_word_boundary = !(prev_byte.is_ascii_alphanumeric()
                        || prev_byte == b'_'
                        || prev_byte == b'.');
                    if is_word_boundary {
                        let t = after.trim_start();
                        let num_len = t
                            .bytes()
                            .take_while(|b| b.is_ascii_digit() || *b == b'.')
                            .count();
                        if num_len > 0
                            && let Ok(val) = t[..num_len].parse::<f32>()
                            && val < MIN_FONT_SIZE
                        {
                            violations.push(format!(
                                "{file_name}:{line_no}: sub-12px helper {helper}{val})"
                            ));
                        }
                    }
                    rest = after;
                }
            }

            // F1: scan font `.clamp(low, high)` expressions (excluding char-count `max_chars` clamps).
            if code.contains(".clamp(")
                && !code.contains("max_chars")
                && (code.contains("font")
                    || code.contains("monob(")
                    || code.contains("mono(")
                    || code.contains("FontId"))
            {
                for val in extract_numeric_args_after(code, ".clamp(") {
                    if val < MIN_FONT_SIZE {
                        violations.push(format!(
                            "{file_name}:{line_no}: sub-12px font clamp lower bound {val}"
                        ));
                    }
                }
            }

            // F4: block cool-blue `#182024` fill anywhere and cyan chrome in `left_rail.rs` / `modals.rs`.
            if code.contains("0x18, 0x20, 0x24") || code.contains("182024") {
                violations.push(format!(
                    "{file_name}:{line_no}: residual cool-blue #182024 chrome"
                ));
            }
            if (file_name == "left_rail.rs" || file_name == "modals.rs")
                && (code.contains("CYAN") || code.contains("BLUE_SOFT"))
            {
                violations.push(format!(
                    "{file_name}:{line_no}: residual CYAN/BLUE chrome in {file_name}"
                ));
            }
        }
    }

    assert!(
        checked_files >= 10,
        "expected to scan >= 10 UI source files, got {checked_files}"
    );
    assert!(
        violations.is_empty(),
        "F1/F4 source-tree guard failed with {} violation(s):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// F2 + F7 layout guard: asserts at BOTH `1920x1080` and `1280x820` (both empty gear and equipped gear):
/// 1. Tab 3 Slot Inspector `52px` header divider sits strictly ABOVE `"Main Hand (I)"` (zero overlap!).
/// 2. Left Paper Doll footer and Right NeverSink footer have identical pixel height and bottom Y
///    alignment (`<= 1.0px` delta).
#[test]
fn f2_and_f7_tab3_inspector_header_divider_never_overlaps_main_hand_and_footers_align() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4);
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    for with_equipped in [false, true] {
        if with_equipped {
            let _ = app.paste_equipped_gear_from_text(
                "Item Class: Bows\nRarity: Rare\nFrostbite Longbow\nDualstring Bow\n--------\nRequires: Level 34\n--------\nItem Level: 38\n--------\nAdds 24 to 48 Cold Damage\n+22% to Cold Resistance\n".to_string(),
                None,
            );
        }

        for size in [Vec2::new(1920.0, 1080.0), Vec2::new(1280.0, 820.0)] {
            let _ = render_pass(&ctx, &mut app, size);
            let (_max_r, rects, texts) = render_pass(&ctx, &mut app, size);

            let insp_title = texts
                .iter()
                .find(|(t, _)| t == "SLOT INSPECTOR & TRADE2" || t == "INSPECTOR & TRADE2")
                .map(|(_, r)| *r)
                .unwrap_or_else(|| {
                    panic!("Inspector header title missing at {size:?} (equipped={with_equipped})")
                });
            let main_hand = texts
                .iter()
                .find(|(t, _)| t == "Main Hand (I)")
                .map(|(_, r)| *r)
                .unwrap_or_else(|| {
                    panic!("'Main Hand (I)' title missing at {size:?} (equipped={with_equipped})")
                });

            // Locate the Slot Inspector 52px header background bar (`BG_PANEL_HEADER`).
            let insp_header = rects
                .iter()
                .find(|(r, fill)| {
                    *fill == BG_PANEL_HEADER
                        && r.width() >= 300.0
                        && (r.height() - 52.0).abs() <= 1.0
                        && r.contains(insp_title.center())
                })
                .map(|(r, _)| *r)
                .unwrap_or_else(|| {
                    panic!(
                        "52px Inspector header rect missing at {size:?} (equipped={with_equipped})"
                    )
                });

            // Locate the sibling 1px bottom divider immediately below the 52px Inspector header.
            let hdr_div = rects
                .iter()
                .find(|(r, fill)| {
                    *fill == BORDER
                        && r.height() <= 1.5
                        && r.width() >= 300.0
                        && (r.left() - insp_header.left()).abs() <= 2.0
                        && (r.top() - insp_header.bottom()).abs() <= 1.5
                })
                .map(|(r, _)| *r)
                .unwrap_or_else(|| {
                    panic!("Inspector 1px header divider missing at {size:?} (equipped={with_equipped})")
                });

            assert!(
                insp_title.bottom() <= hdr_div.top(),
                "F2: Inspector header title {insp_title:?} crossed divider {hdr_div:?} at {size:?}"
            );
            assert!(
                main_hand.top() >= hdr_div.bottom(),
                "F2: Inspector header divider {hdr_div:?} overlapped 'Main Hand (I)' {main_hand:?} at {size:?} (equipped={with_equipped})"
            );

            // F7: Locate both Left Paper Doll footer and Right NeverSink footer (`BG_PANEL_HEADER`
            // bands in the bottom 30% of the viewport with width >= 300px) and assert exact parity.
            let mut footers: Vec<Rect> = rects
                .iter()
                .filter(|(r, fill)| {
                    *fill == BG_PANEL_HEADER
                        && r.width() >= 300.0
                        && r.height() >= 50.0
                        && r.top() >= size.y * 0.65
                })
                .map(|(r, _)| *r)
                .collect();
            footers.sort_by(|a, b| a.left().total_cmp(&b.left()));
            assert_eq!(
                footers.len(),
                2,
                "F7: expected exact left + right Tab 3 footers at {size:?} (equipped={with_equipped}), got {footers:?}"
            );
            let left_footer = footers[0];
            let right_footer = footers[1];
            assert!(
                (left_footer.height() - right_footer.height()).abs() <= 1.0,
                "F7: left footer height ({:.1}) != right footer height ({:.1}) at {size:?}",
                left_footer.height(),
                right_footer.height()
            );
            assert!(
                (left_footer.top() - right_footer.top()).abs() <= 1.0,
                "F7: left footer top ({:.1}) != right footer top ({:.1}) at {size:?}",
                left_footer.top(),
                right_footer.top()
            );
            assert!(
                (left_footer.bottom() - right_footer.bottom()).abs() <= 1.0,
                "F7: left footer bottom ({:.1}) != right footer bottom ({:.1}) at {size:?}",
                left_footer.bottom(),
                right_footer.bottom()
            );
        }
    }

    app.release_background_workers();
}

/// F3 Passive Tree node-circle avoidance guard:
/// 1. Direct unit test of `place_callout_pill_avoiding_obstacles` surrounded by clustered active nodes.
/// 2. Full rendered Tab 2 (`1920x1080`, Act 3 Deadeye) asserting rendered callout pills do not
///    intersect active click-order / notable node circles.
#[test]
fn f3_passive_tree_callouts_avoid_active_node_circles() {
    // 1. Direct obstacle-avoidance unit test.
    let canvas = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1200.0, 800.0));
    let anchor = Pos2::new(500.0, 400.0);
    let pill_sz = Vec2::new(112.0, 24.0);
    let active_obstacles = vec![
        (anchor, 18.0),
        (Pos2::new(556.0, 400.0), 20.0),
        (Pos2::new(556.0, 368.0), 20.0),
        (Pos2::new(556.0, 432.0), 20.0),
        (Pos2::new(500.0, 356.0), 20.0),
        (Pos2::new(500.0, 444.0), 20.0),
        (Pos2::new(436.0, 400.0), 20.0),
    ];
    let placed_pill = place_callout_pill_avoiding_obstacles(
        anchor,
        12.0,
        pill_sz,
        0.0,
        10.0,
        canvas,
        &[],
        &active_obstacles,
        &[],
    );
    for &(center, radius) in &active_obstacles {
        assert!(
            !rect_intersects_circle(placed_pill, center, radius),
            "F3: callout pill {placed_pill:?} overlapped active obstacle ({center:?}, r={radius})"
        );
    }

    // 2. Full Tab 2 1920x1080 render check.
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4);
    app.active_tab = AppTab::PassiveTree;

    let size = Vec2::new(1920.0, 1080.0);
    let _ = render_pass(&ctx, &mut app, size);
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| {
            nem_poe2_window::tabs::render_full_shell(&mut app, ui);
        },
    );

    let callout_fill = Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 240);
    let mut callout_pills: Vec<Rect> = Vec::new();
    let mut active_node_circles: Vec<(Pos2, f32)> = Vec::new();

    fn collect_tree_shapes(
        shape: &egui::Shape,
        callout_fill: Color32,
        pills: &mut Vec<Rect>,
        circles: &mut Vec<(Pos2, f32)>,
    ) {
        match shape {
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_tree_shapes(child, callout_fill, pills, circles);
                }
            }
            egui::Shape::Rect(rs) => {
                if rs.fill == callout_fill && rs.rect.width() >= 24.0 && rs.rect.height() >= 18.0 {
                    pills.push(rs.rect);
                }
            }
            egui::Shape::Circle(cs)
                if cs.radius >= 5.5
                    && (cs.fill == BRAND
                        || cs.fill == BRONZE
                        || cs.stroke.color == BRAND
                        || cs.stroke.color == BRONZE) =>
            {
                circles.push((cs.center, cs.radius));
            }
            _ => {}
        }
    }

    for clipped in &output.shapes {
        collect_tree_shapes(
            &clipped.shape,
            callout_fill,
            &mut callout_pills,
            &mut active_node_circles,
        );
    }
    output.textures_delta.clear();

    assert!(
        !callout_pills.is_empty(),
        "F3: expected Tab 2 Act 3 to render passive tree callout pills"
    );
    assert!(
        !active_node_circles.is_empty(),
        "F3: expected Tab 2 Act 3 to render active node circles"
    );
    for pill in &callout_pills {
        for &(center, radius) in &active_node_circles {
            assert!(
                !rect_intersects_circle(*pill, center, radius),
                "F3: rendered Tab 2 callout pill {pill:?} intersected active node circle ({center:?}, r={radius:.1})"
            );
        }
    }

    app.release_background_workers();
}

/// F5 Trade2 stat selection scoping guard: unchecking a priority stat in one `(build, stage, slot)`
/// must NEVER bleed into other stages or other builds, and must restore when returning.
#[test]
fn f5_trade2_stat_selection_is_scoped_by_build_stage_and_slot() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4); // Act 3
    let slot = EquippedSlot::Weapon;

    assert!(app.is_trade2_stat_included(slot, 0));
    app.toggle_trade2_stat_included(slot, 0, 6);
    assert!(!app.is_trade2_stat_included(slot, 0));

    // Switch stage within the same build -> must NOT bleed.
    app.select_bracket_and_sync_step(2);
    assert!(
        app.is_trade2_stat_included(slot, 0),
        "F5: unchecked Trade2 stat bled into another stage of the same build"
    );

    // Switch to a different build -> must NOT bleed.
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    assert!(
        app.is_trade2_stat_included(slot, 0),
        "F5: unchecked Trade2 stat bled into another build"
    );

    // Return to original build + stage -> original selection must persist cleanly.
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4);
    assert!(
        !app.is_trade2_stat_included(slot, 0),
        "F5: original build+stage stat selection should be preserved when returning"
    );

    app.release_background_workers();
}

/// F6 Trade2 5-stat cap agreement guard:
/// 1. Checked checkbox count never exceeds `MAX_TRADE2_STATS_PER_QUERY` (5) and always equals
///    `plan.mapped_stats.len()`.
/// 2. Attempting to check a 6th stat while 5 are already checked is blocked; unchecking one lets
///    the 6th stat be checked and reflected in the Trade2 plan.
/// 3. When an earlier priority stat is unmapped, default checked indices skip it and include the
///    next mappable stat so checkboxes and `plan.mapped_stats` agree 100%.
#[test]
fn f6_trade2_use_checkboxes_strictly_agree_with_5_stat_query_cap() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.select_bracket_and_sync_step(4);

    // Build a deterministic 6-stat weapon priority where all 6 are distinct verified mappable stats.
    let six_mappable = vec![
        "#% increased Physical Damage".to_string(),
        "Adds # to # Cold Damage".to_string(),
        "Adds # to # Lightning Damage".to_string(),
        "#% increased Attack Speed".to_string(),
        "#% increased Critical Hit Chance".to_string(),
        "# to Level of all Projectile Skills".to_string(),
    ];
    let gp_all = GearSlotPriority {
        slot: GearSlot::Weapon,
        recommended_base: Some("Dualstring Bow".to_string()),
        base_implicit_advice: None,
        ranked_stats: six_mappable.clone(),
        leveling_unique: None,
    };
    if let Some(build) = app
        .session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        && let Some(bracket) = build.brackets.get_mut(4)
    {
        bracket
            .gear_priorities
            .retain(|g| g.slot != GearSlot::Weapon);
        bracket.gear_priorities.push(gp_all.clone());
    }

    let slot = EquippedSlot::Weapon;
    let effective = app.effective_trade2_stat_indices(slot, &gp_all);
    let plan = app.build_trade2_plan_for_equipped_slot(slot);
    assert_eq!(effective.len(), MAX_BUILD_PRIORITY_STATS);
    assert_eq!(
        plan.mapped_stats.len(),
        effective.len(),
        "F6: default checked USE checkboxes ({}) must match Trade2 URL mapped_stats ({})",
        effective.len(),
        plan.mapped_stats.len()
    );
    assert!(
        app.is_trade2_stat_included(slot, 5),
        "F6: 6th priority stat must be selectable under MAX_BUILD_PRIORITY_STATS = 6"
    );

    // Uncheck #1 -> 5 checked; re-check #1 -> 6 checked and matches Trade2 plan.
    app.toggle_trade2_stat_included(slot, 0, 6);
    assert_eq!(app.effective_trade2_stat_indices(slot, &gp_all).len(), 5);
    assert!(!app.is_trade2_stat_included(slot, 0));
    app.toggle_trade2_stat_included(slot, 0, 6);
    let after_recheck = app.effective_trade2_stat_indices(slot, &gp_all);
    assert_eq!(after_recheck.len(), MAX_BUILD_PRIORITY_STATS);
    assert!(after_recheck.contains(&0) && after_recheck.contains(&5));
    let rechecked_plan = app.build_trade2_plan_for_equipped_slot(slot);
    assert_eq!(rechecked_plan.mapped_stats.len(), MAX_BUILD_PRIORITY_STATS);

    // V060 F6 extension (`F12`): adding up to 6 Good-to-Have fallbacks reaches
    // `MAX_TRADE2_STATS_PER_QUERY = 12` (6 build priorities + 6 Good-to-Haves) and stays
    // 100% aligned with `plan.mapped_stats.len()`, capping strictly at 6 Good-to-Haves
    // and blocking non-rendered ghost stats (`B2`).
    let gth_candidates = app.effective_good_to_have_candidates(slot, Some(&gp_all));
    let unlocked_gth: Vec<&'static str> = gth_candidates
        .iter()
        .filter(|c| !c.availability.is_locked())
        .map(|c| c.raw_phrase)
        .collect();
    assert_eq!(
        unlocked_gth.len(),
        nem_poe2_core::MAX_GOOD_TO_HAVE_STATS,
        "F6: weapon.bow Good-to-Have catalog must expose 6 unlocked fallback candidates"
    );
    for phrase in &unlocked_gth {
        app.toggle_trade2_good_to_have(slot, phrase);
    }
    // Attempting to add an extra non-rendered stat must be blocked (`B2` + 6-cap).
    app.toggle_trade2_good_to_have(slot, "+# to maximum Life");
    let selected_gth = app.effective_selected_good_to_haves(slot, Some(&gp_all));
    assert_eq!(
        selected_gth.len(),
        nem_poe2_core::MAX_GOOD_TO_HAVE_STATS,
        "F6: Good-to-Haves must cap strictly at MAX_GOOD_TO_HAVE_STATS (6)"
    );
    let plan_12 = app.build_trade2_plan_for_equipped_slot(slot);
    assert_eq!(
        plan_12.mapped_stats.len(),
        nem_poe2_core::MAX_TRADE2_STATS_PER_QUERY,
        "F6: 6 build priorities + 6 Good-to-Haves must reach MAX_TRADE2_STATS_PER_QUERY (12)"
    );
    // Clean up Good-to-Haves so subsequent assertions test the pure 6-priority baseline.
    for phrase in &selected_gth {
        app.toggle_trade2_good_to_have(slot, phrase);
    }
    assert_eq!(
        app.build_trade2_plan_for_equipped_slot(slot)
            .mapped_stats
            .len(),
        MAX_BUILD_PRIORITY_STATS
    );

    // Also test a stage with an unmapped stat at rank #2: default checkboxes must skip #2 and
    // include the remaining 5 mappable stats so checkboxes and URL agree 100%.
    app.select_bracket_and_sync_step(3);
    let gp_with_unmapped = GearSlotPriority {
        slot: GearSlot::Weapon,
        recommended_base: Some("Dualstring Bow".to_string()),
        base_implicit_advice: None,
        ranked_stats: vec![
            "#% increased Physical Damage".to_string(),
            "Some Custom Unmapped Flavor Note".to_string(),
            "Adds # to # Cold Damage".to_string(),
            "#% increased Attack Speed".to_string(),
            "#% increased Critical Hit Chance".to_string(),
            "# to Level of all Projectile Skills".to_string(),
        ],
        leveling_unique: None,
    };
    if let Some(build) = app
        .session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        && let Some(bracket) = build.brackets.get_mut(3)
    {
        bracket
            .gear_priorities
            .retain(|g| g.slot != GearSlot::Weapon);
        bracket.gear_priorities.push(gp_with_unmapped.clone());
    }
    let eff_unmapped = app.effective_trade2_stat_indices(slot, &gp_with_unmapped);
    let plan_unmapped = app.build_trade2_plan_for_equipped_slot(slot);
    assert_eq!(eff_unmapped.len(), 5);
    assert!(!eff_unmapped.contains(&1));
    assert!(eff_unmapped.contains(&5));
    assert_eq!(plan_unmapped.mapped_stats.len(), eff_unmapped.len());

    // F6 residual: attempting to check an unmapped stat must be rejected so checked count and
    // Trade2 URL mapped_stats stay 100% aligned.
    app.toggle_trade2_stat_included(slot, 0, 6);
    app.toggle_trade2_stat_included(slot, 1, 6);
    assert!(
        !app.is_trade2_stat_included(slot, 1),
        "F6 residual: unmapped stat must not become checked"
    );
    assert_eq!(
        app.effective_trade2_stat_indices(slot, &gp_with_unmapped)
            .len(),
        app.build_trade2_plan_for_equipped_slot(slot)
            .mapped_stats
            .len()
    );

    // F6 residual: category-mismatched Weapon Set II item (Wand equipped on a Bow build)
    // omits Set I Bow stats in trade_search.rs, so USE checkboxes and Stats: X/Y checked
    // must align at 0/6 (and block toggling) until a matching Bow is equipped.
    app.select_bracket_and_sync_step(4);
    let wand_raw = "Item Class: Wands\nRarity: Rare\nOmen Spire\nWithered Wand\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n+2 to Level of all Chaos Spell Skills\n";
    let _ = app.paste_equipped_gear_from_text(wand_raw.to_string(), Some(EquippedSlot::Weapon2));
    let w2 = EquippedSlot::Weapon2;
    assert!(
        app.effective_trade2_stat_indices(w2, &gp_all).is_empty(),
        "F6 residual: category-mismatched Weapon2 must have 0 checked USE stats"
    );
    assert_eq!(
        app.build_trade2_plan_for_equipped_slot(w2)
            .mapped_stats
            .len(),
        0,
        "F6 residual: category-mismatched Weapon2 Trade2 plan must have 0 mapped_stats"
    );
    app.toggle_trade2_stat_included(w2, 0, 6);
    assert!(
        app.effective_trade2_stat_indices(w2, &gp_all).is_empty(),
        "F6 residual: toggling USE on category-mismatched Weapon2 must stay empty"
    );

    // Equipping a matching Bow in Weapon2 restores full 6/6 alignment.
    let bow_raw = "Item Class: Bows\nRarity: Rare\nWind Splitter\nDualstring Bow\n--------\nPhysical Damage: 50-90\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n80% increased Physical Damage\n";
    let _ = app.paste_equipped_gear_from_text(bow_raw.to_string(), Some(EquippedSlot::Weapon2));
    assert_eq!(
        app.effective_trade2_stat_indices(w2, &gp_all).len(),
        MAX_BUILD_PRIORITY_STATS
    );
    assert_eq!(
        app.build_trade2_plan_for_equipped_slot(w2)
            .mapped_stats
            .len(),
        MAX_BUILD_PRIORITY_STATS
    );

    app.release_background_workers();
}

/// N1 Paper Doll long rare item name truncation guard: verifies unclipped text galley width
/// for long rare item names fits strictly inside every Paper Doll tile rect at BOTH `960x600`
/// and `1280x820` with zero horizontal edge clipping.
#[test]
fn n1_paper_doll_long_rare_item_names_fit_strictly_inside_tiles_at_960x600_and_1280x820() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    let long_items: &[(EquippedSlot, &str)] = &[
        (
            EquippedSlot::Weapon,
            "Item Class: Bows\nRarity: Rare\nCataclysmic Wraithbreaker Sovereign\nDualstring Bow\n--------\nPhysical Damage: 48-92\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n84% increased Physical Damage\n",
        ),
        (
            EquippedSlot::Offhand,
            "Item Class: Quivers\nRarity: Rare\nStormrender Broadhead Featherfall\nBroadhead Quiver\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n+42 to maximum Life\n",
        ),
        (
            EquippedSlot::Helmet,
            "Item Class: Helmets\nRarity: Rare\nMiracle Whispering Crownshade\nLeather Hood\n--------\nRequires: Level 31\n--------\nItem Level: 34\n--------\n+68 to maximum Life\n",
        ),
        (
            EquippedSlot::BodyArmour,
            "Item Class: Body Armours\nRarity: Rare\nObsidian Warlord Mantleplate\nStudded Vest\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n+88 to maximum Life\n",
        ),
        (
            EquippedSlot::Amulet,
            "Item Class: Amulets\nRarity: Rare\nDoomhammer Medallion of Eternity\nJade Amulet\n--------\nRequires: Level 29\n--------\nItem Level: 34\n--------\n+54 to maximum Life\n",
        ),
        (
            EquippedSlot::Ring1,
            "Item Class: Rings\nRarity: Rare\nBloodstone Sovereign Bandloop\nSapphire Ring\n--------\nRequires: Level 28\n--------\nItem Level: 34\n--------\n+52 to maximum Life\n",
        ),
        (
            EquippedSlot::Ring2,
            "Item Class: Rings\nRarity: Rare\nViperfang Endless Signetcoil\nRuby Ring\n--------\nRequires: Level 28\n--------\nItem Level: 34\n--------\n+48 to maximum Life\n",
        ),
        (
            EquippedSlot::Gloves,
            "Item Class: Gloves\nRarity: Rare\nFrostbite Gauntlets of Mastery\nSuede Bracers\n--------\nRequires: Level 30\n--------\nItem Level: 33\n--------\n+49 to maximum Life\n",
        ),
        (
            EquippedSlot::Belt,
            "Item Class: Belts\nRarity: Rare\nThunderweave Heavy Waistguard\nRawhide Belt\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n+66 to maximum Life\n",
        ),
        (
            EquippedSlot::Boots,
            "Item Class: Boots\nRarity: Rare\nTempestrunner Windwalker Greaves\nRawhide Boots\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n25% increased Movement Speed\n",
        ),
    ];

    for &(slot, raw) in long_items {
        let out = app.paste_equipped_gear_from_text(raw.to_string(), Some(slot));
        assert_eq!(out.equipped_slots.len(), 1, "equip {slot:?}");
    }

    fn collect_unclipped_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Vec(children) => {
                for c in children {
                    collect_unclipped_texts(c, out);
                }
            }
            egui::Shape::Text(t) => {
                let s = t.galley.text();
                if !s.is_empty() {
                    let unclipped = Rect::from_min_size(t.pos, t.galley.size());
                    out.push((s.to_string(), unclipped));
                }
            }
            _ => {}
        }
    }

    for size in [Vec2::new(960.0, 600.0), Vec2::new(1280.0, 820.0)] {
        let _ = render_pass(&ctx, &mut app, size);
        let (_max_r, rects, _) = render_pass(&ctx, &mut app, size);
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| {
                nem_poe2_window::tabs::render_full_shell(&mut app, ui);
            },
        );
        let mut unclipped_texts = Vec::new();
        for clipped in &output.shapes {
            collect_unclipped_texts(&clipped.shape, &mut unclipped_texts);
        }
        output.textures_delta.clear();

        let stage_rect = rects
            .iter()
            .filter(|(r, fill)| {
                *fill == PAPER_DOLL_STAGE_BG && r.width() >= 300.0 && r.height() >= 240.0
            })
            .max_by(|a, b| (a.0.width() * a.0.height()).total_cmp(&(b.0.width() * b.0.height())))
            .map(|(r, _)| *r)
            .expect("Paper Doll stage rect");
        let layout = compute_paper_doll_layout(stage_rect, app.active_weapon_set());

        let mut checked_tiles = 0usize;
        for &(slot, _) in long_items {
            let slot_rect = layout.rect_of(slot).expect("slot rect");
            // Footer item name sits in the bottom half of the Paper Doll tile.
            let footer_texts: Vec<&(String, Rect)> = unclipped_texts
                .iter()
                .filter(|(_, tr)| {
                    tr.center().y > slot_rect.center().y
                        && tr.center().y <= slot_rect.bottom()
                        && tr.center().x >= slot_rect.left()
                        && tr.center().x <= slot_rect.right()
                })
                .collect();
            assert!(
                !footer_texts.is_empty(),
                "N1: expected rendered footer name inside {slot:?} tile {slot_rect:?} at {size:?}"
            );
            for (text, tr) in footer_texts {
                assert!(
                    tr.left() >= slot_rect.left() - 0.5 && tr.right() <= slot_rect.right() + 0.5,
                    "N1: item name {text:?} (unclipped {tr:?}) overflowed {slot:?} tile {slot_rect:?} at {size:?}"
                );
            }
            checked_tiles += 1;
        }
        assert_eq!(checked_tiles, long_items.len());
    }

    app.release_background_workers();
}

/// F3 residual: verifies `eclipse_blade_assassin` stages 5–8 render passive tree callout pills
/// with zero overlaps against active node circles and zero pill-on-pill overlaps at `1920x1080`.
#[test]
fn f3_residual_eclipse_blade_assassin_stages_5_to_8_have_zero_callout_overlaps() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    app.active_tab = AppTab::PassiveTree;

    let size = Vec2::new(1920.0, 1080.0);
    let callout_fill = Color32::from_rgba_unmultiplied(0x16, 0x16, 0x16, 240);

    fn collect_tree_shapes(
        shape: &egui::Shape,
        callout_fill: Color32,
        pills: &mut Vec<Rect>,
        circles: &mut Vec<(Pos2, f32)>,
    ) {
        match shape {
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_tree_shapes(child, callout_fill, pills, circles);
                }
            }
            egui::Shape::Rect(rs) => {
                if rs.fill == callout_fill && rs.rect.width() >= 24.0 && rs.rect.height() >= 18.0 {
                    pills.push(rs.rect);
                }
            }
            egui::Shape::Circle(cs)
                if cs.radius >= 5.5
                    && (cs.fill == BRAND
                        || cs.fill == BRONZE
                        || cs.stroke.color == BRAND
                        || cs.stroke.color == BRONZE) =>
            {
                circles.push((cs.center, cs.radius));
            }
            _ => {}
        }
    }

    // Stages 5–8 (1-indexed: indices 4, 5, 6, 7).
    for stage_idx in 4..=7usize {
        app.select_bracket_and_sync_step(stage_idx);
        let _ = render_pass(&ctx, &mut app, size);
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| {
                nem_poe2_window::tabs::render_full_shell(&mut app, ui);
            },
        );
        let mut pills = Vec::new();
        let mut circles = Vec::new();
        for clipped in &output.shapes {
            collect_tree_shapes(&clipped.shape, callout_fill, &mut pills, &mut circles);
        }
        output.textures_delta.clear();

        assert!(
            !pills.is_empty(),
            "F3 residual: expected callout pills on eclipse_blade_assassin stage {}",
            stage_idx + 1
        );
        for (i, pill) in pills.iter().enumerate() {
            for &(center, radius) in &circles {
                assert!(
                    !rect_intersects_circle(*pill, center, radius),
                    "F3 residual: stage {} callout pill #{i} {pill:?} intersected active node circle ({center:?}, r={radius:.1})",
                    stage_idx + 1
                );
            }
            for (j, other) in pills.iter().enumerate().skip(i + 1) {
                assert!(
                    !pill.intersects(*other),
                    "F3 residual: stage {} callout pill #{i} {pill:?} overlapped pill #{j} {other:?}",
                    stage_idx + 1
                );
            }
        }
    }

    app.release_background_workers();
}
