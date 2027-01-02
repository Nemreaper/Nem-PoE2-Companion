//! Headless UI & integration regression tests for:
//! - Objective 1: Gear-wipe bug fix (confirmation modal + Undo Clear on `Clear Gear` and
//!   `Clear Slot`, 15-slot real-fixture survival across invalid pastes, Batch Paste toggle,
//!   Trade2 actions, slot/weapon-set/tab switches, and startup corrupt-file protection).
//! - Objective 2: Progression Stages full-row manual selection across Act 1..Maps, no snap-back
//!   on live ticks / tab switches / slot switches, persistent `LIVE` badge on live stage, and
//!   clean `Resume Live` sync-back.

use std::collections::BTreeMap;
use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2};
use nem_poe2_core::{
    AppPaths, CompanionSession, EquippedItem, EquippedSlot, ItemRarity, LogEvent,
    STATE_BACKUP_FILENAME, STATE_FILENAME, SessionEvent, WeaponSet, load_session,
    save_session_atomic,
};
use nem_poe2_window::app::{AppTab, CompanionApp};
use nem_poe2_window::batch_paste::BatchPastePollResult;

static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static MOCK_CLIPBOARD: OnceLock<Mutex<String>> = OnceLock::new();
static LAUNCHED_TRADE_URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn read_mock_clip() -> Result<String, String> {
    Ok(MOCK_CLIPBOARD
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap()
        .clone())
}

fn record_trade_url(url: &str) -> Result<(), String> {
    LAUNCHED_TRADE_URLS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .push(url.to_string());
    Ok(())
}

fn build_isolated_app(temp: &tempfile::TempDir) -> (egui::Context, CompanionApp) {
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2");
    fs::create_dir_all(&data_dir).expect("data_dir");
    fs::create_dir_all(&poe2_dir).expect("poe2_dir");
    let paths = AppPaths {
        data_dir,
        poe2_user_dir: poe2_dir,
        client_log_path: None,
    };
    let ctx = egui::Context::default();
    let mut app =
        CompanionApp::new_with_config(&ctx, None, paths, Duration::from_millis(20), false);
    app.clipboard_reader = read_mock_clip;
    app.trade_url_launcher = record_trade_url;
    (ctx, app)
}

fn collect_texts(shape: &Shape, clip: Rect, out: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Vec(v) => {
            for s in v {
                collect_texts(s, clip, out);
            }
        }
        Shape::Text(t) => {
            let r = t.visual_bounding_rect().intersect(clip);
            if r.is_positive() {
                out.push((t.galley.text().to_string(), r));
            }
        }
        _ => {}
    }
}

fn render_frame(
    ctx: &egui::Context,
    app: &mut CompanionApp,
    size: Vec2,
    events: Vec<Event>,
) -> Vec<(String, Rect)> {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        nem_poe2_window::tabs::render_full_shell(app, ui);
        nem_poe2_window::modals::render_clear_gear_confirm_modal(app, ui.ctx());
        nem_poe2_window::modals::render_edit_stage_drawer(app, ui.ctx());
    });
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_texts(&clipped.shape, clipped.clip_rect, &mut texts);
    }
    output.textures_delta.clear();
    texts
}

