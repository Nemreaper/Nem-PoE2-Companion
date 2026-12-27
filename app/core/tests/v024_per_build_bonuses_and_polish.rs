use std::fs;
use std::time::Instant;

use nem_poe2_core::{
    ActSource, BonusSyncDelta, CompanionSession, LanDeltaPayload, LogEvent, MAX_GEAR_PASTE_BYTES,
    PlayerSlot, PlayerStatus, SessionEffect, SessionEvent, bundled_build_pack_by_id,
    infer_live_act, load_session, parse_poe2_clipboard_items, resolve_display_act,
    save_session_atomic,
};

#[test]
fn per_build_bonuses_are_isolated_and_preserved_across_roundtrip_and_preset_refresh() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Switch to ice_shot_deadeye and claim b5 (Act 2 Spires of Garukhan: +10% Lightning Res).
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(session.active_build_claimed_bonus_count(), 0);

    let fx = session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b5".to_string(),
        claimed: true,
        now_ms: 10_000,
    });
    assert!(fx.contains(&SessionEffect::PersistSnapshot));
    assert!(session.is_active_build_bonus_claimed("b5"));
    assert_eq!(session.active_build_claimed_bonus_count(), 1);
    assert_eq!(session.active_build_claimed_totals().lightning_res, 10);

    // Switching to eclipse_blade_assassin MUST show 0/16 and b5 unchecked.
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert!(!session.is_active_build_bonus_claimed("b5"));
    assert_eq!(session.active_build_claimed_bonus_count(), 0);
    assert_eq!(session.active_build_claimed_totals().lightning_res, 0);

    // Claiming b1 on eclipse_blade_assassin must not affect ice_shot_deadeye.
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "eclipse_blade_assassin".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 10_001,
    });
    assert_eq!(session.active_build_claimed_bonus_count(), 1);
    assert!(session.is_build_bonus_claimed("eclipse_blade_assassin", "b1"));
    assert!(!session.is_build_bonus_claimed("eclipse_blade_assassin", "b5"));
    assert!(session.is_build_bonus_claimed("ice_shot_deadeye", "b5"));
    assert!(!session.is_build_bonus_claimed("ice_shot_deadeye", "b1"));

    // Atomic save + reload (which runs refresh_bundled_presets) preserves both builds cleanly.
    let temp = tempfile::tempdir().expect("tempdir");
    save_session_atomic(temp.path(), &session).expect("save_session_atomic");
    let mut loaded = load_session(temp.path())
        .expect("load_session")
        .expect("session present");
    loaded.refresh_bundled_presets();

    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b5"));
    assert!(!loaded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(loaded.is_build_bonus_claimed("eclipse_blade_assassin", "b1"));
    assert!(!loaded.is_build_bonus_claimed("eclipse_blade_assassin", "b5"));
    assert_eq!(loaded.active_build_id, "eclipse_blade_assassin");
    assert_eq!(loaded.active_build_claimed_bonus_count(), 1);

    // Switching back to ice_shot_deadeye restores its 1/16 state.
    loaded.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    assert_eq!(loaded.active_build_claimed_bonus_count(), 1);
    assert!(loaded.is_active_build_bonus_claimed("b5"));
}

