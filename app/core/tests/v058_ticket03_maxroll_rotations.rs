use nem_poe2_core::{
    CompanionSession, bundled_build_packs, parse_maxroll_planner_json_with_warnings,
};

#[test]
fn lexical_rotation_container_routes_to_stage_sections_with_canonical_names_and_zero_legacy() {
    // Mirrors live Maxroll PoE 2 1.0 `eclipse-blade-of-night-assassin` schema:
    // 0 legacy `skillRotations`, `notesVersion 4` Lexical `rotation-container` nodes in `widgetNotes.skills`.
    let data = serde_json::json!({
        "activeProfile": 0,
        "items": {},
        "profiles": [{
            "name": "Act 1-6",
            "buildMetadata": { "minLevel": 1 },
            "widgetNotes": {
                "skills": {
                    "root": {
                        "children": [
                            {
                                "type": "rotation-container",
                                "children": [
                                    { "type": "rotation-title", "children": [{ "type": "text", "text": "Bossing" }] },
                                    {
                                        "type": "rotation",
                                        "data": {
                                            "opener": [
                                                { "entity": { "name": "Shroud" }, "hint": "Pre-buff" },
                                                { "entity": { "name": "Bloodstalker" } }
                                            ],
                                            "loop": [
                                                { "entity": { "name": "Blade of Night" } },
                                                { "entity": { "name": "Shadow Assault" } }
                                            ]
                                        }
                                    }
                                ]
                            },
                            {
                                "type": "rotation-container",
                                "children": [
                                    { "type": "rotation-title", "children": [{ "type": "text", "text": "Mapping Clear" }] },
                                    {
                                        "type": "rotation",
                                        "data": {
                                            "loop": [
                                                { "entity": { "name": "Blade of Night" } },
                                                { "entity": { "name": "Shadow Assault" } }
                                            ]
                                        }
                                    }
                                ]
                            },
                            {
                                "type": "rotation-container",
                                "children": [
                                    {
                                        "type": "rotation",
                                        "data": {
                                            "opener": [{ "entity": { "name": "Eclipse" } }]
                                        }
                                    }
                                ]
                            }
                        ]
                    }
                }
            },
            "skillRotations": [],
            "passives": { "active": 0, "variants": [] },
            "skills": {
                "step": 0,
                "steps": [{
                    "name": "Act 1",
                    "buildMetadata": { "minLevel": 1 },
                    "skills": [{ "gems": [{ "id": "Metadata/Items/Gems/SkillGemIceShot" }] }]
                }]
            },
            "equipment": { "active": 0, "variants": [] }
        }]
    });
    let envelope = serde_json::json!({
        "id": "eclipse_rot_test",
        "name": "Eclipse Blade Test",
        "author": "Maxroll",
        "class": "Shadow1",
        "data": serde_json::to_string(&data).unwrap()
    });

    let parsed = parse_maxroll_planner_json_with_warnings(&envelope.to_string(), None, None)
        .expect("parse maxroll");
    let rots = parsed.pack.brackets[0]
        .stage_sections
        .get("rotations")
        .expect("rotations routed from Lexical rotation-container");
    let lines: Vec<&str> = rots.lines().collect();
    assert_eq!(
        lines,
        vec![
            "Bossing (Opener): Shroud (Pre-buff) -> Bloodstalker",
            "Bossing (Loop): Blade of Night -> Shadow Assault",
            "Mapping Clear: Blade of Night -> Shadow Assault",
            "Opener: Eclipse",
        ]
    );
}