fn click_at(ctx: &egui::Context, app: &mut CompanionApp, size: Vec2, pos: Pos2) {
    let _ = render_frame(
        ctx,
        app,
        size,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let _ = render_frame(
        ctx,
        app,
        size,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
}

const FIXTURE_15_SLOTS: &[(EquippedSlot, &str)] = &[
    (
        EquippedSlot::Weapon,
        "Item Class: Bows\nRarity: Rare\nFrostbite Arc\nDualstring Bow\n--------\nPhysical Damage: 48-92\nElemental Damage: 24-48\nAttacks per Second: 1.45\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\nBow Attacks fire an additional Arrow (implicit)\n--------\n84% increased Physical Damage\nAdds 18 to 34 Cold Damage\n+2 to Level of all Projectile Skills\n",
    ),
    (
        EquippedSlot::Offhand,
        "Item Class: Quivers\nRarity: Rare\nGale Fletching\nBroadhead Quiver\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\nAdds 4 to 8 Physical Damage to Attacks (implicit)\n--------\nAdds 12 to 22 Cold Damage to Attacks\n11% increased Attack Speed\n+42 to maximum Life\n",
    ),
    (
        EquippedSlot::Helmet,
        "Item Class: Helmets\nRarity: Rare\nViper Visage\nLeather Hood\n--------\nEvasion Rating: 162\n--------\nRequires: Level 31\n--------\nItem Level: 34\n--------\n+68 to maximum Life\n+28% to Fire Resistance\n+24% to Cold Resistance\n",
    ),
    (
        EquippedSlot::BodyArmour,
        "Item Class: Body Armours\nRarity: Rare\nShadow Shroud\nStudded Vest\n--------\nEvasion Rating: 384\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n+88 to maximum Life\n+32% to Lightning Resistance\n+26% to Fire Resistance\n+22 to Dexterity\n",
    ),
    (
        EquippedSlot::Gloves,
        "Item Class: Gloves\nRarity: Rare\nRime Grips\nSuede Bracers\n--------\nEvasion Rating: 118\n--------\nRequires: Level 30\n--------\nItem Level: 33\n--------\nAdds 8 to 15 Cold Damage to Attacks\n10% increased Attack Speed\n+49 to maximum Life\n",
    ),
    (
        EquippedSlot::Boots,
        "Item Class: Boots\nRarity: Rare\nTempest Stride\nRawhide Boots\n--------\nEvasion Rating: 148\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n25% increased Movement Speed\n+64 to maximum Life\n+29% to Cold Resistance\n+21% to Lightning Resistance\n",
    ),
    (
        EquippedSlot::Amulet,
        "Item Class: Amulets\nRarity: Rare\nSol Pendant\nJade Amulet\n--------\nRequires: Level 29\n--------\nItem Level: 34\n--------\n+18 to Dexterity (implicit)\n--------\n+54 to maximum Life\n+14% to all Elemental Resistances\n+16 to Intelligence\n",
    ),
    (
        EquippedSlot::Ring1,
        "Item Class: Rings\nRarity: Rare\nStorm Coil\nSapphire Ring\n--------\nRequires: Level 28\n--------\nItem Level: 34\n--------\n+24% to Cold Resistance (implicit)\n--------\n+52 to maximum Life\n+28% to Fire Resistance\n+14 to Strength\n",
    ),
    (
        EquippedSlot::Ring2,
        "Item Class: Rings\nRarity: Rare\nViper Band\nRuby Ring\n--------\nRequires: Level 28\n--------\nItem Level: 34\n--------\n+25% to Fire Resistance (implicit)\n--------\n+48 to maximum Life\n+31% to Lightning Resistance\n+16 to Dexterity\n",
    ),
    (
        EquippedSlot::Belt,
        "Item Class: Belts\nRarity: Rare\nGale Strap\nRawhide Belt\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n20% increased Life Recovery from Flasks (implicit)\n--------\n+66 to maximum Life\n+27% to Cold Resistance\n+18 to Strength\n",
    ),
    (
        EquippedSlot::LifeFlask,
        "Item Class: Life Flasks\nRarity: Magic\nSeething Greater Life Flask\n--------\nRecovers 360 Life over 3 Seconds\nConsumes 10 of 70 Charges on use\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n50% of Recovery applied Instantly\n",
    ),
    (
        EquippedSlot::ManaFlask,
        "Item Class: Mana Flasks\nRarity: Magic\nAmple Greater Mana Flask\n--------\nRecovers 180 Mana over 3 Seconds\nConsumes 10 of 70 Charges on use\n--------\nRequires: Level 30\n--------\nItem Level: 34\n--------\n25% increased Charges\n",
    ),
    (
        EquippedSlot::Charm1,
        "Item Class: Charms\nRarity: Magic\nThawing Charm of the Bear\n--------\nLasts 3 Seconds\nConsumes 40 of 80 Charges on use\nUsed when you become Frozen\n--------\nItem Level: 32\n--------\n20% increased Duration\n",
    ),
    (
        EquippedSlot::Charm2,
        "Item Class: Charms\nRarity: Magic\nStaunching Charm of Relief\n--------\nLasts 3 Seconds\nConsumes 40 of 80 Charges on use\nUsed when you start Bleeding\n--------\nItem Level: 32\n--------\n15% increased Charges gained\n",
    ),
    (
        EquippedSlot::Charm3,
        "Item Class: Charms\nRarity: Magic\nStone Charm of Steadiness\n--------\nLasts 2.5 Seconds\nConsumes 40 of 80 Charges on use\nUsed when you are Stunned\n--------\nItem Level: 32\n--------\n18% increased Duration\n",
    ),
];

fn equip_all_15(app: &mut CompanionApp) -> BTreeMap<EquippedSlot, EquippedItem> {
    for &(slot, raw) in FIXTURE_15_SLOTS {
        let out = app.paste_equipped_gear_from_text(raw.to_string(), Some(slot));
        assert_eq!(out.equipped_slots.len(), 1, "failed equipping {slot:?}");
    }
    let gear = app.session.active_equipped_gear().unwrap().clone();
    assert_eq!(gear.len(), 15);
    gear
}

#[test]
fn tab3_15_slot_gear_survives_invalid_pastes_batch_toggle_trade2_slot_and_tab_switches() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    LAUNCHED_TRADE_URLS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clear();

    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    let expected_gear = equip_all_15(&mut app);
    let size = Vec2::new(1280.0, 820.0);

    // 1. Copy Trade2 URL, launch Trade2 search, then paste that non-item URL via Paste Box,
    //    Paste to Main Hand, Paste (Ctrl+V), and Event::Paste.
    let copied_url = app
        .copy_trade2_url_for_equipped_slot(&ctx, EquippedSlot::Weapon)
        .expect("trade2 url");
    app.launch_trade2_equipped_slot_search(EquippedSlot::Weapon);
    assert_eq!(LAUNCHED_TRADE_URLS.get().unwrap().lock().unwrap().len(), 1);

    let invalid_strings = [
        copied_url.as_str(),
        "",
        "   ",
        "Rarity: Rare\nMissing Item Class Bow\nShortbow\n--------\n+10 to Dexterity\n",
        "not a PoE 2 tooltip",
    ];
    for bad in invalid_strings {
        *MOCK_CLIPBOARD
            .get_or_init(|| Mutex::new(String::new()))
            .lock()
            .unwrap() = bad.to_string();

        // Paste Box path
        let _ = app.paste_equipped_gear_from_text_with_selected(
            bad.to_string(),
            Some(EquippedSlot::Weapon),
            Some(EquippedSlot::Weapon),
        );
        // Paste to Main Hand button path
        app.paste_equipped_gear_from_clipboard(Some(EquippedSlot::Weapon));
        // Smart Paste (Ctrl+V) path
        let _ = app.paste_equipped_gear_smart_on_paper_doll(bad.to_string());
        // Raw egui Event::Paste path
        let _ = render_frame(&ctx, &mut app, size, vec![Event::Paste(bad.to_string())]);

        assert_eq!(
            app.session.active_equipped_gear().unwrap(),
            &expected_gear,
            "15-slot gear must remain untouched after invalid clipboard input {bad:?}"
        );
    }

    // 2. Toggle Batch Paste ON/OFF repeatedly and poll with invalid clipboard strings.
    *MOCK_CLIPBOARD.get().unwrap().lock().unwrap() = copied_url.clone();
    app.toggle_batch_paste(10_000);
    assert!(app.batch_paste.is_enabled());
    assert_eq!(
        app.poll_batch_paste_at(10_500),
        BatchPastePollResult::NoChange
    );
    *MOCK_CLIPBOARD.get().unwrap().lock().unwrap() = "No Item Class here".to_string();
    assert_eq!(
        app.poll_batch_paste_at(11_000),
        BatchPastePollResult::IgnoredNonItem
    );
    app.toggle_batch_paste(12_000);
    assert!(!app.batch_paste.is_enabled());
    assert_eq!(app.session.active_equipped_gear().unwrap(), &expected_gear);

    // 3. Switch slots across all 15 slots, swap Weapon Sets I <-> II <-> I, and switch Tabs 1..3.
    for &(slot, _) in FIXTURE_15_SLOTS {
        app.selected_paper_doll_slot = slot;
        let _ = render_frame(&ctx, &mut app, size, vec![]);
    }
    app.set_active_weapon_set(WeaponSet::Set2);
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    app.set_active_weapon_set(WeaponSet::Set1);
    for tab in [
        AppTab::LevelingGuide,
        AppTab::PassiveTree,
        AppTab::GearAndTrade,
    ] {
        app.active_tab = tab;
        let _ = render_frame(&ctx, &mut app, size, vec![]);
    }
    assert_eq!(app.session.active_equipped_gear().unwrap(), &expected_gear);

    // Persisted state.json on disk also retains all 15 slots!
    let persisted = load_session(&app.paths.data_dir)
        .expect("load state.json")
        .expect("saved session");
    assert_eq!(persisted.active_equipped_gear().unwrap(), &expected_gear);

    app.release_background_workers();
}

#[test]
fn clear_gear_requires_explicit_confirmation_and_supports_undo_clear() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.active_tab = AppTab::GearAndTrade;
    app.selected_paper_doll_slot = EquippedSlot::Weapon;

    let expected_gear = equip_all_15(&mut app);
    let size = Vec2::new(1280.0, 820.0);

    // Warm layout and locate "Clear Gear" in Inspector Header Bar.
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let texts = render_frame(&ctx, &mut app, size, vec![]);
    let clear_gear_rect = texts
        .iter()
        .find(|(t, _)| t == "Clear Gear")
        .map(|(_, r)| *r)
        .expect("Clear Gear button must render when gear is equipped");

    // 1. Single click on "Clear Gear" MUST open confirmation modal and NEVER wipe gear!
    click_at(&ctx, &mut app, size, clear_gear_rect.center());
    assert!(
        app.confirm_clear_all_gear_open,
        "clicking Clear Gear must open confirmation modal instead of wiping immediately"
    );
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_gear,
        "all 15 equipped slots must remain intact until confirmation is accepted"
    );

    // 2. Clicking Cancel inside confirmation modal closes modal and preserves all 15 slots.
    let modal_texts = render_frame(&ctx, &mut app, size, vec![]);
    assert!(
        modal_texts
            .iter()
            .any(|(t, _)| t.contains("Clear all 15 equipped gear slot(s)")),
        "confirmation modal must report exact equipped slot count"
    );
    let cancel_rect = modal_texts
        .iter()
        .find(|(t, _)| t == "Cancel")
        .map(|(_, r)| *r)
        .expect("Cancel button must render in Clear Gear confirmation modal");
    click_at(&ctx, &mut app, size, cancel_rect.center());
    assert!(!app.confirm_clear_all_gear_open);
    assert_eq!(app.session.active_equipped_gear().unwrap(), &expected_gear);

    // 3. Re-open confirmation modal and click "Clear All Gear" -> clears all 15 slots AND enables Undo Clear.
    let texts2 = render_frame(&ctx, &mut app, size, vec![]);
    let clear_gear_rect2 = texts2
        .iter()
        .find(|(t, _)| t == "Clear Gear")
        .map(|(_, r)| *r)
        .expect("Clear Gear button");
    click_at(&ctx, &mut app, size, clear_gear_rect2.center());
    let modal_texts2 = render_frame(&ctx, &mut app, size, vec![]);
    let confirm_rect = modal_texts2
        .iter()
        .find(|(t, _)| t == "Clear All Gear")
        .map(|(_, r)| *r)
        .expect("Clear All Gear confirm button must render");
    click_at(&ctx, &mut app, size, confirm_rect.center());

    assert!(!app.confirm_clear_all_gear_open);
    assert!(app.session.active_equipped_gear().is_none());
    assert!(app.has_gear_clear_undo_for_active_build());

    // 4. Click "Undo Clear" in header -> restores all 15 equipped slots cleanly!
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let after_clear_texts = render_frame(&ctx, &mut app, size, vec![]);
    let undo_rect = after_clear_texts
        .iter()
        .find(|(t, _)| t == "Undo Clear")
        .map(|(_, r)| *r)
        .expect("Undo Clear button must render after confirmed Clear Gear");
    click_at(&ctx, &mut app, size, undo_rect.center());

    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_gear,
        "Undo Clear must restore all 15 equipped slots identically"
    );
    assert!(!app.has_gear_clear_undo_for_active_build());

    // 5. Single-slot Clear Slot also captures Undo snapshot and restores cleanly.
    assert!(app.clear_equipped_slot_with_undo(EquippedSlot::Weapon));
    assert_eq!(app.session.active_equipped_gear().unwrap().len(), 14);
    assert_eq!(app.undo_last_gear_clear(), 1);
    assert_eq!(app.session.active_equipped_gear().unwrap(), &expected_gear);

    // 6. F1 (HIGH): Clear slot -> paste newer bow -> Undo Clear MUST NOT overwrite newer bow!
    let newer_bow = "Item Class: Bows\nRarity: Rare\nNewer Bow\nGuardian Bow\n--------\nPhysical Damage: 95-170\nAttacks per Second: 1.50\n--------\nRequires: Level 40\n--------\nItem Level: 42\n--------\n+3 to Level of all Projectile Skills\n";
    assert!(app.clear_equipped_slot_with_undo(EquippedSlot::Weapon));
    assert!(app.has_gear_clear_undo_for_active_build());
    let paste_out =
        app.paste_equipped_gear_from_text(newer_bow.to_string(), Some(EquippedSlot::Weapon));
    assert_eq!(paste_out.equipped_slots.len(), 1);
    assert!(
        !app.has_gear_clear_undo_for_active_build(),
        "F1: pasting into the only cleared slot must prune that undo snapshot"
    );
    assert_eq!(app.undo_last_gear_clear(), 0);
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "Newer Bow",
        "F1: Undo Clear must NEVER overwrite a newer pasted item"
    );

    // 7. F1 + F4 (HIGH + MEDIUM): Clear All (15 slots) -> paste newer bow -> Clear Slot (Weapon)
    //    -> first Undo restores Newer Bow, second Undo restores the other 14 slots without overwriting Newer Bow!
    let expected_before_clear_all = app.session.active_equipped_gear().unwrap().clone();
    assert_eq!(app.confirm_clear_all_equipped_gear(), 15);
    assert!(app.session.active_equipped_gear().is_none());

    let _ = app.paste_equipped_gear_from_text(newer_bow.to_string(), Some(EquippedSlot::Weapon));
    let newer_bow_repasted =
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].clone();
    assert!(app.clear_equipped_slot_with_undo(EquippedSlot::Weapon));
    assert!(app.session.active_equipped_gear().is_none());

    // First Undo restores Newer Bow from the single-slot clear.
    assert_eq!(app.undo_last_gear_clear(), 1);
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon],
        newer_bow_repasted
    );
    // Second Undo STILL retains the earlier 15-slot Clear All snapshot (minus overwritten Weapon -> 14 slots)!
    assert!(
        app.has_gear_clear_undo_for_active_build(),
        "F4: single-slot Clear Slot must not clobber the earlier Clear All undo snapshot"
    );
    assert_eq!(app.undo_last_gear_clear(), 14);
    let mut expected_after_two_undos = expected_before_clear_all;
    expected_after_two_undos.insert(EquippedSlot::Weapon, newer_bow_repasted);
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_after_two_undos,
        "F1+F4: second Undo must restore the remaining 14 slots while preserving the newest Newer Bow"
    );

    // 8. F5 (MEDIUM): Undo after PoB2 reference gear load removes slots added by the PoB2 load
    //    and restores exact pre-load gear; pasting after PoB2 load invalidates PoB2 rollback.
    assert_eq!(app.confirm_clear_all_equipped_gear(), 15);
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[0].1.to_string(),
        Some(EquippedSlot::Weapon),
    );
    let pre_pob2_gear = app.session.active_equipped_gear().unwrap().clone();
    assert_eq!(pre_pob2_gear.len(), 1);

    let ref_weapon = EquippedItem {
        slot: EquippedSlot::Weapon,
        item_class: "Bows".into(),
        rarity: ItemRarity::Rare,
        item_name: "PoB2 Ref Bow".into(),
        base_type: "Dualstring Bow".into(),
        requires_level: Some(30),
        item_level: Some(32),
        physical_dps: Some(120),
        total_dps: Some(180),
        defenses: Default::default(),
        implicit_mods: vec![],
        mods: vec!["+2 to Level of all Projectile Skills".into()],
        socketed_items: vec![],
        is_unidentified: false,
        pasted_at_ms: 1,
        raw_clipboard_text: None,
    };
    let ref_helmet = EquippedItem {
        slot: EquippedSlot::Helmet,
        item_class: "Helmets".into(),
        rarity: ItemRarity::Rare,
        item_name: "PoB2 Ref Helm".into(),
        base_type: "Leather Hood".into(),
        requires_level: Some(30),
        item_level: Some(32),
        physical_dps: None,
        total_dps: None,
        defenses: Default::default(),
        implicit_mods: vec![],
        mods: vec!["+70 to maximum Life".into()],
        socketed_items: vec![],
        is_unidentified: false,
        pasted_at_ms: 2,
        raw_clipboard_text: None,
    };
    let stage_idx = app.selected_bracket_idx;
    let active_pack = app.session.active_build_mut().unwrap();
    active_pack.brackets[stage_idx]
        .pob2_reference_gear
        .insert(EquippedSlot::Weapon, ref_weapon);
    active_pack.brackets[stage_idx]
        .pob2_reference_gear
        .insert(EquippedSlot::Helmet, ref_helmet);

    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    assert_eq!(app.session.active_equipped_gear().unwrap().len(), 2);
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Helmet].item_name,
        "PoB2 Ref Helm"
    );

    assert!(app.undo_last_gear_clear() > 0);
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &pre_pob2_gear,
        "F5: Undo after PoB2 load must restore exact pre-load gear and remove added Helmet"
    );

    // N1 (HIGH): Pasting a manual item after PoB2 load updates the PoB2 rollback snapshot so
    // Undo STILL restores all untouched pre-load slots (and removes PoB2-added non-pasted slots)
    // while preserving the newly pasted item!
    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    let _ = app.paste_equipped_gear_from_text(newer_bow.to_string(), Some(EquippedSlot::Weapon));
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "Newer Bow"
    );
    assert!(
        app.has_gear_clear_undo_for_active_build(),
        "N1: Undo must remain available to roll back PoB2-added Helmet while keeping Newer Bow"
    );
    assert!(app.undo_last_gear_clear() > 0);
    let after_n1_single = app.session.active_equipped_gear().unwrap();
    assert_eq!(
        after_n1_single.len(),
        1,
        "N1: PoB2-added Helmet must be removed on Undo"
    );
    assert_eq!(
        after_n1_single[&EquippedSlot::Weapon].item_name,
        "Newer Bow",
        "N1: manually pasted Newer Bow must stay intact on Undo"
    );

    // N1 full 15-slot matrix: both clear_other_slots=true and clear_other_slots=false ->
    // paste one new Amulet -> Undo restores all 14 untouched original items AND keeps new Amulet!
    let new_amulet = "Item Class: Amulets\nRarity: Rare\nFresh Amulet\nAmber Amulet\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n+24 to Strength (implicit)\n--------\n+62 to maximum Life\n+20% to all Elemental Resistances\n";
    for clear_others in [false, true] {
        app.gear_clear_undo_stack.clear();
        let orig_15 = equip_all_15(&mut app);
        assert_eq!(app.apply_load_pob2_reference_gear(clear_others), 2);
        let _ =
            app.paste_equipped_gear_from_text(new_amulet.to_string(), Some(EquippedSlot::Amulet));
        let fresh_amulet_item =
            app.session.active_equipped_gear().unwrap()[&EquippedSlot::Amulet].clone();
        assert!(
            app.has_gear_clear_undo_for_active_build(),
            "N1 (clear_other_slots={clear_others}): pasting Amulet after PoB2 load must keep Undo available for untouched slots"
        );
        assert!(app.undo_last_gear_clear() > 0);
        let mut expected_n1 = orig_15;
        expected_n1.insert(EquippedSlot::Amulet, fresh_amulet_item);
        assert_eq!(
            app.session.active_equipped_gear().unwrap(),
            &expected_n1,
            "N1 (clear_other_slots={clear_others}): Undo must restore all 14 untouched original slots while preserving Fresh Amulet"
        );
    }

    // N1 second path: Clear Slot (Weapon) -> PoB2 load (Weapon+Helmet) -> paste Amulet ->
    // first Undo rolls back PoB2 (keeping Fresh Amulet, emptying Weapon), second Undo restores original Weapon!
    app.gear_clear_undo_stack.clear();
    let orig_15_path2 = equip_all_15(&mut app);
    assert!(app.clear_equipped_slot_with_undo(EquippedSlot::Weapon));
    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    let _ = app.paste_equipped_gear_from_text(new_amulet.to_string(), Some(EquippedSlot::Amulet));
    let fresh_amulet_path2 =
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Amulet].clone();
    assert!(app.undo_last_gear_clear() > 0);
    assert!(
        !app.session
            .active_equipped_gear()
            .unwrap()
            .contains_key(&EquippedSlot::Weapon),
        "N1 path 2: first Undo must remove PoB2-loaded Weapon so original cleared Weapon can be restored"
    );
    assert_eq!(app.undo_last_gear_clear(), 1);
    let mut expected_path2 = orig_15_path2;
    expected_path2.insert(EquippedSlot::Amulet, fresh_amulet_path2);
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_path2,
        "N1 path 2: double Undo must recover all 14 original items plus Fresh Amulet"
    );

    // N3 (LOW): Repeated no-op PoB2 loads must NOT push redundant snapshots or evict Clear All undo!
    app.gear_clear_undo_stack.clear();
    let orig_for_n3 = equip_all_15(&mut app);
    assert_eq!(app.confirm_clear_all_equipped_gear(), 15);
    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    let stack_len_after_first = app.gear_clear_undo_stack.len();
    for _ in 0..20 {
        let _ = app.apply_load_pob2_reference_gear(false);
    }
    assert_eq!(
        app.gear_clear_undo_stack.len(),
        stack_len_after_first,
        "N3: no-op PoB2 loads must not push duplicate snapshots onto the undo stack"
    );
    assert!(app.undo_last_gear_clear() > 0);
    assert_eq!(app.undo_last_gear_clear(), 15);
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &orig_for_n3,
        "N3: earlier 15-slot Clear All snapshot must survive 20 no-op PoB2 loads"
    );

    // F9: Opening Clear Gear confirmation modal then switching builds closes the modal cleanly.
    assert!(app.request_clear_all_equipped_gear());
    assert!(app.confirm_clear_all_gear_open);
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    assert!(
        !app.confirm_clear_all_gear_open,
        "F9: switching builds must close Clear Gear confirmation modal"
    );

    app.release_background_workers();
}

