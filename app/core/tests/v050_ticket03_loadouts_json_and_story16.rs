//! Ticket 03 unit tests:
//! - Loadout CRUD (`CreateBlankLoadout`, `DuplicateBuildPack`, `BindCharacter`, `DeleteBuildPack`, `RestoreStarterBuilds`)
//! - Stage mutations (`UpdateStage`, `SplitStage`, `MergeAdjacentStages`)
//! - Plan-only Build Loadout JSON export/import with reserved `STARTER_BUILD_IDS` protection
//! - Story 16 live `Client.txt` auto-advance, manual stage override, and `"Resume Live (Lv X)"`

use std::collections::BTreeMap;

use nem_poe2_core::{
    AttributeChoice, BuildSource, CompanionSession, EquippedItem, EquippedSlot, ItemRarity,
    LogEvent, ManualStatOffset, ResistancePenaltyStage, SessionEffect, SessionEvent,
    bundled_build_pack_by_id, export_build_loadout_json, load_embedded_tree,
    realistic_campaign_main_passive_budget,
};

#[test]
fn create_blank_loadout_and_bind_character_enforce_custom_json_and_reserved_ids() {
    let mut session = CompanionSession::new();
    let (id, fx) =
        session.create_blank_loadout("Ice Shot Deadeye", "Ranger", Some("Deadeye"), None);
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    // Must NEVER hijack canonical starter ID `ice_shot_deadeye`!
    assert_ne!(id, "ice_shot_deadeye");
    assert!(id.starts_with("ice_shot_deadeye-"));
    assert_eq!(session.active_build_id, id);

    let pack = session.active_build().unwrap();
    assert_eq!(pack.source, BuildSource::CustomJson);
    assert!(pack.user_modified);
    assert!(pack.accepts_class("Ranger"));
    assert_eq!(pack.ascendancy.as_deref(), Some("Deadeye"));
    assert_eq!(pack.brackets.len(), 7);
    assert_eq!(pack.tree_steps.len(), 7);
    assert_eq!(pack.brackets[0].act_hint, "Act 1");
    assert_eq!(pack.brackets[6].act_hint, "Mapping");

    // Bind & unbind character name.
    let fx_bind = session.apply(SessionEvent::BindCharacter {
        build_id: id.clone(),
        character_name: Some("  FrostRanger  ".to_string()),
    });
    assert!(fx_bind.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(
        session.active_build().unwrap().character_name.as_deref(),
        Some("FrostRanger")
    );
    assert_eq!(
        session.local_status.character_name.as_deref(),
        Some("FrostRanger")
    );

    let fx_unbind = session.apply(SessionEvent::BindCharacter {
        build_id: id.clone(),
        character_name: Some("   ".to_string()),
    });
    assert!(fx_unbind.contains(&SessionEffect::PersistSnapshot));
    assert_eq!(session.active_build().unwrap().character_name, None);
}

#[test]
fn duplicate_build_pack_is_plan_only_preserving_pob2_gear_with_clean_character_state() {
    let mut session = CompanionSession::new();
    let src_id = "ice_shot_deadeye".to_string();

    // Attach personal character state AND plan-only pob2_reference_gear to source build.
    session.apply(SessionEvent::BindCharacter {
        build_id: src_id.clone(),
        character_name: Some("MyLiveChar".to_string()),
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: src_id.clone(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 100,
    });
    session.apply(SessionEvent::SetManualStatOffset {
        build_id: src_id.clone(),
        offset: ManualStatOffset {
            str_offset: 12,
            ..Default::default()
        },
    });
    let sample_ref_item = EquippedItem {
        slot: EquippedSlot::Weapon,
        item_name: "Ref Bow".into(),
        base_type: "Dualstring Bow".into(),
        item_class: "Bows".into(),
        rarity: ItemRarity::Rare,
        item_level: Some(30),
        requires_level: Some(28),
        implicit_mods: vec!["+10 to Dexterity".into()],
        mods: vec!["+50 to maximum Life".into()],
        socketed_items: Vec::new(),
        physical_dps: None,
        total_dps: None,
        defenses: Default::default(),
        is_unidentified: false,
        pasted_at_ms: 0,
        raw_clipboard_text: None,
    };
    session
        .builds
        .iter_mut()
        .find(|b| b.id == src_id)
        .unwrap()
        .brackets[0]
        .pob2_reference_gear
        .insert(EquippedSlot::Weapon, sample_ref_item.clone());
    session
        .equipped_gear
        .entry(src_id.clone())
        .or_default()
        .insert(EquippedSlot::Weapon, sample_ref_item);

    let (copy_id, fx) = session
        .duplicate_build_pack(&src_id)
        .expect("duplicate starter");
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    assert_ne!(copy_id, src_id);
    assert_eq!(session.active_build_id, copy_id);

    let copy = session.active_build().unwrap();
    assert!(copy.name.ends_with(" (Copy)"));
    assert_eq!(copy.source, BuildSource::CustomJson);
    assert!(copy.user_modified);
    assert_eq!(copy.character_name, None);
    // Plan-only fields preserved:
    assert_eq!(copy.brackets[0].pob2_reference_gear.len(), 1);
    assert_eq!(copy.recommended_quest_choices.len(), 6);
    // Character state strictly clean:
    assert!(!session.equipped_gear.contains_key(&copy_id));
    assert!(!session.bonuses_by_build.contains_key(&copy_id));
    assert!(!session.manual_stat_offsets.contains_key(&copy_id));
    assert_eq!(session.local_status.level, 1);
}

#[test]
fn split_merge_and_update_stage_enforce_deterministic_rules_and_mark_user_modified() {
    let mut session = CompanionSession::new();
    let build_id = "ice_shot_deadeye".to_string();
    session.apply(SessionEvent::SelectBuild {
        build_id: build_id.clone(),
    });
    assert!(!session.active_build().unwrap().user_modified);

    // Deadeye Act 2 is bracket index 3 (Lv 16-32, 39 main + 2 asc = 41 passives).
    let act2_idx = 3usize;
    let orig_len = session.active_build().unwrap().brackets.len();
    assert_eq!(
        session.active_build().unwrap().brackets[act2_idx].min_level,
        16
    );
    assert_eq!(
        session.active_build().unwrap().brackets[act2_idx].max_level,
        32
    );

    // Invalid split boundaries (<= min_level or > max_level) are rejected no-ops.
    assert!(
        session
            .apply(SessionEvent::SplitStage {
                build_id: build_id.clone(),
                stage_idx: act2_idx,
                split_level: 16,
            })
            .is_empty()
    );
    assert!(
        session
            .apply(SessionEvent::SplitStage {
                build_id: build_id.clone(),
                stage_idx: act2_idx,
                split_level: 33,
            })
            .is_empty()
    );

    // Valid split at Lv 25 -> [16, 24] + [25, 32].
    let fx = session.apply(SessionEvent::SplitStage {
        build_id: build_id.clone(),
        stage_idx: act2_idx,
        split_level: 25,
    });
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    let pack = session.active_build().unwrap();
    assert!(pack.user_modified);
    assert_eq!(pack.brackets.len(), orig_len + 1);
    assert_eq!(pack.tree_steps.len(), pack.brackets.len());
    let lower = &pack.brackets[act2_idx];
    let upper = &pack.brackets[act2_idx + 1];
    assert_eq!((lower.min_level, lower.max_level), (16, 24));
    assert_eq!((upper.min_level, upper.max_level), (25, 32));

    // Lower stage passives sliced cleanly to Lv 24 budget; upper retains full count.
    let graph = load_embedded_tree().expect("tree");
    let lower_main_count = lower
        .passive_node_ids
        .iter()
        .filter(|&&sid| {
            graph
                .index_by_skill_id(sid)
                .is_none_or(|i| graph.nodes[i].ascendancy.is_none())
        })
        .count();
    assert!(lower_main_count <= realistic_campaign_main_passive_budget(24));
    assert!(upper.passive_node_ids.len() > lower.passive_node_ids.len());

    // Edit lower & upper notes to verify distinct note concatenation on merge.
    let mut lower_edit = lower.clone();
    lower_edit.notes = "Lower Act 2 note".to_string();
    let mut upper_edit = upper.clone();
    upper_edit.notes = "Upper Act 2 note".to_string();
    session.apply(SessionEvent::UpdateStage {
        build_id: build_id.clone(),
        stage_idx: act2_idx,
        stage: lower_edit,
    });
    session.apply(SessionEvent::UpdateStage {
        build_id: build_id.clone(),
        stage_idx: act2_idx + 1,
        stage: upper_edit,
    });

    // Cross-Act merge (Act 2 upper [25,32] + Act 3 [33,45]) MUST be rejected!
    assert!(
        session
            .apply(SessionEvent::MergeAdjacentStages {
                build_id: build_id.clone(),
                first_stage_idx: act2_idx + 1,
            })
            .is_empty()
    );

    // Same-Act contiguous merge ([16,24] + [25,32]) succeeds and restores orig_len!
    let fx_merge = session.apply(SessionEvent::MergeAdjacentStages {
        build_id: build_id.clone(),
        first_stage_idx: act2_idx,
    });
    assert!(fx_merge.contains(&SessionEffect::PersistSnapshot));
    let merged_pack = session.active_build().unwrap();
    assert_eq!(merged_pack.brackets.len(), orig_len);
    let merged = &merged_pack.brackets[act2_idx];
    assert_eq!((merged.min_level, merged.max_level), (16, 32));
    assert_eq!(merged.notes, "Lower Act 2 note\nUpper Act 2 note");
}

#[test]
fn delete_purges_all_v040_and_v050_maps_and_json_import_reserves_deleted_starter_ids() {
    let mut session = CompanionSession::new();
    let bid = "ice_shot_deadeye".to_string();
    session.apply(SessionEvent::SelectBuild {
        build_id: bid.clone(),
    });

    // Populate EVERY per-build map (v0.4.0 + v0.5.0).
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: bid.clone(),
        bonus_id: "b1".into(),
        claimed: true,
        now_ms: 1,
    });
    session
        .dismissed_zone_bonuses_by_build
        .entry(bid.clone())
        .or_default()
        .insert("b2".into());
    session.apply(SessionEvent::SetSelectableAttributePick {
        build_id: bid.clone(),
        skill_id: 56651,
        choice: Some(AttributeChoice::Dex),
    });
    session.apply(SessionEvent::SetManualStatOffset {
        build_id: bid.clone(),
        offset: ManualStatOffset {
            dex_offset: 7,
            ..Default::default()
        },
    });
    session.apply(SessionEvent::SetOfflineManualOverride {
        build_id: bid.clone(),
        level: 22,
        stage: ResistancePenaltyStage::Act(2),
    });
    session.apply(SessionEvent::SetManualStageOverride {
        build_id: bid.clone(),
        manual: true,
    });
    session.apply(SessionEvent::SetCampaignQuestChoice {
        build_id: bid.clone(),
        choice_id: "venom_crypts".into(),
        option_id: Some("stun_threshold".into()),
    });

    // Export Deadeye JSON before deleting it!
    let exported = export_build_loadout_json(session.active_build().unwrap(), 1_700_000_000_000)
        .expect("export loadout json");

    // Delete starter `ice_shot_deadeye` -> EVERY per-build map must be purged.
    session.apply(SessionEvent::DeleteBuildPack {
        build_id: bid.clone(),
    });
    assert!(!session.builds.iter().any(|b| b.id == bid));
    assert!(!session.bonuses_by_build.contains_key(&bid));
    assert!(!session.dismissed_zone_bonuses_by_build.contains_key(&bid));
    assert!(!session.selectable_attribute_picks.contains_key(&bid));
    assert!(!session.manual_stat_offsets.contains_key(&bid));
    assert!(!session.offline_overrides.contains_key(&bid));
    assert!(!session.manual_stage_overrides.contains(&bid));
    assert!(!session.quest_choices_by_build.contains_key(&bid));

    // Modify another starter (`eclipse_blade_assassin`) to verify RestoreStarterBuilds preserves it.
    session.apply(SessionEvent::UpdateBracket {
        build_id: "eclipse_blade_assassin".into(),
        bracket_index: 0,
        vendor_regex: None,
        notes: Some("My custom Assassin note".into()),
    });

    // Import exported JSON whose `pack.id == "ice_shot_deadeye"` WHILE `ice_shot_deadeye` is deleted!
    // Must STILL reserve `STARTER_BUILD_IDS` -> disambiguated to `ice_shot_deadeye-2`!
    let (imported_id, _) = session
        .import_build_loadout_json(exported.as_bytes())
        .expect("import loadout json");
    assert_eq!(imported_id, "ice_shot_deadeye-2");
    let imported = session.active_build().unwrap();
    assert_eq!(imported.source, BuildSource::CustomJson);
    assert!(imported.user_modified);

    // Reject duplicate top-level envelope keys & oversized > 2 MiB payloads.
    let mut bad_env: serde_json::Value = serde_json::from_str(&exported).unwrap();
    bad_env.as_object_mut().unwrap().insert(
        "recommended_quest_choices".into(),
        serde_json::json!(BTreeMap::<String, String>::new()),
    );
    let bad_bytes = serde_json::to_vec(&bad_env).unwrap();
    assert!(session.import_build_loadout_json(&bad_bytes).is_err());
    let huge = vec![b' '; 2 * 1024 * 1024 + 1];
    assert!(session.import_build_loadout_json(&huge).is_err());

    // RestoreStarterBuilds recovers ONLY the deleted `ice_shot_deadeye` starter
    // without touching `ice_shot_deadeye-2` or overwriting the edited Assassin!
    session.apply(SessionEvent::RestoreStarterBuilds);
    assert!(session.builds.iter().any(|b| b.id == "ice_shot_deadeye"));
    assert!(session.builds.iter().any(|b| b.id == "ice_shot_deadeye-2"));
    let assassin = session
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert_eq!(assassin.brackets[0].notes, "My custom Assassin note");
}