#[test]
fn legacy_v023_state_json_migrates_bonus_claims_cleanly_without_duplicating_sibling_builds() {
    // Construct a legacy v0.2.3 session with bonus_claims for both player slots,
    // stripping v0.2.4 fields (`bonuses_by_build`, `bonuses_migrated_v024`).
    let mut legacy = CompanionSession::new(PlayerSlot::David);
    legacy.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    legacy.apply(SessionEvent::ToggleBonus {
        bonus_id: "b1".to_string(),
        player_slot: PlayerSlot::David,
        claimed: true,
        now_ms: 1000,
    });
    legacy.apply(SessionEvent::ToggleBonus {
        bonus_id: "b5".to_string(),
        player_slot: PlayerSlot::David,
        claimed: true,
        now_ms: 1001,
    });
    legacy.apply(SessionEvent::ToggleBonus {
        bonus_id: "b2".to_string(),
        player_slot: PlayerSlot::Dj,
        claimed: true,
        now_ms: 1002,
    });
    // Claimed then unclaimed bonus must NOT migrate as claimed.
    legacy.apply(SessionEvent::ToggleBonus {
        bonus_id: "b3".to_string(),
        player_slot: PlayerSlot::David,
        claimed: true,
        now_ms: 1003,
    });
    legacy.apply(SessionEvent::ToggleBonus {
        bonus_id: "b3".to_string(),
        player_slot: PlayerSlot::David,
        claimed: false,
        now_ms: 1004,
    });

    let mut raw_val = serde_json::to_value(&legacy).expect("to_value");
    let obj = raw_val.as_object_mut().expect("object");
    obj.remove("bonuses_by_build");
    obj.remove("bonuses_migrated_v024");

    let temp = tempfile::tempdir().expect("tempdir");
    fs::write(
        temp.path().join("state.json"),
        serde_json::to_vec_pretty(&raw_val).expect("serialize"),
    )
    .expect("write legacy state.json");

    let mut loaded = load_session(temp.path())
        .expect("load legacy state.json")
        .expect("session present");

    assert!(loaded.bonuses_migrated_v024);
    // Player 1's active build (`ice_shot_deadeye`) gets slot 1's claimed bonuses.
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b5"));
    assert!(!loaded.is_build_bonus_claimed("ice_shot_deadeye", "b3"));
    assert_eq!(loaded.active_build_claimed_bonus_count(), 2);

    // Sibling slot-1 build (`eclipse_blade_assassin`) MUST NOT receive duplicated progress.
    assert!(!loaded.is_build_bonus_claimed("eclipse_blade_assassin", "b1"));
    assert!(!loaded.is_build_bonus_claimed("eclipse_blade_assassin", "b5"));

    // Partner's matching build (`minion_army_spirit_walker`) receives slot 2's claimed bonuses.
    assert!(loaded.is_build_bonus_claimed("minion_army_spirit_walker", "b2"));
    assert!(!loaded.is_build_bonus_claimed("minion_army_spirit_walker", "b1"));

    // Unchecking all bonuses on ice_shot_deadeye and reloading must NOT re-trigger migration.
    loaded.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: false,
        now_ms: 2000,
    });
    loaded.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b5".to_string(),
        claimed: false,
        now_ms: 2001,
    });
    save_session_atomic(temp.path(), &loaded).expect("save migrated");

    let reloaded = load_session(temp.path())
        .expect("reload migrated")
        .expect("session present");
    assert_eq!(reloaded.active_build_claimed_bonus_count(), 0);
    assert!(reloaded.is_build_bonus_claimed("minion_army_spirit_walker", "b2"));
}

#[test]
fn f1_gear_paste_rejects_oversized_clipboard_inputs_including_multibyte_utf8() {
    // 1. ASCII payload just over 64 KB.
    let oversized_ascii = "Item Class: Bows\n".repeat((MAX_GEAR_PASTE_BYTES / 17) + 4);
    assert!(oversized_ascii.len() > MAX_GEAR_PASTE_BYTES);

    let start = Instant::now();
    let res = parse_poe2_clipboard_items(&oversized_ascii);
    let elapsed = start.elapsed();

    assert!(res.items.is_empty());
    assert_eq!(res.errors.len(), 1);
    assert!(
        res.errors[0].contains("64 KB"),
        "expected clear 64 KB error, got: {}",
        res.errors[0]
    );
    assert!(
        elapsed.as_millis() < 250,
        "oversized rejection should be immediate, took {elapsed:?}"
    );

    // 2. Multi-byte UTF-8 payload (> 64 KB) must reject cleanly with zero slicing panic.
    let oversized_utf8 = "Item Class: Bows\n🔥—é日本語 ".repeat(4_000);
    assert!(oversized_utf8.len() > MAX_GEAR_PASTE_BYTES);

    let res_utf8 = parse_poe2_clipboard_items(&oversized_utf8);
    assert!(res_utf8.items.is_empty());
    assert_eq!(res_utf8.errors.len(), 1);
    assert!(res_utf8.errors[0].contains("too large"));

    // 3. Session reducer does not mutate equipped_gear or emit PersistSnapshot on oversized paste.
    let mut session = CompanionSession::new(PlayerSlot::David);
    let (outcome, effects) = session.apply_paste_equipped_gear(&oversized_utf8, None, 1_000);
    assert!(outcome.equipped_slots.is_empty());
    assert_eq!(outcome.errors.len(), 1);
    assert!(effects.is_empty());
    assert!(session.equipped_gear.is_empty());
}