#[test]
fn unwritable_bak_does_not_block_state_save_and_persist_warnings_are_never_masked_by_paste_toast() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());

    // Initial save creates state.json, then place a directory at state.json.bak so rolling .bak fails.
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[0].1.to_string(),
        Some(EquippedSlot::Weapon),
    );
    let bak_path = app.paths.data_dir.join(STATE_BACKUP_FILENAME);
    let _ = fs::remove_file(&bak_path);
    fs::create_dir_all(&bak_path).unwrap();

    // N2: Pasting another item must STILL save state.json AND surface an error toast mentioning .bak!
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[2].1.to_string(),
        Some(EquippedSlot::Helmet),
    );
    let toast = app.toast.as_ref().expect("toast after paste with bad .bak");
    assert!(
        toast.is_error && toast.text.contains(STATE_BACKUP_FILENAME),
        "N2: paste toast must surface .bak warning as error instead of masking it, got: {:?} (is_error={})",
        toast.text,
        toast.is_error
    );
    let reloaded = load_session(&app.paths.data_dir)
        .expect("load state.json")
        .expect("saved session");
    assert!(
        reloaded
            .active_equipped_gear()
            .and_then(|m| m.get(&EquippedSlot::Helmet))
            .is_some(),
        "N2: unwritable state.json.bak must not block persisting newly pasted Helmet to state.json"
    );

    // N2 (blocked persistence): when state_persist_blocked is true, paste toast must also show error.
    app.state_persist_blocked = true;
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[5].1.to_string(),
        Some(EquippedSlot::Boots),
    );
    let blocked_toast = app.toast.as_ref().expect("toast while persist blocked");
    assert!(
        blocked_toast.is_error && blocked_toast.text.contains("paused"),
        "N2: paste must surface paused-save error toast instead of masking it, got: {:?}",
        blocked_toast.text
    );

    app.release_background_workers();
}