#[test]
fn canonical_dedup_keeps_richer_lexical_entry_and_retains_unique_legacy_entries() {
    let data = serde_json::json!({
        "activeProfile": 0,
        "items": {},
        "profiles": [{
            "name": "Campaign",
            "buildMetadata": { "minLevel": 16 },
            "widgetNotes": {
                "skills": {
                    "root": {
                        "children": [{
                            "type": "rotation-container",
                            "children": [
                                { "type": "rotation-title", "children": [{ "type": "text", "text": "Boss" }] },
                                {
                                    "type": "rotation",
                                    "data": {
                                        "opener": [
                                            { "entity": { "name": "Freezing Mark" }, "hint": "Mark boss" },
                                            { "entity": { "name": "Barrage" } }
                                        ],
                                        "loop": [
                                            { "entity": { "name": "Ice Shot" } },
                                            { "entity": { "name": "Snipe" }, "hint": "On Freeze" }
                                        ]
                                    }
                                }
                            ]
                        }]
                    }
                }
            },
            "skillRotations": [
                {
                    "name": "Boss",
                    "groups": [
                        { "gems": [{ "name": "Ice Shot" }, { "name": "Ice Shot" }], "text": "" },
                        { "gems": [{ "name": "Snipe" }], "text": "Burst" }
                    ]
                },
                {
                    "name": "Map Clear",
                    "groups": [
                        { "gems": [{ "name": "Ice-Tipped Arrows" }], "text": "" },
                        { "gems": [{ "name": "Ice Shot" }], "text": "" }
                    ]
                }
            ],
            "passives": { "active": 0, "variants": [] },
            "skills": {
                "step": 0,
                "steps": [{
                    "name": "Act 2",
                    "buildMetadata": { "minLevel": 16 },
                    "skills": [{ "gems": [{ "id": "Metadata/Items/Gems/SkillGemIceShot" }] }]
                }]
            },
            "equipment": { "active": 0, "variants": [] }
        }]
    });
    let envelope = serde_json::json!({
        "id": "dedup_rot_test",
        "name": "Dedup Rotation Test",
        "author": "Maxroll",
        "class": "Ranger1",
        "data": serde_json::to_string(&data).unwrap()
    });

    let parsed = parse_maxroll_planner_json_with_warnings(&envelope.to_string(), None, None)
        .expect("parse maxroll");
    let rots = parsed.pack.brackets[0]
        .stage_sections
        .get("rotations")
        .expect("merged rotations present");
    let lines: Vec<&str> = rots.lines().collect();

    // Legacy "Boss: Ice Shot x2 -> Snipe (Burst)" shares normalized_base_title="boss" and
    // ordered_base_gem_names=["ice shot", "snipe"] with Lexical "Boss (Loop)", so it is deduped.
    // Unique legacy "Map Clear" is retained!
    assert_eq!(
        lines,
        vec![
            "Boss (Opener): Freezing Mark (Mark boss) -> Barrage",
            "Boss (Loop): Ice Shot -> Snipe (On Freeze)",
            "Map Clear: Ice-Tipped Arrows -> Ice Shot",
        ]
    );
}

#[test]
fn all_three_bundled_starters_carry_rotations_and_refresh_protects_user_modified() {
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);
    for pack in &packs {
        for bracket in &pack.brackets {
            let rots = bracket
                .stage_sections
                .get("rotations")
                .map(String::as_str)
                .unwrap_or_default();
            assert!(
                !rots.trim().is_empty(),
                "bundled starter {}[{}] must have non-empty stage_sections[\"rotations\"]",
                pack.id,
                bracket.id
            );
        }
    }

    // refresh_bundled_presets preserves user_modified builds while refreshing unmodified ones.
    let mut session = CompanionSession::new();
    let deadeye = session
        .builds
        .iter_mut()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    deadeye.user_modified = true;
    deadeye.brackets[0].stage_sections.insert(
        "rotations".to_string(),
        "Custom: My Custom Combo".to_string(),
    );

    let assassin = session
        .builds
        .iter_mut()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assassin.user_modified = false;
    assassin.brackets[0].stage_sections.remove("rotations");

    session.refresh_bundled_presets();

    let deadeye_after = session
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(
        deadeye_after.brackets[0]
            .stage_sections
            .get("rotations")
            .map(String::as_str),
        Some("Custom: My Custom Combo")
    );
    let assassin_after = session
        .builds
        .iter()
        .find(|b| b.id == "eclipse_blade_assassin")
        .unwrap();
    assert!(
        assassin_after.brackets[0]
            .stage_sections
            .get("rotations")
            .is_some_and(|r| !r.trim().is_empty()),
        "unmodified starter must receive updated rotations on refresh_bundled_presets"
    );
}