#[test]
fn f3_entering_endgame_map_or_hideout_clears_stale_campaign_live_zone() {
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").expect("deadeye pack");
    let endgame_bracket = deadeye.brackets.last().expect("last bracket");

    let mut session = CompanionSession::new(PlayerSlot::David);
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });

    // Step 1: Enter Act 2 campaign zone -> LiveZone Act 2.
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 22,
        zone_id: "G2_5".to_string(),
        seed: 101,
    }));
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Spires of Garukhan".to_string(),
    }));
    assert_eq!(
        resolve_display_act(&session.local_status, endgame_bracket),
        (2, ActSource::LiveZone)
    );

    // Step 2: Enter endgame map (AreaGenerated without a subsequent SceneEntered) ->
    // stale friendly_zone MUST be cleared and resolve_display_act MUST fall back to Guide Fallback.
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 75,
        zone_id: "Map_Rustbowl".to_string(),
        seed: 202,
    }));
    assert_eq!(session.local_status.friendly_zone, None);
    let (_, src_map) = resolve_display_act(&session.local_status, endgame_bracket);
    assert_eq!(src_map, ActSource::BracketFallback);

    // Step 3: Even if a caller manually has both non-campaign zone_id and stale friendly_zone,
    // infer_live_act must prioritize zone_id and return None.
    let mut stale_status = PlayerStatus::new(PlayerSlot::David);
    stale_status.zone_id = Some("Map_SwampTower".to_string());
    stale_status.friendly_zone = Some("The Ardura Caravan".to_string());
    assert_eq!(infer_live_act(&stale_status), None);
    assert_eq!(
        resolve_display_act(&stale_status, endgame_bracket).1,
        ActSource::BracketFallback
    );

    // Step 4: Entering a campaign zone then a non-campaign Hideout via SceneEntered alone
    // clears stale campaign zone_id and resolves to BracketFallback.
    session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 24,
        zone_id: "G2_10".to_string(),
        seed: 303,
    }));
    assert_eq!(
        resolve_display_act(&session.local_status, endgame_bracket),
        (2, ActSource::LiveZone)
    );
    session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Oasis Hideout".to_string(),
    }));
    assert_eq!(session.local_status.zone_id, None);
    assert_eq!(
        resolve_display_act(&session.local_status, endgame_bracket).1,
        ActSource::BracketFallback
    );
}