#[test]
fn startup_corrupt_state_preserves_unique_copies_surfaces_bak_notice_and_blocks_saves_on_copy_failure()
 {
    // 1. F2: Existing state.json.corrupt + second corrupt state.json -> allocates unique
    //    state.json.corrupt.<ts> copy without touching the earlier file, and does not overwrite state.json.
    let temp = tempfile::tempdir().expect("tempdir");
    let data_dir = temp.path().join("data");
    let poe2_dir = temp.path().join("poe2");
    let log_path = temp.path().join("Client.txt");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&poe2_dir).unwrap();
    fs::write(
        &log_path,
        "2026/12/29 10:00:00 100 aabbccdd [INFO Client 1] [SCENE] Set Source [Clearfell]\n",
    )
    .unwrap();

    let first_corrupt_payload = b"{ earlier corrupt snapshot #1";
    let second_corrupt_payload = b"{ second unreadable state.json payload #2";
    fs::write(
        data_dir.join(format!("{STATE_FILENAME}.corrupt")),
        first_corrupt_payload,
    )
    .unwrap();
    let state_path = data_dir.join(STATE_FILENAME);
    fs::write(&state_path, second_corrupt_payload).unwrap();

    let ctx = egui::Context::default();
    let paths = AppPaths::with_roots(data_dir.clone(), Some(log_path.clone()), poe2_dir.clone());
    let mut app =
        CompanionApp::new_with_config(&ctx, None, paths, Duration::from_millis(20), false);

    assert!(app.startup_notice.is_some());
    assert!(!app.state_persist_blocked);
    assert_eq!(
        fs::read(&state_path).unwrap(),
        second_corrupt_payload,
        "startup seed must NEVER overwrite an unreadable existing state.json with an empty session"
    );
    assert_eq!(
        fs::read(data_dir.join(format!("{STATE_FILENAME}.corrupt"))).unwrap(),
        first_corrupt_payload,
        "F2: pre-existing state.json.corrupt must remain intact"
    );
    let unique_corrupt_files: Vec<_> = fs::read_dir(&data_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("state.json.corrupt."))
        })
        .collect();
    assert_eq!(
        unique_corrupt_files.len(),
        1,
        "F2: second corrupt state.json must be preserved under a unique state.json.corrupt.<ts> file"
    );
    assert_eq!(
        fs::read(&unique_corrupt_files[0]).unwrap(),
        second_corrupt_payload
    );
    app.release_background_workers();

    // 2. F2 (preservation failure -> save-block guard): simulate unreadable state.json whose
    //    backup copy fails (directory at state.json path -> fs::read fails on both load & copy).
    let temp_fail = tempfile::tempdir().expect("tempdir_fail");
    let fail_data = temp_fail.path().join("data");
    let fail_poe2 = temp_fail.path().join("poe2");
    fs::create_dir_all(fail_data.join(STATE_FILENAME)).unwrap();
    fs::create_dir_all(&fail_poe2).unwrap();
    let fail_paths = AppPaths::with_roots(fail_data.clone(), None, fail_poe2);
    let mut fail_app =
        CompanionApp::new_with_config(&ctx, None, fail_paths, Duration::from_millis(20), false);
    assert!(
        fail_app.state_persist_blocked,
        "F2: when corrupt preservation fails, state_persist_blocked must block subsequent saves"
    );
    let fail_notice = fail_app
        .startup_notice
        .as_deref()
        .expect("honest error startup_notice");
    assert!(
        fail_notice.contains("failed to preserve") && fail_notice.contains("paused"),
        "F2: startup_notice must honestly report preservation failure and paused saves, got: {fail_notice}"
    );
    assert!(
        fail_app.flush_state_atomic().is_err(),
        "F2: flush_state_atomic must refuse saving when state_persist_blocked is true"
    );
    fail_app.dispatch_session_event(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert!(
        fail_data.join(STATE_FILENAME).is_dir(),
        "F2: blocked save must leave original unreadable state.json path untouched"
    );
    fail_app.release_background_workers();

    // 3. F3 (HIGH): Corrupt state.json + valid state.json.bak -> preserves corrupt state.json to
    //    unique .corrupt.<ts>, recovers .bak gear, AND surfaces a non-empty startup_notice!
    let temp_bak = tempfile::tempdir().expect("tempdir_bak");
    let bak_data = temp_bak.path().join("data");
    let bak_poe2 = temp_bak.path().join("poe2");
    fs::create_dir_all(&bak_data).unwrap();
    fs::create_dir_all(&bak_poe2).unwrap();

    let mut valid_session = CompanionSession::new();
    valid_session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let _ = valid_session.apply_paste_equipped_gear(
        FIXTURE_15_SLOTS[0].1,
        Some(EquippedSlot::Weapon),
        1000,
    );
    save_session_atomic(&bak_data, &valid_session).unwrap();
    // Copy valid state.json to state.json.bak, then corrupt primary state.json!
    fs::copy(
        bak_data.join(STATE_FILENAME),
        bak_data.join(STATE_BACKUP_FILENAME),
    )
    .unwrap();
    let corrupt_primary = b"{ corrupt latest state.json before bak recovery";
    fs::write(bak_data.join(STATE_FILENAME), corrupt_primary).unwrap();

    let bak_paths = AppPaths::with_roots(bak_data.clone(), None, bak_poe2);
    let mut bak_app =
        CompanionApp::new_with_config(&ctx, None, bak_paths, Duration::from_millis(20), false);
    assert!(
        bak_app
            .session
            .active_equipped_gear()
            .and_then(|m| m.get(&EquippedSlot::Weapon))
            .is_some(),
        "F3: valid state.json.bak gear must be recovered"
    );
    let bak_notice = bak_app
        .startup_notice
        .as_deref()
        .expect("F3: backup recovery MUST surface a non-empty startup_notice");
    assert!(
        bak_notice.contains("state.json.bak") && bak_notice.contains("corrupt"),
        "F3: startup_notice must inform user of .bak recovery and preserved corrupt file, got: {bak_notice}"
    );
    let bak_corrupt_files: Vec<_> = fs::read_dir(&bak_data)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("state.json.corrupt."))
        })
        .collect();
    assert_eq!(
        bak_corrupt_files.len(),
        1,
        "F3: corrupt state.json must be preserved before rewriting from .bak"
    );
    assert_eq!(fs::read(&bak_corrupt_files[0]).unwrap(), corrupt_primary);
    bak_app.release_background_workers();
}