#[test]
fn story16_live_auto_advance_manual_override_and_resume_live() {
    let mut session = CompanionSession::new();
    let bid = "ice_shot_deadeye".to_string();
    session.apply(SessionEvent::SelectBuild {
        build_id: bid.clone(),
    });

    // Set offline override first -> live Log must clear it!
    session.apply(SessionEvent::SetOfflineManualOverride {
        build_id: bid.clone(),
        level: 40,
        stage: ResistancePenaltyStage::Act(3),
    });
    assert!(session.offline_overrides.contains_key(&bid));

    // 1. Live LevelUp to Lv 15 (Ice Shot Swap, index 2) with manual_stage_override == false ->
    //    clears offline override AND emits BracketAdvanced!
    let fx1 = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "LiveRanger".into(),
        class_name: "Ranger".into(),
        level: 15,
    }));
    assert!(!session.offline_overrides.contains_key(&bid));
    assert!(fx1.iter().any(|e| matches!(
        e,
        SessionEffect::BracketAdvanced {
            bracket_index: 2,
            ..
        }
    )));
    assert_eq!(session.live_resume_level(&bid), None);

    // 2. User manually clicks Act 4 (sets manual_stage_override = true) ->
    //    live_resume_level exposes Some(15), and next LevelUp to Lv 20 MUST NOT auto-advance!
    session.apply(SessionEvent::SetManualStageOverride {
        build_id: bid.clone(),
        manual: true,
    });
    assert!(session.is_manual_stage_override(&bid));
    assert_eq!(session.live_resume_level(&bid), Some(15));

    let fx2 = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "LiveRanger".into(),
        class_name: "Ranger".into(),
        level: 20,
    }));
    assert!(
        !fx2.iter()
            .any(|e| matches!(e, SessionEffect::BracketAdvanced { .. })),
        "Story 16: manual_stage_override must suppress auto-advance"
    );
    assert_eq!(session.live_resume_level(&bid), Some(20));

    // 3. Clicking "Resume Live (Lv 20)" clears manual_stage_override and snaps to Act 2 (index 3)!
    let fx3 = session.apply(SessionEvent::ResumeLiveStage {
        build_id: bid.clone(),
    });
    assert!(fx3.contains(&SessionEffect::PersistSnapshot));
    assert!(!session.is_manual_stage_override(&bid));
    assert_eq!(session.live_resume_level(&bid), None);
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").unwrap();
    assert_eq!(
        session.saved_bracket_index_for_active_build(),
        deadeye.bracket_index_for_level(20)
    );
}