#[test]
fn f2_switching_builds_diffs_and_broadcasts_lan_bonus_deltas_to_partner_session() {
    let mut p1 = CompanionSession::new(PlayerSlot::David);
    let mut p2 = CompanionSession::new(PlayerSlot::Dj);

    let forward_bonus_deltas =
        |effects: Vec<SessionEffect>, peer: &mut CompanionSession| -> usize {
            let mut count = 0usize;
            for fx in effects {
                if let SessionEffect::BroadcastLanDelta(LanDeltaPayload::Bonus(delta)) = fx {
                    peer.apply(SessionEvent::ApplyRemoteBonusDelta(delta));
                    count += 1;
                }
            }
            count
        };

    // Player 1 selects ice_shot_deadeye and checks b5 (Act 2 Spires of Garukhan).
    let fx_sel_deadeye = p1.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    forward_bonus_deltas(fx_sel_deadeye, &mut p2);

    let fx_claim_b5 = p1.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b5".to_string(),
        claimed: true,
        now_ms: 10_000,
    });
    assert_eq!(forward_bonus_deltas(fx_claim_b5, &mut p2), 1);
    assert!(p2.is_bonus_claimed("b5", PlayerSlot::David));

    // Player 1 switches to eclipse_blade_assassin (where b5 is NOT claimed):
    // handle_select_build MUST emit a Bonus delta clearing b5 for slot 1 on LAN!
    let fx_sel_assassin = p1.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let cleared_deltas = forward_bonus_deltas(fx_sel_assassin, &mut p2);
    assert_eq!(
        cleared_deltas, 1,
        "switching to eclipse_blade_assassin must broadcast 1 LAN delta clearing b5"
    );
    assert!(
        !p2.is_bonus_claimed("b5", PlayerSlot::David),
        "partner session must see slot 1 b5 unchecked after build switch"
    );
    assert!(!p1.is_bonus_claimed("b5", PlayerSlot::David));

    // Player 1 switches back to ice_shot_deadeye (where b5 IS claimed):
    // handle_select_build MUST emit a Bonus delta restoring b5 = true for slot 1 on LAN!
    let fx_back_deadeye = p1.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    let restored_deltas = forward_bonus_deltas(fx_back_deadeye, &mut p2);
    assert_eq!(
        restored_deltas, 1,
        "switching back to ice_shot_deadeye must broadcast 1 LAN delta restoring b5"
    );
    assert!(
        p2.is_bonus_claimed("b5", PlayerSlot::David),
        "partner session must see slot 1 b5 checked again after switching back"
    );
}

#[test]
fn f4_gear_paste_exact_65536_vs_65537_byte_boundaries_ascii_and_multibyte_utf8() {
    let base_tooltip = "Item Class: Bows\n\
Rarity: Rare\n\
Storm Song\n\
Dualstring Bow\n\
--------\n\
Item Level: 26\n\
--------\n\
+40 to Maximum Life\n";

    // 1. Exact 65,536-byte ASCII payload -> ACCEPTED.
    assert!(base_tooltip.len() < MAX_GEAR_PASTE_BYTES);
    let mut ascii_65536 = String::from(base_tooltip);
    ascii_65536.push_str(&" ".repeat(MAX_GEAR_PASTE_BYTES - base_tooltip.len()));
    assert_eq!(ascii_65536.len(), 65_536);
    let res_ok = parse_poe2_clipboard_items(&ascii_65536);
    assert!(
        res_ok.errors.is_empty(),
        "65,536-byte ASCII input must be accepted, got errors: {:?}",
        res_ok.errors
    );
    assert_eq!(res_ok.items.len(), 1);

    // 2. Exact 65,537-byte ASCII payload -> REJECTED.
    let mut ascii_65537 = ascii_65536;
    ascii_65537.push(' ');
    assert_eq!(ascii_65537.len(), 65_537);
    let res_err = parse_poe2_clipboard_items(&ascii_65537);
    assert!(res_err.items.is_empty());
    assert_eq!(res_err.errors.len(), 1);
    assert!(res_err.errors[0].contains("64 KB"));

    // 3. Multi-byte UTF-8 (< 65,536 chars) crossing 65,536 -> 65,537 bytes.
    // Pad with 4-byte '🔥' inside a metadata `{ ... }` line so tooltip parses cleanly.
    let prefix = format!("{base_tooltip}{{ ");
    let suffix = " }\n";
    let fixed_bytes = prefix.len() + suffix.len();
    let remaining = MAX_GEAR_PASTE_BYTES - fixed_bytes;
    let emoji_count = remaining / 4;
    let filler_spaces = remaining % 4;

    let mut utf8_65536 = String::with_capacity(MAX_GEAR_PASTE_BYTES + 4);
    utf8_65536.push_str(&prefix);
    for _ in 0..emoji_count {
        utf8_65536.push('🔥');
    }
    for _ in 0..filler_spaces {
        utf8_65536.push(' ');
    }
    utf8_65536.push_str(suffix);

    assert_eq!(utf8_65536.len(), 65_536);
    assert!(
        utf8_65536.chars().count() < 20_000,
        "char count must be well below 65,536"
    );
    let res_utf8_ok = parse_poe2_clipboard_items(&utf8_65536);
    assert!(
        res_utf8_ok.errors.is_empty(),
        "65,536-byte multi-byte UTF-8 input must be accepted, got errors: {:?}",
        res_utf8_ok.errors
    );
    assert_eq!(res_utf8_ok.items.len(), 1);

    // Add 1 byte -> 65,537 bytes (still < 20,000 chars) -> REJECTED cleanly with zero panic.
    let mut utf8_65537 = utf8_65536;
    utf8_65537.push(' ');
    assert_eq!(utf8_65537.len(), 65_537);
    assert!(utf8_65537.chars().count() < 20_000);
    let res_utf8_err = parse_poe2_clipboard_items(&utf8_65537);
    assert!(res_utf8_err.items.is_empty());
    assert_eq!(res_utf8_err.errors.len(), 1);
    assert!(res_utf8_err.errors[0].contains("64 KB"));
}