#[test]
fn progression_stages_full_row_manual_selection_live_badge_no_snapback_and_resume_live() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let temp = tempfile::tempdir().expect("tempdir");
    let (ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.active_tab = AppTab::GearAndTrade;

    // Live character FrostRanger at Lv 34 -> Act 3 (index 4).
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 34,
    }));
    assert_eq!(app.selected_bracket_idx, 4);
    assert_eq!(
        app.session.live_stage_index_for_build("ice_shot_deadeye"),
        Some(4)
    );

    let size = Vec2::new(1280.0, 820.0);
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let texts_initial = render_frame(&ctx, &mut app, size, vec![]);

    // Locate the PROGRESSION STAGES section header so we inspect stage rows specifically
    // (not the top-rail Offline Act ComboBox which also displays "Act 3").
    let stages_header_y = texts_initial
        .iter()
        .find(|(t, _)| t == "PROGRESSION STAGES")
        .map(|(_, r)| r.bottom())
        .expect("PROGRESSION STAGES header");

    // Act 3 row carries the LIVE badge right next to it!
    let act3_rect = texts_initial
        .iter()
        .find(|(t, r)| t.contains("Act 3") && r.top() > stages_header_y)
        .map(|(_, r)| *r)
        .expect("Act 3 row in PROGRESSION STAGES");
    assert!(
        texts_initial
            .iter()
            .any(|(t, r)| t == "LIVE" && (r.center().y - act3_rect.center().y).abs() < 12.0),
        "Act 3 (live stage at Lv 34) must display LIVE badge"
    );

    // 1. Click middle blank space of Act 1 row (between "▸ Act 1" and "Lv 1-15") -> selects Act 1 (index 0)!
    let act1_lbl = texts_initial
        .iter()
        .find(|(t, r)| t.contains("Act 1") && r.top() > stages_header_y)
        .map(|(_, r)| *r)
        .expect("Act 1 label");
    let act1_lv = texts_initial
        .iter()
        .find(|(t, r)| t == "Lv 1-15" && r.top() > stages_header_y)
        .map(|(_, r)| *r)
        .expect("Act 1 level range");
    let act1_middle = Pos2::new(
        (act1_lbl.right() + act1_lv.left()) * 0.5,
        act1_lbl.center().y,
    );
    click_at(&ctx, &mut app, size, act1_middle);
    assert_eq!(
        app.selected_bracket_idx, 0,
        "clicking middle of Act 1 row must select Act 1 (index 0)"
    );
    assert_eq!(app.selected_tree_step_idx, 0);

    // 1b. T1: Click an indented Act 1 sub-stage row (Lv 6-14 -> index 1), then click its inline Edit button!
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let texts_act1_open = render_frame(&ctx, &mut app, size, vec![]);
    let sub_stage_rect = texts_act1_open
        .iter()
        .find(|(t, r)| t.contains("Lv 6-14") && r.top() > stages_header_y)
        .map(|(_, r)| *r)
        .expect("Act 1 Lv 6-14 sub-stage row must expand");
    click_at(&ctx, &mut app, size, sub_stage_rect.center());
    assert_eq!(
        app.selected_bracket_idx, 1,
        "T1: clicking indented sub-stage row must select stage index 1"
    );

    let texts_sub_sel = render_frame(&ctx, &mut app, size, vec![]);
    let edit_btn_rect = texts_sub_sel
        .iter()
        .find(|(t, r)| t == "Edit" && r.top() > stages_header_y)
        .map(|(_, r)| *r)
        .expect("Edit button on selected sub-stage row");
    click_at(&ctx, &mut app, size, edit_btn_rect.center());
    assert!(
        app.edit_stage_drawer_open,
        "T1: clicking Edit button on stage row must open Edit Stage drawer"
    );
    assert_eq!(
        app.selected_bracket_idx, 1,
        "T1: clicking Edit button must preserve selected stage index 1"
    );
    app.edit_stage_drawer_open = false;
    app.edit_stage_draft = None;

    // 2. Click Act 5 row -> selects Act 5 (index 6).
    let texts_after_act1 = render_frame(&ctx, &mut app, size, vec![]);
    let act5_lbl = texts_after_act1
        .iter()
        .find(|(t, _)| t.contains("Act 5"))
        .map(|(_, r)| *r)
        .expect("Act 5 label");
    click_at(&ctx, &mut app, size, act5_lbl.center());
    assert_eq!(app.selected_bracket_idx, 6);

    // 3. Click Maps row -> selects Maps (index 8).
    let texts_after_act5 = render_frame(&ctx, &mut app, size, vec![]);
    let maps_lbl = texts_after_act5
        .iter()
        .find(|(t, _)| t.contains("Maps"))
        .map(|(_, r)| *r)
        .expect("Maps label");
    click_at(&ctx, &mut app, size, maps_lbl.center());
    assert_eq!(app.selected_bracket_idx, 8);
    assert_eq!(app.selected_tree_step_idx, 8);

    // 4. While inspecting Maps, Act 3 STILL shows LIVE badge, and live ticks + tab/slot switches do NOT snap back!
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    let texts_maps = render_frame(&ctx, &mut app, size, vec![]);
    let stages_header_y_maps = texts_maps
        .iter()
        .find(|(t, _)| t == "PROGRESSION STAGES")
        .map(|(_, r)| r.bottom())
        .expect("PROGRESSION STAGES header");
    let act3_rect_now = texts_maps
        .iter()
        .find(|(t, r)| t.contains("Act 3") && r.top() > stages_header_y_maps)
        .map(|(_, r)| *r)
        .expect("Act 3 row while Maps selected");
    assert!(
        texts_maps
            .iter()
            .any(|(t, r)| t == "LIVE" && (r.center().y - act3_rect_now.center().y).abs() < 12.0),
        "Act 3 must remain badged LIVE while user manually inspects Maps"
    );
    assert!(
        texts_maps
            .iter()
            .any(|(t, _)| t.contains("Resume Live (Lv 34)")),
        "Resume Live (Lv 34) chip must remain visible while inspecting Maps"
    );

    // Deliver live level-up (Lv 35) and zone update -> must NOT snap back to Act 3!
    app.dispatch_session_event(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "FrostRanger".to_string(),
        class_name: "Deadeye".to_string(),
        level: 35,
    }));
    app.dispatch_session_event(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 35,
        zone_id: "G3_2".to_string(),
        seed: 777,
    }));
    assert_eq!(
        app.selected_bracket_idx, 8,
        "live level/zone updates must NOT snap back from manually selected Maps"
    );

    // Switch across all tabs and slots -> must NOT snap back!
    for tab in [
        AppTab::LevelingGuide,
        AppTab::PassiveTree,
        AppTab::GearAndTrade,
    ] {
        app.active_tab = tab;
        let _ = render_frame(&ctx, &mut app, size, vec![]);
    }
    app.selected_paper_doll_slot = EquippedSlot::Boots;
    let _ = render_frame(&ctx, &mut app, size, vec![]);
    assert_eq!(app.selected_bracket_idx, 8);

    // 5. Click "Resume Live (Lv 35)" chip -> snaps cleanly back to Act 3 (index 4)!
    let texts_before_resume = render_frame(&ctx, &mut app, size, vec![]);
    let resume_rect = texts_before_resume
        .iter()
        .find(|(t, _)| t.contains("Resume Live (Lv 35)"))
        .map(|(_, r)| *r)
        .expect("Resume Live (Lv 35) button must render");
    click_at(&ctx, &mut app, size, resume_rect.center());
    assert_eq!(
        app.selected_bracket_idx, 4,
        "clicking Resume Live must sync back to Act 3 (index 4)"
    );
    assert_eq!(app.selected_tree_step_idx, 4);
    assert!(!app.session.is_manual_stage_override("ice_shot_deadeye"));

    // 6. Immediately clicking Act 1 again still works freely (not locked after Resume Live)!
    let texts_after_resume = render_frame(&ctx, &mut app, size, vec![]);
    let act1_again = texts_after_resume
        .iter()
        .find(|(t, _)| t.contains("Act 1"))
        .map(|(_, r)| *r)
        .expect("Act 1 row after Resume Live");
    click_at(&ctx, &mut app, size, act1_again.center());
    assert_eq!(app.selected_bracket_idx, 0);

    app.release_background_workers();
}

