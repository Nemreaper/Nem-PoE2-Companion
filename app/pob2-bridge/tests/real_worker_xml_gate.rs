//! Real-worker XML integration gate (`F12`, `Rev3-F6`, `Rev4-F3`, `IN3`).
//!
//! Marked `#[ignore]` so `cargo test --locked --workspace` runs cleanly before
//! `Scripts/Build-PoB2-Runtime.py` stages `app/target/pob2-runtime/`.
//! Run explicitly locally and in CI with:
//! `cargo test --locked -p nem-poe2-pob2-bridge --test real_worker_xml_gate -- --ignored`

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use base64::Engine as _;
use nem_poe2_core::{
    BuildImportInput, EquippedSlot, bundled_build_pack_by_id, import_build,
    parse_poe2_clipboard_items,
};
use nem_poe2_pob2_bridge::{
    Pob2EnginePort, Pob2Fidelity, Pob2XmlInput, RuntimeSource, SubprocessPob2Adapter,
    SubprocessPob2Config, WorkerSwapRequest, build_pob2_eval_xml, equipped_slot_to_pob2_slot_name,
};

fn staged_runtime_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("POB2_RUNTIME_DIR") {
        let p = PathBuf::from(env_dir);
        if p.join("pob2-worker.exe").is_file() {
            return p;
        }
    }
    let default = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/pob2-runtime");
    assert!(
        default.join("pob2-worker.exe").is_file(),
        "staged pob2-runtime not found at '{}'; run Scripts/Build-PoB2-Runtime.py first",
        default.display()
    );
    default
}

const CANDIDATE_BOOTS_CLIPBOARD: &str = r#"Item Class: Boots
Rarity: Rare
Storm Stride
Rawhide Boots
--------
Evasion Rating: 55
--------
Item Level: 22
--------
+85 to maximum Life
+28% to Fire Resistance
20% increased Movement Speed"#;

const STARTER_EQUIPPED_BOOTS_CLIPBOARD: &str = r#"Item Class: Boots
Rarity: Magic
Worn Boots
Rawhide Boots
--------
Evasion Rating: 18
--------
Item Level: 10
--------
+15 to maximum Life"#;

#[test]
#[ignore = "requires staged app/target/pob2-runtime/ (run with -- --ignored)"]
fn real_worker_synthesized_starter_xml_gate() {
    let runtime_dir = staged_runtime_dir();
    let build = bundled_build_pack_by_id("ice_shot_deadeye").expect("ice_shot_deadeye starter");
    let bracket = &build.brackets[1]; // Act 2 bracket with active bow skills

    let parsed = parse_poe2_clipboard_items(STARTER_EQUIPPED_BOOTS_CLIPBOARD);
    assert!(!parsed.items.is_empty(), "parse starter boots");
    let equipped_boots = parsed.items[0]
        .clone()
        .into_equipped(EquippedSlot::Boots, 1);
    let mut equipped = BTreeMap::new();
    equipped.insert(EquippedSlot::Boots, equipped_boots);

    let built = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket,
        effective_level: 24,
        effective_allocated_nodes: &bracket.passive_node_ids,
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("synthesize starter XML");
    assert!(
        matches!(built.fidelity, Pob2Fidelity::Estimated { .. }),
        "bundled starter must report Est. PoB2"
    );

    let mut adapter = SubprocessPob2Adapter::new(SubprocessPob2Config::new(
        RuntimeSource::Directory(runtime_dir),
    ));
    let report = adapter
        .evaluate_swap(&WorkerSwapRequest {
            build_hash: built.build_hash,
            build_xml: built.xml,
            slot: EquippedSlot::Boots,
            slot_name: equipped_slot_to_pob2_slot_name(EquippedSlot::Boots),
            candidate_item_raw: CANDIDATE_BOOTS_CLIPBOARD.to_string(),
            include_ehp: true,
            fidelity: built.fidelity,
        })
        .expect("real worker synthesized starter swap");

    adapter.shutdown();

    eprintln!(
        "[real_worker_synthesized_starter_xml_gate] main_skill='{}' base_dps={:.2} cand_dps={:.2} base_ehp={:.2} cand_ehp={:.2} base_life={:.1} cand_life={:.1}",
        report.base.main_skill,
        report.base.combined_dps,
        report.candidate.combined_dps,
        report.base.total_ehp,
        report.candidate.total_ehp,
        report.base.life,
        report.candidate.life,
    );

    assert!(
        report.base.combined_dps.is_finite() && report.base.combined_dps > 0.0,
        "expected finite base combined_dps > 0, got {}",
        report.base.combined_dps
    );
    assert!(
        report.base.total_ehp.is_finite() && report.base.total_ehp > 0.0,
        "expected finite base total_ehp > 0, got {}",
        report.base.total_ehp
    );
    assert!(
        report.candidate.combined_dps.is_finite() && report.candidate.combined_dps > 0.0,
        "expected finite candidate combined_dps > 0, got {}",
        report.candidate.combined_dps
    );
    assert!(
        report.candidate.total_ehp.is_finite() && report.candidate.total_ehp > 0.0,
        "expected finite candidate total_ehp > 0, got {}",
        report.candidate.total_ehp
    );
    assert!(
        report.candidate.life > report.base.life,
        "expected +85 Life boots to raise life ({} -> {})",
        report.base.life,
        report.candidate.life
    );
}