#[test]
fn f4_incoming_partner_lan_bonus_deltas_do_not_corrupt_local_bonuses_by_build() {
    let mut p1 = CompanionSession::new(PlayerSlot::David);
    p1.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    assert_eq!(p1.active_build_claimed_bonus_count(), 0);

    // Incoming partner bonus deltas arrive over LAN.
    for (seq, bid) in [(1, "b1"), (2, "b5")] {
        p1.apply(SessionEvent::ApplyRemoteBonusDelta(BonusSyncDelta {
            bonus_id: bid.to_string(),
            player_slot: PlayerSlot::Dj,
            claimed: true,
            updated_at_ms: 50_000 + seq,
            seq,
            writer_id: "partner".to_string(),
        }));
    }

    // Partner's slot claims mirror cleanly for read-only badge display.
    assert!(p1.is_bonus_claimed("b1", PlayerSlot::Dj));
    assert!(p1.is_bonus_claimed("b5", PlayerSlot::Dj));

    // Local active build's per-build bonuses remain 100% untouched.
    assert_eq!(p1.active_build_claimed_bonus_count(), 0);
    assert!(!p1.is_active_build_bonus_claimed("b1"));
    assert!(!p1.is_active_build_bonus_claimed("b5"));
    assert!(p1.bonuses_by_build.is_empty());
}

#[test]
fn f4_zone_bonus_prompt_respects_active_build_not_sibling_build() {
    let mut session = CompanionSession::new(PlayerSlot::David);

    // Claim b2 (Freythorn, G1_12) on ice_shot_deadeye.
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b2".to_string(),
        claimed: true,
        now_ms: 1_000,
    });

    // Entering G1_12 on ice_shot_deadeye (where b2 is already claimed) must NOT prompt.
    let fx_deadeye = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 6,
        zone_id: "G1_12".to_string(),
        seed: 1,
    }));
    assert!(
        !fx_deadeye
            .iter()
            .any(|e| matches!(e, SessionEffect::PromptPermanentBonus { .. })),
        "already-claimed bonus on active build must not prompt"
    );
    assert!(session.active_zone_prompt.is_none());

    // Switch to eclipse_blade_assassin (where b2 is NOT claimed) and enter G1_12 -> MUST prompt!
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let fx_assassin = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 6,
        zone_id: "G1_12".to_string(),
        seed: 2,
    }));
    assert!(
        fx_assassin.contains(&SessionEffect::PromptPermanentBonus {
            bonus_id: "b2".to_string(),
            zone_label: "Freythorn".to_string(),
            requires_right_click: true,
        }),
        "unclaimed bonus on active build must prompt even if sibling build claimed it"
    );
    assert_eq!(
        session
            .active_zone_prompt
            .as_ref()
            .map(|p| p.bonus_id.as_str()),
        Some("b2")
    );
}