#[test]
fn f10_cyclic_4_step_pob2_reload_undo_preserves_pasted_amulet_and_never_skips_intermediate_state() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    app.gear_clear_undo_stack.clear();

    // Configure two distinct PoB2 reference gear sets A (stage 0) and B (stage 1).
    let make_ref = |slot: EquippedSlot, class: &str, name: &str, base: &str| EquippedItem {
        slot,
        item_class: class.into(),
        rarity: ItemRarity::Rare,
        item_name: name.into(),
        base_type: base.into(),
        requires_level: Some(30),
        item_level: Some(32),
        physical_dps: Some(120),
        total_dps: Some(180),
        defenses: Default::default(),
        implicit_mods: vec![],
        mods: vec!["+60 to maximum Life".into()],
        socketed_items: vec![],
        is_unidentified: false,
        pasted_at_ms: 1,
        raw_clipboard_text: None,
    };
    let bow_a = make_ref(EquippedSlot::Weapon, "Bows", "PoB2 Bow A", "Dualstring Bow");
    let helm_a = make_ref(
        EquippedSlot::Helmet,
        "Helmets",
        "PoB2 Helm A",
        "Leather Hood",
    );
    let bow_b = make_ref(EquippedSlot::Weapon, "Bows", "PoB2 Bow B", "Guardian Bow");
    let helm_b = make_ref(
        EquippedSlot::Helmet,
        "Helmets",
        "PoB2 Helm B",
        "Shadow Hood",
    );

    {
        let pack = app.session.active_build_mut().unwrap();
        pack.brackets[0].pob2_reference_gear.clear();
        pack.brackets[0]
            .pob2_reference_gear
            .insert(EquippedSlot::Weapon, bow_a.clone());
        pack.brackets[0]
            .pob2_reference_gear
            .insert(EquippedSlot::Helmet, helm_a.clone());
        pack.brackets[1].pob2_reference_gear.clear();
        pack.brackets[1]
            .pob2_reference_gear
            .insert(EquippedSlot::Weapon, bow_b.clone());
        pack.brackets[1]
            .pob2_reference_gear
            .insert(EquippedSlot::Helmet, helm_b.clone());
    }

    // Exact cyclic 4-step sequence: empty -> Load A -> Load B -> Load A -> paste Amulet.
    assert!(app.session.active_equipped_gear().is_none());

    app.select_bracket_and_sync_step(0);
    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    let state_a = app.session.active_equipped_gear().unwrap().clone();
    assert_eq!(state_a[&EquippedSlot::Weapon].item_name, "PoB2 Bow A");

    app.select_bracket_and_sync_step(1);
    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    let state_b = app.session.active_equipped_gear().unwrap().clone();
    assert_eq!(state_b[&EquippedSlot::Weapon].item_name, "PoB2 Bow B");

    app.select_bracket_and_sync_step(0);
    assert_eq!(app.apply_load_pob2_reference_gear(false), 2);
    assert_eq!(
        app.session.active_equipped_gear().unwrap()[&EquippedSlot::Weapon].item_name,
        "PoB2 Bow A"
    );

    let fresh_amulet_raw = "Item Class: Amulets\nRarity: Rare\nCyclic Amulet\nAmber Amulet\n--------\nRequires: Level 32\n--------\nItem Level: 35\n--------\n+24 to Strength (implicit)\n--------\n+62 to maximum Life\n+20% to all Elemental Resistances\n";
    let paste_out =
        app.paste_equipped_gear_from_text(fresh_amulet_raw.to_string(), Some(EquippedSlot::Amulet));
    assert_eq!(paste_out.equipped_slots.len(), 1);
    let pasted_amulet = app.session.active_equipped_gear().unwrap()[&EquippedSlot::Amulet].clone();

    // Undo #1 -> restores B + Amulet.
    assert!(app.undo_last_gear_clear() > 0);
    let mut expected_b = state_b;
    expected_b.insert(EquippedSlot::Amulet, pasted_amulet.clone());
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_b,
        "F10: Undo #1 must restore B + Amulet"
    );

    // Undo #2 -> restores A + Amulet (MUST NOT skip intermediate A!).
    assert!(app.undo_last_gear_clear() > 0);
    let mut expected_a = state_a;
    expected_a.insert(EquippedSlot::Amulet, pasted_amulet.clone());
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_a,
        "F10: Undo #2 must restore intermediate A + Amulet instead of skipping A"
    );

    // Undo #3 -> restores initial empty + Amulet.
    assert!(app.undo_last_gear_clear() > 0);
    let mut expected_empty = BTreeMap::new();
    expected_empty.insert(EquippedSlot::Amulet, pasted_amulet);
    assert_eq!(
        app.session.active_equipped_gear().unwrap(),
        &expected_empty,
        "F10: Undo #3 must restore empty pre-load state while preserving Amulet"
    );
    assert!(!app.has_gear_clear_undo_for_active_build());

    app.release_background_workers();
}