#[test]
#[ignore = "requires staged app/target/pob2-runtime/ (run with -- --ignored)"]
fn real_worker_discriminating_multispec_native_xml_gate() {
    // IN3 / Rev4-F3: Exact same native XML payload containing both Specs with IDENTICAL
    // skills, gear, level, and config — varying ONLY `Tree@activeSpec` from "1" to "2".
    // Spec #1 has only Ranger start node (50459);
    // Spec #2 adds connected real 1.0 Projectile Damage + Attack Speed + Strength (+Life) nodes.
    let native_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="24" targetVersion="0_1" className="Ranger" ascendClassName="None" mainSocketGroup="1"/>
  <Tree activeSpec="1">
    <Spec title="Act 1 (Lv 1-15)" treeVersion="1_0" classId="2" ascendClassId="0" nodes="50459"/>
    <Spec title="Act 2 (Lv 16-32)" treeVersion="1_0" classId="2" ascendClassId="0" nodes="50459,56651,35234,35660,38143,43746,16460,24825,60738,37408"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 1 (Lv 1-15)">
      <Skill enabled="true" label="Lightning Arrow" mainActiveSkill="1" mainActiveSkillCalcs="1">
        <Gem nameSpec="Lightning Arrow" skillId="LightningArrowPlayer" level="7" quality="0" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">Item Class: Bows
Rarity: Rare
Gate Bow
Shortbow
--------
Physical Damage: 24-48
Critical Hit Chance: 5.00%
Attacks per Second: 1.25
--------
Item Level: 24
--------
+20 to Dexterity
40% increased Physical Damage</Item>
    <Item id="2">Item Class: Boots
Rarity: Magic
Starter Boots
Rawhide Boots
--------
Evasion Rating: 22
--------
Item Level: 12
--------
+15 to maximum Life</Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1"/>
      <Slot name="Boots" itemId="2"/>
    </ItemSet>
  </Items>
  <Config activeConfigSet="1">
    <ConfigSet id="1" title="Default"/>
  </Config>
</PathOfBuilding2>"#;

    // Encode as a real PoB2 share code (zlib + urlsafe base64) and run through real importer!
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(native_xml.as_bytes()).expect("zlib write");
    let compressed = enc.finish().expect("zlib finish");
    let share_code = base64::engine::general_purpose::URL_SAFE.encode(compressed);

    let build = import_build(BuildImportInput::Pob2ShareCode(&share_code))
        .expect("import multi-spec PoB2 share code");
    assert_eq!(
        build.tree_steps.len(),
        2,
        "expected 2 specs -> 2 tree steps"
    );
    assert!(build.raw_pob2_xml_b64_gz.is_some());

    let mut bracket_spec1 = build.brackets[0].clone();
    bracket_spec1.pob2_spec_ordinal = Some(1);
    bracket_spec1.pob2_skill_set_id = Some(1);
    bracket_spec1.passive_node_ids = build.tree_steps[0].nodes.clone();

    let mut bracket_spec2 = build.brackets[0].clone();
    bracket_spec2.pob2_spec_ordinal = Some(2);
    bracket_spec2.pob2_skill_set_id = Some(1);
    bracket_spec2.passive_node_ids = build.tree_steps[1].nodes.clone();

    let empty_equipped = BTreeMap::new();
    let built_spec1 = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &bracket_spec1,
        effective_level: 24,
        effective_allocated_nodes: &bracket_spec1.passive_node_ids,
        equipped_gear: &empty_equipped,
        baseline_slot_override: None,
    })
    .expect("build spec 1 native XML");

    let built_spec2 = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &bracket_spec2,
        effective_level: 24,
        effective_allocated_nodes: &bracket_spec2.passive_node_ids,
        equipped_gear: &empty_equipped,
        baseline_slot_override: None,
    })
    .expect("build spec 2 native XML");

    assert_eq!(built_spec1.fidelity, Pob2Fidelity::Exact);
    assert_eq!(built_spec2.fidelity, Pob2Fidelity::Exact);
    assert!(built_spec1.xml.contains(r#"<Tree activeSpec="1">"#));
    assert!(built_spec2.xml.contains(r#"<Tree activeSpec="2">"#));
    // Verify the ONLY difference between the two XML payloads is `activeSpec="1"` vs `activeSpec="2"`!
    assert_eq!(
        built_spec1
            .xml
            .replace(r#"<Tree activeSpec="1">"#, r#"<Tree activeSpec="2">"#),
        built_spec2.xml,
        "IN3 invariant: payloads MUST be identical except Tree@activeSpec"
    );

    let runtime_dir = staged_runtime_dir();
    let mut adapter = SubprocessPob2Adapter::new(SubprocessPob2Config::new(
        RuntimeSource::Directory(runtime_dir),
    ));

    let r1 = adapter
        .evaluate_swap(&WorkerSwapRequest {
            build_hash: built_spec1.build_hash,
            build_xml: built_spec1.xml,
            slot: EquippedSlot::Boots,
            slot_name: "Boots",
            candidate_item_raw: CANDIDATE_BOOTS_CLIPBOARD.to_string(),
            include_ehp: true,
            fidelity: built_spec1.fidelity,
        })
        .expect("evaluate spec 1");

    let r2 = adapter
        .evaluate_swap(&WorkerSwapRequest {
            build_hash: built_spec2.build_hash,
            build_xml: built_spec2.xml,
            slot: EquippedSlot::Boots,
            slot_name: "Boots",
            candidate_item_raw: CANDIDATE_BOOTS_CLIPBOARD.to_string(),
            include_ehp: true,
            fidelity: built_spec2.fidelity,
        })
        .expect("evaluate spec 2");

    adapter.shutdown();

    eprintln!(
        "[real_worker_discriminating_multispec_native_xml_gate] spec1(dps={:.3}, ehp={:.2}, life={:.1}) vs spec2(dps={:.3}, ehp={:.2}, life={:.1})",
        r1.base.combined_dps,
        r1.base.total_ehp,
        r1.base.life,
        r2.base.combined_dps,
        r2.base.total_ehp,
        r2.base.life,
    );

    assert!(r1.base.combined_dps.is_finite() && r1.base.combined_dps > 0.0);
    assert!(r1.base.total_ehp.is_finite() && r1.base.total_ehp > 0.0);
    assert!(r2.base.combined_dps.is_finite() && r2.base.combined_dps > 0.0);
    assert!(r2.base.total_ehp.is_finite() && r2.base.total_ehp > 0.0);
    assert!(
        r2.base.combined_dps > r1.base.combined_dps,
        "IN3 failed: Spec #2 DPS ({}) MUST exceed Spec #1 DPS ({})",
        r2.base.combined_dps,
        r1.base.combined_dps
    );
    assert!(
        r2.base.life > r1.base.life,
        "IN3 failed: Spec #2 Life ({}) MUST exceed Spec #1 Life ({})",
        r2.base.life,
        r1.base.life
    );
}

fn expected_starter_main_skill(build_id: &str, stage_idx: usize) -> &'static str {
    match (build_id, stage_idx) {
        ("eclipse_blade_assassin", 0..=6) => "Blade of Night",
        ("eclipse_blade_assassin", 7..=8) => "Shadow Assault",
        ("minion_army_spirit_walker", 0..=1) => "Crossbow Shot",
        ("minion_army_spirit_walker", 2..=9) => "Wild Protector",
        ("ice_shot_deadeye", 0..=1) => "Lightning Arrow",
        ("ice_shot_deadeye", 2..=9) => "Ice Shot",
        other => panic!("unexpected bundled starter stage: {other:?}"),
    }
}

#[test]
#[ignore = "requires staged app/target/pob2-runtime/ (run with -- --ignored)"]
fn real_worker_all_29_bundled_starter_stages_positive_dps_and_ehp() {
    let runtime_dir = staged_runtime_dir();
    let mut adapter = SubprocessPob2Adapter::new(SubprocessPob2Config::new(
        RuntimeSource::Directory(runtime_dir),
    ));

    let empty_gear = BTreeMap::new();
    let mut total_stages = 0usize;

    for build_id in nem_poe2_core::STARTER_BUILD_IDS {
        let build = bundled_build_pack_by_id(build_id).expect("bundled starter");
        for (idx, bracket) in build.brackets.iter().enumerate() {
            let level = bracket.max_level.clamp(1, 100);
            let expected_skill = expected_starter_main_skill(build_id, idx);
            assert_eq!(
                nem_poe2_core::primary_skill_of_stage(bracket),
                Some(expected_skill),
                "N5/Blocker 1: core::primary_skill_of_stage mismatch for {build_id}[{idx}] ({})",
                bracket.id
            );

            let built = build_pob2_eval_xml(&Pob2XmlInput {
                build: &build,
                bracket,
                effective_level: level,
                effective_allocated_nodes: &bracket.passive_node_ids,
                equipped_gear: &empty_gear,
                baseline_slot_override: None,
            })
            .expect("synthesize starter stage XML");

            let report = adapter
                .evaluate_swap(&WorkerSwapRequest {
                    build_hash: built.build_hash,
                    build_xml: built.xml,
                    slot: EquippedSlot::Boots,
                    slot_name: "Boots",
                    candidate_item_raw: CANDIDATE_BOOTS_CLIPBOARD.to_string(),
                    include_ehp: true,
                    fidelity: built.fidelity,
                })
                .unwrap_or_else(|e| {
                    panic!(
                        "starter '{build_id}' stage {idx} ({}) failed eval: {e}",
                        bracket.id
                    )
                });

            eprintln!(
                "[starter-gate] {build_id}[{idx}] ({}) Lv {level} skill='{}' dps={:.2} ehp={:.1} life={:.0}",
                bracket.id,
                report.base.main_skill,
                report.base.combined_dps,
                report.base.total_ehp,
                report.base.life,
            );

            assert_eq!(
                report.base.main_skill, expected_skill,
                "Blocker 1 failed: {build_id}[{idx}] ({}) expected main_skill='{expected_skill}', got '{}'",
                bracket.id, report.base.main_skill
            );
            if build_id == "ice_shot_deadeye" && idx == 8 {
                assert!(
                    report.base.combined_dps > 500.0,
                    "Blocker 1 regression guard: ice_shot_deadeye[8] Ice Shot DPS expected > 500 (not Snipe ~157), got {:.2}",
                    report.base.combined_dps
                );
            }
            assert!(
                report.base.combined_dps.is_finite() && report.base.combined_dps > 0.0,
                "B4 failed: {build_id}[{idx}] ({}) had base combined_dps={} (skill='{}')",
                bracket.id,
                report.base.combined_dps,
                report.base.main_skill
            );
            assert!(
                report.base.total_ehp.is_finite() && report.base.total_ehp > 0.0,
                "B4 failed: {build_id}[{idx}] ({}) had base total_ehp={}",
                bracket.id,
                report.base.total_ehp
            );
            assert!(
                report.candidate.combined_dps.is_finite() && report.candidate.combined_dps > 0.0,
                "B4 failed: {build_id}[{idx}] ({}) had candidate combined_dps={}",
                bracket.id,
                report.candidate.combined_dps
            );
            assert!(
                report.candidate.total_ehp.is_finite() && report.candidate.total_ehp > 0.0,
                "B4 failed: {build_id}[{idx}] ({}) had candidate total_ehp={}",
                bracket.id,
                report.candidate.total_ehp
            );
            total_stages += 1;
        }
    }

    adapter.shutdown();
    assert_eq!(total_stages, 29, "expected all 29 bundled starter brackets");
}

#[test]
#[ignore = "requires staged app/target/pob2-runtime/ (run with -- --ignored)"]
fn real_worker_b2_failed_item_and_truncated_xml_do_not_corrupt_subsequent_evals() {
    let runtime_dir = staged_runtime_dir();
    let mut adapter = SubprocessPob2Adapter::new(SubprocessPob2Config::new(
        RuntimeSource::Directory(runtime_dir),
    ));

    let build = bundled_build_pack_by_id("ice_shot_deadeye").expect("ice_shot_deadeye");
    let bracket = &build.brackets[1];
    let empty_gear = BTreeMap::new();
    let built = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket,
        effective_level: 24,
        effective_allocated_nodes: &bracket.passive_node_ids,
        equipped_gear: &empty_gear,
        baseline_slot_override: None,
    })
    .expect("build starter xml");

    // Baseline valid eval
    let valid_req = WorkerSwapRequest {
        build_hash: built.build_hash.clone(),
        build_xml: built.xml.clone(),
        slot: EquippedSlot::Boots,
        slot_name: "Boots",
        candidate_item_raw: CANDIDATE_BOOTS_CLIPBOARD.to_string(),
        include_ehp: true,
        fidelity: built.fidelity.clone(),
    };
    let baseline = adapter
        .evaluate_swap(&valid_req)
        .expect("initial valid eval");
    assert!(baseline.base.combined_dps > 0.0 && baseline.base.total_ehp > 0.0);

    // Case A (N3 guard-mutation proof): Send a SECOND distinct build_hash (#2) with a valid
    // XML so the worker loads build_hash #2 into its cache before failing on the unknown item
    // base. Without B2's bridge cache invalidation + cache-miss retry, subsequent requests for
    // build_hash #1 omit build_xml and fail with "build_hash cache miss requires build_xml"!
    let built_2 = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[2],
        effective_level: 15,
        effective_allocated_nodes: &build.brackets[2].passive_node_ids,
        equipped_gear: &empty_gear,
        baseline_slot_override: None,
    })
    .expect("build second starter xml");
    assert_ne!(
        built_2.build_hash, built.build_hash,
        "precondition: Case A requires a distinct second build_hash"
    );

    let unknown_base_item = "Item Class: Boots\nRarity: Rare\nBogus Stride\nTotally Nonexistent Quantum Greaves\n--------\nItem Level: 24\n--------\n+50 to maximum Life";
    let err_a = adapter.evaluate_swap(&WorkerSwapRequest {
        build_hash: built_2.build_hash,
        build_xml: built_2.xml,
        candidate_item_raw: unknown_base_item.to_string(),
        ..valid_req.clone()
    });
    assert!(err_a.is_err(), "unknown base item should fail PoB2 parse");

    for attempt in 1..=3 {
        let after_a = adapter
            .evaluate_swap(&valid_req)
            .unwrap_or_else(|e| panic!("B2 Case A failed on valid attempt #{attempt}: {e}"));
        assert!(
            (after_a.base.combined_dps - baseline.base.combined_dps).abs() < 1e-6,
            "B2 Case A attempt #{attempt} DPS drifted: {} vs {}",
            after_a.base.combined_dps,
            baseline.base.combined_dps
        );
        assert!(
            (after_a.base.total_ehp - baseline.base.total_ehp).abs() < 1e-6,
            "B2 Case A attempt #{attempt} EHP drifted: {} vs {}",
            after_a.base.total_ehp,
            baseline.base.total_ehp
        );
    }

    // Case B: Send truncated/corrupt XML with a different build_hash -> fails load ->
    // next request for original build MUST reload cleanly and match exact original DPS & EHP!
    let truncated_req = WorkerSwapRequest {
        build_hash: "sha256:truncated_bad_build".to_string(),
        build_xml: "<PathOfBuilding2><Build level=\"24\"><Tree><Spec nodes=\"1,2,3".to_string(),
        ..valid_req.clone()
    };
    let err_b = adapter.evaluate_swap(&truncated_req);
    assert!(err_b.is_err(), "truncated XML must fail");

    let after_b = adapter
        .evaluate_swap(&valid_req)
        .expect("B2 Case B: original build MUST recover cleanly after truncated XML");
    assert!(
        (after_b.base.combined_dps - baseline.base.combined_dps).abs() < 1e-6,
        "B2 Case B DPS corrupted after failed load: {} vs {}",
        after_b.base.combined_dps,
        baseline.base.combined_dps
    );
    assert!(
        (after_b.base.total_ehp - baseline.base.total_ehp).abs() < 1e-6,
        "B2 Case B EHP corrupted after failed load: {} vs {}",
        after_b.base.total_ehp,
        baseline.base.total_ehp
    );

    adapter.shutdown();
}