#[test]
fn f11_non_paste_direct_flush_paths_surface_bak_warning_toast_and_startup_notice() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);
    app.select_build_and_sync("ice_shot_deadeye".to_string());

    // Ensure state.json exists, then block state.json.bak by replacing it with a directory.
    app.flush_state_atomic().expect("initial flush");
    let bak_path = app.paths.data_dir.join(STATE_BACKUP_FILENAME);
    let _ = fs::remove_file(&bak_path);
    fs::create_dir_all(&bak_path).unwrap();

    // 1. Direct flush_state_atomic() with modified session must succeed AND surface a .bak error toast!
    app.toast = None;
    app.session.trade2_settings.league = "Standard".to_string();
    app.flush_state_atomic()
        .expect("flush_state_atomic succeeds even when .bak fails");
    let flush_toast = app
        .toast
        .as_ref()
        .expect("F11: flush_state_atomic must set warning toast when .bak is unwritable");
    assert!(
        flush_toast.is_error && flush_toast.text.contains(STATE_BACKUP_FILENAME),
        "F11: flush_state_atomic toast must mention {STATE_BACKUP_FILENAME} as error, got: {:?}",
        flush_toast.text
    );

    // 2. apply_paths_from_settings() with a new Client.txt path must surface .bak warning toast
    //    instead of masking it with "Saved local paths.".
    let log_file = temp.path().join("Client.txt");
    fs::write(
        &log_file,
        "2026/12/29 10:00:00 100 aabbccdd [INFO Client 1] [SCENE] Set Source [Clearfell]\n",
    )
    .unwrap();
    app.toast = None;
    app.settings_client_log_input = log_file.display().to_string();
    app.apply_paths_from_settings();
    let paths_toast = app
        .toast
        .as_ref()
        .expect("F11: apply_paths_from_settings must set warning toast when .bak is unwritable");
    assert!(
        paths_toast.is_error && paths_toast.text.contains(STATE_BACKUP_FILENAME),
        "F11: apply_paths_from_settings must not mask .bak warning, got: {:?} (is_error={})",
        paths_toast.text,
        paths_toast.is_error
    );
    app.release_background_workers();

    // 3. Startup seed persistence with unwritable .bak surfaces warning in startup_notice.
    let temp_start = tempfile::tempdir().expect("tempdir_start");
    let data_dir = temp_start.path().join("data");
    let poe2_dir = temp_start.path().join("poe2");
    let start_log = temp_start.path().join("Client.txt");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&poe2_dir).unwrap();
    fs::write(
        &start_log,
        "2026/12/29 10:00:00 100 aabbccdd [INFO Client 1] [SCENE] Set Source [Clearfell]\n",
    )
    .unwrap();
    let seed_session = CompanionSession::new();
    save_session_atomic(&data_dir, &seed_session).unwrap();
    let start_bak = data_dir.join(STATE_BACKUP_FILENAME);
    let _ = fs::remove_file(&start_bak);
    fs::create_dir_all(&start_bak).unwrap();

    let ctx2 = egui::Context::default();
    let paths2 = AppPaths::with_roots(data_dir, Some(start_log), poe2_dir);
    let mut start_app =
        CompanionApp::new_with_config(&ctx2, None, paths2, Duration::from_millis(20), false);
    let notice = start_app
        .startup_notice
        .as_deref()
        .expect("F11: startup seed save with unwritable .bak must surface startup_notice");
    assert!(
        notice.contains(STATE_BACKUP_FILENAME),
        "F11: startup_notice must mention {STATE_BACKUP_FILENAME}, got: {notice}"
    );
    start_app.release_background_workers();
}

#[test]
fn f12_deleting_active_build_closes_clear_gear_modal_and_prunes_only_deleted_build_undo() {
    let _guard = TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let temp = tempfile::tempdir().expect("tempdir");
    let (_ctx, mut app) = build_isolated_app(&temp);

    // Equip and create an undo snapshot on a secondary build so we verify it is NOT pruned.
    app.select_build_and_sync("eclipse_blade_assassin".to_string());
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[0].1.to_string(),
        Some(EquippedSlot::Weapon),
    );
    assert!(app.clear_equipped_slot_with_undo(EquippedSlot::Weapon));
    assert!(app.has_gear_clear_undo_for_active_build());

    // Switch to ice_shot_deadeye, equip gear, create an undo snapshot, and open Clear Gear modal.
    app.select_build_and_sync("ice_shot_deadeye".to_string());
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[0].1.to_string(),
        Some(EquippedSlot::Weapon),
    );
    let _ = app.paste_equipped_gear_from_text(
        FIXTURE_15_SLOTS[2].1.to_string(),
        Some(EquippedSlot::Helmet),
    );
    assert!(app.clear_equipped_slot_with_undo(EquippedSlot::Helmet));
    assert!(app.request_clear_all_equipped_gear());
    assert!(app.confirm_clear_all_gear_open);
    assert!(
        app.gear_clear_undo_stack
            .iter()
            .any(|u| u.build_id == "ice_shot_deadeye")
    );

    // Delete active build -> modal closes and deadeye undo snapshots are pruned cleanly.
    app.confirm_delete_build("ice_shot_deadeye".to_string());
    assert!(
        !app.confirm_clear_all_gear_open,
        "F12: deleting the active build must close confirm_clear_all_gear_open"
    );
    assert!(
        !app.gear_clear_undo_stack
            .iter()
            .any(|u| u.build_id == "ice_shot_deadeye"),
        "F12: deleting the active build must prune undo snapshots for the deleted build"
    );
    assert!(
        app.gear_clear_undo_stack
            .iter()
            .any(|u| u.build_id == "eclipse_blade_assassin"),
        "F12: deleting one build must keep undo snapshots belonging to other builds intact"
    );

    app.release_background_workers();
}
