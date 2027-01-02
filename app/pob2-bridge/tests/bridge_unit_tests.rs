//! Deterministic unit & concurrency tests for `nem-poe2-pob2-bridge` (Ticket 07).

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use nem_poe2_core::{
    BuildPack, BuildSource, EquippedItem, EquippedSlot, ItemDefenseStats, ItemRarity,
    bundled_build_pack_by_id, encode_sanitized_pob2_xml_b64_gz,
};
use nem_poe2_pob2_bridge::{
    InMemoryFakePob2Adapter, Pob2DeltaReport, Pob2EnginePort, Pob2Error, Pob2EvalTarget,
    Pob2Fidelity, Pob2StatSnapshot, Pob2WorkerController, Pob2XmlInput, RuntimeExtractionHooks,
    RuntimeSource, SubprocessPob2Adapter, SubprocessPob2Config, SwapEvalRequest, WorkerKillHandle,
    WorkerLifecycleState, WorkerSwapRequest, build_pob2_eval_xml, ensure_runtime_ready,
    equipped_slot_to_pob2_slot_name, prune_stale_runtime_siblings_cancellable,
    reconstruct_pob2_item_text, synthesize_pob2_xml,
};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn sample_boots_item() -> EquippedItem {
    EquippedItem {
        slot: EquippedSlot::Boots,
        item_class: "Boots".to_string(),
        rarity: ItemRarity::Rare,
        item_name: "Gale Stride".to_string(),
        base_type: "Rawhide Boots".to_string(),
        requires_level: Some(12),
        item_level: Some(20),
        physical_dps: None,
        total_dps: None,
        defenses: ItemDefenseStats {
            evasion: Some(48),
            ..Default::default()
        },
        implicit_mods: Vec::new(),
        mods: vec![
            "+75 to maximum Life".to_string(),
            "+24% to Fire Resistance".to_string(),
            "20% increased Movement Speed".to_string(),
        ],
        socketed_items: Vec::new(),
        is_unidentified: false,
        pasted_at_ms: 1,
        raw_clipboard_text: None,
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let d = Sha256::digest(data);
    let mut s = String::with_capacity(64);
    for b in d {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn make_test_runtime_zip(extra_files: &[(&str, &[u8])], tamper_manifest: bool) -> Vec<u8> {
    let worker = b"MZ_TEST_WORKER";
    let lua51 = b"MZ_TEST_LUA51";
    let utf8 = b"MZ_TEST_UTF8";
    let vcrt = b"MZ_TEST_VCRT";
    let wrapper = b"-- headless wrapper\n";
    let sg_def = b"-- simplegraphic def\n";

    let manifest = serde_json::json!({
        "schema_version": 1,
        "files": {
            "pob2-worker.exe": if tamper_manifest { "0".repeat(64) } else { sha256_hex(worker) },
            "lua51.dll": sha256_hex(lua51),
            "lua-utf8.dll": sha256_hex(utf8),
            "vcruntime140.dll": sha256_hex(vcrt),
            "HeadlessWrapper.lua": sha256_hex(wrapper),
            "_SimpleGraphic.def.lua": sha256_hex(sg_def),
        }
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).expect("manifest json");

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, bytes) in [
            ("pob2-worker.exe", worker.as_slice()),
            ("lua51.dll", lua51.as_slice()),
            ("lua-utf8.dll", utf8.as_slice()),
            ("vcruntime140.dll", vcrt.as_slice()),
            ("HeadlessWrapper.lua", wrapper.as_slice()),
            ("_SimpleGraphic.def.lua", sg_def.as_slice()),
            ("pob2-runtime-manifest.json", manifest_bytes.as_slice()),
            ("src/Launch.lua", b"-- launch\n".as_slice()),
            ("lua/dkjson.lua", b"-- dkjson\n".as_slice()),
            ("src/TreeData/1_0/tree.lua", b"-- tree\n".as_slice()),
        ] {
            zw.start_file(name, opts).expect("start_file");
            zw.write_all(bytes).expect("write_all");
        }
        for &(name, bytes) in extra_files {
            zw.start_file(name, opts).expect("start extra file");
            zw.write_all(bytes).expect("write extra file");
        }
        zw.finish().expect("finish zip");
    }
    cursor.into_inner()
}

fn dummy_swap_request() -> SwapEvalRequest {
    SwapEvalRequest {
        request_key: "test-req".to_string(),
        target: Pob2EvalTarget::Equipped(EquippedSlot::Boots),
        worker_req: WorkerSwapRequest {
            build_hash: "sha256:test".to_string(),
            build_xml: "<PathOfBuilding2/>".to_string(),
            slot: EquippedSlot::Boots,
            slot_name: "Boots",
            candidate_item_raw: "Item Class: Boots\nRarity: Normal\nRawhide Boots".to_string(),
            include_ehp: true,
            fidelity: Pob2Fidelity::Exact,
        },
    }
}

#[test]
fn synthesize_pob2_xml_validity_and_all_17_slot_mappings() {
    let expected = [
        (EquippedSlot::Weapon, "Weapon 1"),
        (EquippedSlot::Offhand, "Weapon 2"),
        (EquippedSlot::Weapon2, "Weapon 1 Swap"),
        (EquippedSlot::Offhand2, "Weapon 2 Swap"),
        (EquippedSlot::Helmet, "Helmet"),
        (EquippedSlot::BodyArmour, "Body Armour"),
        (EquippedSlot::Gloves, "Gloves"),
        (EquippedSlot::Boots, "Boots"),
        (EquippedSlot::Amulet, "Amulet"),
        (EquippedSlot::Ring1, "Ring 1"),
        (EquippedSlot::Ring2, "Ring 2"),
        (EquippedSlot::Belt, "Belt"),
        (EquippedSlot::LifeFlask, "Flask 1"),
        (EquippedSlot::ManaFlask, "Flask 2"),
        (EquippedSlot::Charm1, "Charm 1"),
        (EquippedSlot::Charm2, "Charm 2"),
        (EquippedSlot::Charm3, "Charm 3"),
    ];
    assert_eq!(expected.len(), EquippedSlot::ALL.len());
    for (slot, name) in expected {
        assert_eq!(equipped_slot_to_pob2_slot_name(slot), name);
    }

    let build = bundled_build_pack_by_id("ice_shot_deadeye").expect("ice_shot_deadeye starter");
    let bracket = &build.brackets[0];
    let mut equipped = BTreeMap::new();
    let boots = sample_boots_item();
    let reconstructed = reconstruct_pob2_item_text(&boots);
    assert!(reconstructed.contains("Item Class: Boots"));
    assert!(reconstructed.contains("+75 to maximum Life"));
    equipped.insert(EquippedSlot::Boots, boots);

    let input = Pob2XmlInput {
        build: &build,
        bracket,
        effective_level: 15,
        effective_allocated_nodes: &bracket.passive_node_ids,
        equipped_gear: &equipped,
        baseline_slot_override: None,
    };
    let built = build_pob2_eval_xml(&input).expect("synthesized build xml");
    assert!(matches!(built.fidelity, Pob2Fidelity::Estimated { .. }));
    assert!(built.xml.contains("<PathOfBuilding2>"));
    assert!(built.xml.contains(r#"treeVersion="1_0""#));
    assert!(built.xml.contains(r#"name="Boots""#));
    assert!(built.xml.contains("Gale Stride"));
    assert!(built.build_hash.starts_with("sha256:"));

    // Direct synthesizer preserves passed <Config> verbatim.
    let custom_cfg = r#"<Config activeConfigSet="1"><ConfigSet id="1" title="Custom"/></Config>"#;
    let synth = synthesize_pob2_xml(&input, Some(custom_cfg));
    assert!(synth.contains(r#"title="Custom""#));
}

#[test]
fn native_pob2_alignment_exact_vs_all_divergence_reasons() {
    let native_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="20" targetVersion="0_1" className="Ranger" ascendClassName="Deadeye" mainSocketGroup="1"/>
  <Tree activeSpec="1">
    <Spec title="Act 2" treeVersion="1_0" classId="0" ascendClassId="1" nodes="50459,56651"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 2">
      <Skill enabled="true" label="Lightning Arrow">
        <Gem nameSpec="Lightning Arrow" level="7" quality="0" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">Item Class: Bows
Rarity: Normal
Shortbow</Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1"/>
    </ItemSet>
  </Items>
  <Config activeConfigSet="1">
    <ConfigSet id="1" title="MyConfig"/>
  </Config>
</PathOfBuilding2>"#;

    let mut build: BuildPack =
        bundled_build_pack_by_id("ice_shot_deadeye").expect("ice_shot_deadeye");
    build.source = BuildSource::Pob2ShareCode;
    build.user_modified = false;
    build.raw_pob2_xml_b64_gz =
        Some(encode_sanitized_pob2_xml_b64_gz(native_xml).expect("encode native xml"));
    build.brackets[0].min_level = 16;
    build.brackets[0].max_level = 32;
    build.brackets[0].pob2_spec_ordinal = Some(1);
    build.brackets[0].pob2_skill_set_id = Some(1);
    build.brackets[0].passive_node_ids = vec![50459, 56651];

    let equipped = BTreeMap::new();
    let aligned = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("aligned eval xml");
    assert_eq!(aligned.fidelity, Pob2Fidelity::Exact);
    assert!(aligned.xml.contains(r#"activeSpec="1""#));
    assert!(aligned.xml.contains(r#"title="MyConfig""#));

    // 1. user_modified -> Est. PoB2
    let mut mod_build = build.clone();
    mod_build.user_modified = true;
    let res_mod = build_pob2_eval_xml(&Pob2XmlInput {
        build: &mod_build,
        bracket: &mod_build.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("user_modified xml");
    assert!(
        res_mod
            .fidelity
            .estimated_reason()
            .is_some_and(|r| r.contains("modified"))
    );
    assert!(res_mod.xml.contains(r#"title="MyConfig""#));

    // 2. Toggled passive node -> Est. PoB2
    let res_nodes = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651, 35234],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("toggled nodes xml");
    assert!(
        res_nodes
            .fidelity
            .estimated_reason()
            .is_some_and(|r| r.contains("Passive tree"))
    );

    // 3. Unmatched stage -> Est. PoB2
    let mut unmatched = build.clone();
    unmatched.brackets[0].pob2_spec_ordinal = Some(99);
    let res_unmatched = build_pob2_eval_xml(&Pob2XmlInput {
        build: &unmatched,
        bracket: &unmatched.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("unmatched stage xml");
    assert!(
        res_unmatched
            .fidelity
            .estimated_reason()
            .is_some_and(|r| r.contains("stage"))
    );

    // 4. Level mismatch -> Est. PoB2
    let res_lvl = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 60,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("level mismatch xml");
    assert!(
        res_lvl
            .fidelity
            .estimated_reason()
            .is_some_and(|r| r.contains("level"))
    );

    // 5. NB5: treeVersion != "1_0" -> Est. PoB2 with 1_0 synthesis + preserved <Config>
    let old_tree_xml = native_xml.replace(r#"treeVersion="1_0""#, r#"treeVersion="0_4""#);
    let mut old_build = build.clone();
    old_build.raw_pob2_xml_b64_gz =
        Some(encode_sanitized_pob2_xml_b64_gz(&old_tree_xml).expect("encode 0_4 xml"));
    let res_old = build_pob2_eval_xml(&Pob2XmlInput {
        build: &old_build,
        bracket: &old_build.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("pre-1.0 downgrade xml");
    assert_eq!(
        res_old.fidelity.estimated_reason(),
        Some("Imported PoB2 tree version predates 1.0; using 1.0 synthesis")
    );
    assert!(res_old.xml.contains(r#"treeVersion="1_0""#));
    assert!(res_old.xml.contains(r#"title="MyConfig""#));
}

#[test]
fn native_pob2_empty_untitled_spec_1_and_idless_spec_2_splices_active_spec_2() {
    // Rev4-F3 / IN2: Spec #1 is empty untitled `<Spec/>` (skipped by retention predicate),
    // Spec #2 is a usable `id`-less `<Spec>` whose raw pre-filter 1-based ordinal is `2`.
    let native_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="20" targetVersion="0_1" className="Ranger" ascendClassName="None" mainSocketGroup="1"/>
  <Tree activeSpec="1">
    <Spec treeVersion="1_0"/>
    <Spec title="Act 2 Bow" treeVersion="1_0" classId="0" ascendClassId="0" nodes="50459,56651"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Act 2 Bow">
      <Skill enabled="true" label="Lightning Arrow">
        <Gem nameSpec="Lightning Arrow" level="7" quality="0" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <ItemSet id="1"/>
  </Items>
  <Config activeConfigSet="1"><ConfigSet id="1" title="Default"/></Config>
</PathOfBuilding2>"#;

    let mut build = bundled_build_pack_by_id("ice_shot_deadeye").expect("starter");
    build.source = BuildSource::Pob2ShareCode;
    build.user_modified = false;
    build.raw_pob2_xml_b64_gz =
        Some(encode_sanitized_pob2_xml_b64_gz(native_xml).expect("encode xml"));
    build.brackets[0].min_level = 16;
    build.brackets[0].max_level = 32;
    build.brackets[0].act_hint = "Act 2 Bow".to_string();
    build.brackets[0].passive_node_ids = vec![50459, 56651];
    build.brackets[0].pob2_skill_set_id = Some(1);

    let equipped = BTreeMap::new();

    // Case A: Explicit persisted raw ordinal `Some(2)`.
    build.brackets[0].pob2_spec_ordinal = Some(2);
    let res_a = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("splice with explicit ordinal 2");
    assert_eq!(res_a.fidelity, Pob2Fidelity::Exact);
    assert!(
        res_a.xml.contains(r#"<Tree activeSpec="2">"#),
        "expected activeSpec=\"2\", got:\n{}",
        res_a.xml
    );

    // Case B: Fallback matcher (`pob2_spec_ordinal = None`) MUST still count Spec #1 pre-filter
    // and write raw ordinal `2` verbatim to `Tree@activeSpec` (`IN2`).
    build.brackets[0].pob2_spec_ordinal = None;
    let res_b = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 20,
        effective_allocated_nodes: &[50459, 56651],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect("splice with fallback matcher");
    assert_eq!(res_b.fidelity, Pob2Fidelity::Exact);
    assert!(
        res_b.xml.contains(r#"<Tree activeSpec="2">"#),
        "fallback matcher MUST splice activeSpec=\"2\", got:\n{}",
        res_b.xml
    );
}

#[test]
fn xml_hygiene_rejects_doctype_and_4mib_bomb() {
    let mut build = bundled_build_pack_by_id("ice_shot_deadeye").expect("starter");
    build.source = BuildSource::Pob2ShareCode;

    // 1. Forged gzip+base64 payload containing `<!DOCTYPE` must fail closed.
    let doctype_xml =
        r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe "bar">]><PathOfBuilding2/>"#;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(doctype_xml.as_bytes()).expect("gz write");
    let compressed = gz.finish().expect("gz finish");
    let b64 = base64::engine::general_purpose::STANDARD.encode(compressed);
    build.raw_pob2_xml_b64_gz = Some(b64);

    let equipped = BTreeMap::new();
    let err = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 15,
        effective_allocated_nodes: &[],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect_err("DOCTYPE must be rejected");
    assert!(matches!(err, Pob2Error::InvalidXml(_)), "got {err:?}");

    // 2. Decompression bomb > 4 MiB (compresses to ~5 KiB) must fail closed.
    let huge = vec![b'A'; 4 * 1024 * 1024 + 4096];
    let mut gz2 = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz2.write_all(&huge).expect("gz2 write");
    let compressed2 = gz2.finish().expect("gz2 finish");
    assert!(compressed2.len() < 64 * 1024);
    let b64_bomb = base64::engine::general_purpose::STANDARD.encode(compressed2);
    build.raw_pob2_xml_b64_gz = Some(b64_bomb);

    let err2 = build_pob2_eval_xml(&Pob2XmlInput {
        build: &build,
        bracket: &build.brackets[0],
        effective_level: 15,
        effective_allocated_nodes: &[],
        equipped_gear: &equipped,
        baseline_slot_override: None,
    })
    .expect_err("> 4 MiB payload must be rejected");
    assert!(matches!(err2, Pob2Error::InvalidXml(_)), "got {err2:?}");
}

#[test]
fn partial_ehp_only_classification() {
    let report = Pob2DeltaReport::from_snapshots(
        EquippedSlot::Boots,
        Pob2Fidelity::Exact,
        Pob2StatSnapshot {
            combined_dps: 0.0,
            total_ehp: 1000.0,
            life: 500.0,
            energy_shield: 0.0,
            main_skill: String::new(),
        },
        Pob2StatSnapshot {
            combined_dps: 0.0,
            total_ehp: 1125.0,
            life: 560.0,
            energy_shield: 0.0,
            main_skill: String::new(),
        },
        12,
        false,
    );
    assert!(report.is_partial_ehp_only);
    assert!(report.dps_delta_pct.is_none());
    assert!((report.ehp_delta_pct.expect("ehp pct") - 12.5).abs() < 1e-6);
}

#[test]
fn pob2_controller_release_synchronized_with_idle_condvar_wait() {
    // Rev4-F2: Deterministic barrier right before the controller acquires `mailbox_mu`
    // to enter `Condvar::wait`, proving `stopped = true` under `mailbox_mu` eliminates
    // any lost-wakeup hang across both the exact interleaving and 25 repeated idle cycles.
    let entered_hook = Arc::new(Barrier::new(2));
    let release_gate = Arc::new(Barrier::new(2));
    let fired = Arc::new(AtomicBool::new(false));

    let entered_bg = Arc::clone(&entered_hook);
    let gate_bg = Arc::clone(&release_gate);
    let fired_bg = Arc::clone(&fired);

    let adapter = Box::new(InMemoryFakePob2Adapter::instant(
        Pob2StatSnapshot::default(),
        Pob2StatSnapshot::default(),
    ));
    let mut ctrl = Pob2WorkerController::spawn_with_idle_hook(
        adapter,
        Some(Arc::new(move || {
            if !fired_bg.swap(true, Ordering::SeqCst) {
                entered_bg.wait();
                gate_bg.wait();
            }
        })),
    );

    // Wait until controller thread is paused right before acquiring `mailbox_mu` for wait.
    entered_hook.wait();
    // Spawn a thread that lets the controller proceed immediately after `release()` starts.
    let gate_unblock = Arc::clone(&release_gate);
    let unblocker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(5));
        gate_unblock.wait();
    });

    let started = Instant::now();
    ctrl.release();
    let elapsed = started.elapsed();
    let _ = unblocker.join();

    assert!(
        elapsed < Duration::from_millis(100),
        "idle release hung or exceeded 100 ms: {elapsed:?}"
    );
    assert!(!ctrl.is_running());

    // Stress 25 back-to-back idle release cycles.
    for _ in 0..25 {
        let mut c = Pob2WorkerController::spawn(Box::new(InMemoryFakePob2Adapter::instant(
            Pob2StatSnapshot::default(),
            Pob2StatSnapshot::default(),
        )));
        let t0 = Instant::now();
        c.release();
        assert!(
            t0.elapsed() < Duration::from_millis(100),
            "repeated idle release exceeded 100 ms"
        );
    }
}

#[test]
fn pob2_controller_release_aborts_blocked_in_flight_eval_under_100ms() {
    let entered_eval = Arc::new(Barrier::new(2));
    let entered_bg = Arc::clone(&entered_eval);

    let adapter = Box::new(
        InMemoryFakePob2Adapter::instant(
            Pob2StatSnapshot {
                combined_dps: 100.0,
                total_ehp: 500.0,
                life: 300.0,
                energy_shield: 0.0,
                main_skill: "Ice Shot".to_string(),
            },
            Pob2StatSnapshot {
                combined_dps: 120.0,
                total_ehp: 550.0,
                life: 350.0,
                energy_shield: 0.0,
                main_skill: "Ice Shot".to_string(),
            },
        )
        .with_blocking(
            Duration::from_secs(10),
            Some(Arc::new(move || {
                entered_bg.wait();
            })),
        ),
    );

    let mut ctrl = Pob2WorkerController::spawn(adapter);
    ctrl.request_eval(dummy_swap_request(), None);
    // Block until adapter is genuinely inside the 10-second wait.
    entered_eval.wait();

    let started = Instant::now();
    ctrl.release();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(100),
        "blocked eval release exceeded 100 ms: {elapsed:?}"
    );
    assert!(!ctrl.is_running());
}

#[test]
fn pob2_controller_release_aborts_during_extraction_under_100ms() {
    // IN1 + Rev4-F2:
    // Case A: Mid-chunk cancellation on a multi-megabyte entry.
    let tmp = tempfile::tempdir().expect("tempdir");
    let extract_root = tmp.path().join("pob2-runtime");
    let big_payload = vec![0x5Au8; 4 * 1024 * 1024]; // 4 MiB (~64 chunks of 64 KiB)
    let zip_bytes = Arc::<[u8]>::from(make_test_runtime_zip(
        &[("src/TreeData/1_0/tree.json", &big_payload)],
        false,
    ));
    let sha_dir = "0123456789abcdef".to_string();

    let chunk_hit = Arc::new(Barrier::new(2));
    let chunk_count = Arc::new(AtomicUsize::new(0));
    let chunk_hit_bg = Arc::clone(&chunk_hit);
    let chunk_count_bg = Arc::clone(&chunk_count);

    let mut cfg = SubprocessPob2Config::new(RuntimeSource::ZipBytes {
        zip_bytes: Arc::clone(&zip_bytes),
        sha256_16: sha_dir.clone(),
        extract_root: extract_root.clone(),
    });
    cfg.extraction_hooks.on_chunk = Some(Arc::new(move || {
        // Pause on the 3rd 64 KiB chunk so `release()` cancels mid-extraction.
        if chunk_count_bg.fetch_add(1, Ordering::SeqCst) == 2 {
            chunk_hit_bg.wait();
            // Brief yield so `release()` sets `cancelled_atomic` right before next chunk check.
            std::thread::sleep(Duration::from_millis(5));
        }
    }));

    let mut ctrl = Pob2WorkerController::spawn(Box::new(SubprocessPob2Adapter::new(cfg)));
    ctrl.request_eval(dummy_swap_request(), None);
    chunk_hit.wait();

    let started = Instant::now();
    ctrl.release();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(100),
        "mid-chunk extraction abort exceeded 100 ms: {elapsed:?}"
    );
    assert!(
        !extract_root.join(&sha_dir).join(".ready").exists(),
        ".ready sentinel MUST NOT exist after mid-chunk abort"
    );
    let outcome = ctrl.poll_latest().expect("cancelled outcome");
    assert_eq!(outcome.result, Err(Pob2Error::Cancelled));

    // IN1: Aborted `.tmp.*` directory was left behind (not synchronously removed in release()).
    let leftover_tmps: Vec<PathBuf> = fs::read_dir(&extract_root)
        .expect("read_dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".tmp."))
        })
        .collect();
    assert!(
        !leftover_tmps.is_empty(),
        "expected aborted .tmp.* dir to be deferred for next-startup pruning (IN1)"
    );

    // Case B: Cancellation raced right before `.ready` publication under `lifecycle_mu`.
    let pre_ready_hit = Arc::new(Barrier::new(2));
    let pre_ready_go = Arc::new(Barrier::new(2));
    let pre_ready_hit_bg = Arc::clone(&pre_ready_hit);
    let pre_ready_go_bg = Arc::clone(&pre_ready_go);

    let mut cfg_b = SubprocessPob2Config::new(RuntimeSource::ZipBytes {
        zip_bytes: Arc::clone(&zip_bytes),
        sha256_16: sha_dir.clone(),
        extract_root: extract_root.clone(),
    });
    cfg_b.extraction_hooks.before_ready = Some(Arc::new(move || {
        pre_ready_hit_bg.wait();
        pre_ready_go_bg.wait();
    }));

    let mut ctrl_b = Pob2WorkerController::spawn(Box::new(SubprocessPob2Adapter::new(cfg_b)));
    ctrl_b.request_eval(dummy_swap_request(), None);
    pre_ready_hit.wait();

    let go_unblock = Arc::clone(&pre_ready_go);
    let unblocker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(5));
        go_unblock.wait();
    });

    let started_b = Instant::now();
    ctrl_b.release();
    let elapsed_b = started_b.elapsed();
    let _ = unblocker.join();

    assert!(
        elapsed_b < Duration::from_millis(100),
        "pre-.ready extraction abort exceeded 100 ms: {elapsed_b:?}"
    );
    assert!(
        !extract_root.join(&sha_dir).join(".ready").exists(),
        ".ready sentinel MUST NOT exist after pre-.ready abort"
    );
    let outcome_b = ctrl_b.poll_latest().expect("pre-ready cancelled outcome");
    assert_eq!(outcome_b.result, Err(Pob2Error::Cancelled));

    // Subsequent clean extraction succeeds AND prunes all leftover `.tmp.*` sibling dirs (IN1).
    let lifecycle_mu = Arc::new(Mutex::new(WorkerLifecycleState::new()));
    let cancelled = Arc::new(AtomicBool::new(false));
    let ready_dir = ensure_runtime_ready(
        &RuntimeSource::ZipBytes {
            zip_bytes,
            sha256_16: sha_dir.clone(),
            extract_root: extract_root.clone(),
        },
        &lifecycle_mu,
        &cancelled,
        &RuntimeExtractionHooks::default(),
    )
    .expect("subsequent clean extraction must succeed");
    assert!(ready_dir.join(".ready").is_file());
    let remaining_tmps: Vec<PathBuf> = fs::read_dir(&extract_root)
        .expect("read_dir after clean extract")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".tmp."))
        })
        .collect();
    assert!(
        remaining_tmps.is_empty(),
        "subsequent extraction MUST prune leftover .tmp.* dirs, found: {remaining_tmps:?}"
    );
}

#[test]
fn pob2_adapter_does_not_respawn_after_kill_now() {
    // Rev3-F4 Case A: Race `kill_now()` right at the `lifecycle_mu` spawn boundary.
    let spawn_entered = Arc::new(Barrier::new(2));
    let spawn_release = Arc::new(Barrier::new(2));
    let spawn_entered_bg = Arc::clone(&spawn_entered);
    let spawn_release_bg = Arc::clone(&spawn_release);

    let mut cfg = SubprocessPob2Config::new(RuntimeSource::Directory(PathBuf::from(".")));
    cfg.worker_command_override = Some((
        PathBuf::from("cmd.exe"),
        vec!["/C".to_string(), "ping -n 30 127.0.0.1 >nul".to_string()],
    ));
    cfg.before_spawn_hook = Some(Arc::new(move || {
        spawn_entered_bg.wait();
        spawn_release_bg.wait();
    }));

    let mut adapter = SubprocessPob2Adapter::new(cfg);
    let kill = adapter.kill_handle();

    let eval_thread = std::thread::spawn(move || {
        let res = adapter.evaluate_swap(&dummy_swap_request().worker_req);
        (res, adapter.has_active_child())
    });

    spawn_entered.wait();
    kill.kill_now();
    spawn_release.wait();

    let (res, has_child) = eval_thread.join().expect("eval thread join");
    assert_eq!(res, Err(Pob2Error::Cancelled));
    assert!(!has_child, "zero surviving child allowed after kill_now");

    // Rev3-F4 Case B: Active kill while a real OS child process is running and assigned to Job Object.
    let mut cfg_active = SubprocessPob2Config::new(RuntimeSource::Directory(PathBuf::from(".")));
    cfg_active.worker_command_override = Some((
        PathBuf::from("cmd.exe"),
        vec!["/C".to_string(), "ping -n 30 127.0.0.1 >nul".to_string()],
    ));
    let mut active_adapter = SubprocessPob2Adapter::new(cfg_active);
    let active_kill = active_adapter.kill_handle();

    let t = std::thread::spawn(move || {
        let res = active_adapter.evaluate_swap(&dummy_swap_request().worker_req);
        (res, active_adapter.has_active_child())
    });

    // Give the OS child a moment to spawn and block on ping.
    std::thread::sleep(Duration::from_millis(80));
    let t0 = Instant::now();
    active_kill.kill_now();
    let (res_active, has_child_active) = t.join().expect("active eval thread join");
    let kill_elapsed = t0.elapsed();

    assert_eq!(res_active, Err(Pob2Error::Cancelled));
    assert!(
        !has_child_active,
        "active child MUST be terminated and NOT respawned on crash-retry"
    );
    assert!(
        kill_elapsed < Duration::from_millis(250),
        "active kill took too long: {kill_elapsed:?}"
    );
}

#[test]
fn atomic_extraction_rejects_traversal_size_cap_bad_manifest_and_prunes_siblings() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let extract_root = tmp.path().join("rt");
    let lifecycle_mu = Arc::new(Mutex::new(WorkerLifecycleState::new()));
    let cancelled = Arc::new(AtomicBool::new(false));
    let hooks = RuntimeExtractionHooks::default();

    // 1. Path traversal rejected.
    let mut cur = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cur);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("../evil.txt", opts).expect("start evil");
        zw.write_all(b"evil").expect("write evil");
        zw.finish().expect("finish");
    }
    let err_trav = ensure_runtime_ready(
        &RuntimeSource::ZipBytes {
            zip_bytes: Arc::from(cur.into_inner()),
            sha256_16: "aaaa1111bbbb2222".to_string(),
            extract_root: extract_root.clone(),
        },
        &lifecycle_mu,
        &cancelled,
        &hooks,
    )
    .expect_err("path traversal must fail");
    assert!(matches!(err_trav, Pob2Error::RuntimeCorrupt(_)));

    // 2. > 96 MiB decompressed cap rejected (97 MiB of zeros compresses to ~100 KiB).
    let mut cur_big = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cur_big);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("src/huge.lua", opts).expect("start huge");
        let chunk = vec![0u8; 1024 * 1024];
        for _ in 0..97 {
            zw.write_all(&chunk).expect("write 1mb");
        }
        zw.finish().expect("finish");
    }
    let err_cap = ensure_runtime_ready(
        &RuntimeSource::ZipBytes {
            zip_bytes: Arc::from(cur_big.into_inner()),
            sha256_16: "cccc3333dddd4444".to_string(),
            extract_root: extract_root.clone(),
        },
        &lifecycle_mu,
        &cancelled,
        &hooks,
    )
    .expect_err("> 96 MiB runtime must fail");
    assert!(matches!(err_cap, Pob2Error::RuntimeCorrupt(_)));

    // 3. Manifest hash mismatch rejected.
    let bad_manifest_zip = make_test_runtime_zip(&[], true);
    let err_hash = ensure_runtime_ready(
        &RuntimeSource::ZipBytes {
            zip_bytes: Arc::from(bad_manifest_zip),
            sha256_16: "eeee5555ffff6666".to_string(),
            extract_root: extract_root.clone(),
        },
        &lifecycle_mu,
        &cancelled,
        &hooks,
    )
    .expect_err("tampered manifest must fail");
    assert!(matches!(err_hash, Pob2Error::RuntimeCorrupt(_)));

    // 4. Valid runtime writes `.ready` and prunes older sibling `<old-hash>` dirs.
    let old_sibling = extract_root.join("deadbeef00001111");
    fs::create_dir_all(&old_sibling).expect("create old sibling");
    fs::write(old_sibling.join(".ready"), b"old").expect("write old ready");

    let good_zip = make_test_runtime_zip(&[], false);
    let ready_dir = ensure_runtime_ready(
        &RuntimeSource::ZipBytes {
            zip_bytes: Arc::from(good_zip),
            sha256_16: "1111222233334444".to_string(),
            extract_root: extract_root.clone(),
        },
        &lifecycle_mu,
        &cancelled,
        &hooks,
    )
    .expect("valid runtime extraction");
    assert!(ready_dir.join(".ready").is_file());
    assert!(
        !old_sibling.exists(),
        "stale sibling runtime dir MUST be pruned"
    );
}

#[test]
fn b3_extraction_recovers_when_worker_exe_deleted_from_ready_dir() {
    let temp = tempfile::tempdir().expect("tempdir");
    let extract_root = temp.path().join("pob2-runtime");
    let good_zip: Arc<[u8]> = Arc::from(make_test_runtime_zip(&[], false));
    let sha_dir = "aabbccdd11223344".to_string();
    let source = RuntimeSource::ZipBytes {
        zip_bytes: Arc::clone(&good_zip),
        sha256_16: sha_dir.clone(),
        extract_root: extract_root.clone(),
    };
    let lifecycle_mu = Arc::new(Mutex::new(WorkerLifecycleState::new()));
    let cancelled = Arc::new(AtomicBool::new(false));
    let hooks = RuntimeExtractionHooks::default();

    let first_dir =
        ensure_runtime_ready(&source, &lifecycle_mu, &cancelled, &hooks).expect("initial extract");
    let worker_exe = first_dir.join("pob2-worker.exe");
    assert!(worker_exe.is_file());

    // Simulate AV quarantine deleting pob2-worker.exe while `.ready` remains on disk.
    fs::remove_file(&worker_exe).expect("delete pob2-worker.exe");
    assert!(!worker_exe.exists());
    assert!(first_dir.join(".ready").is_file());

    // Re-running extraction MUST self-heal by moving the incomplete dir aside and re-extracting.
    let recovered_dir = ensure_runtime_ready(&source, &lifecycle_mu, &cancelled, &hooks)
        .expect("extraction MUST recover when pob2-worker.exe is missing (B3)");
    assert_eq!(recovered_dir, first_dir);
    assert!(recovered_dir.join(".ready").is_file());
    assert_eq!(
        fs::read(&worker_exe).expect("read restored worker exe"),
        b"MZ_TEST_WORKER"
    );

    // N2: Deleting nested `src/Launch.lua` while `.ready` remains MUST also self-heal cleanly.
    let launch_lua = recovered_dir.join("src").join("Launch.lua");
    assert!(launch_lua.is_file());
    fs::remove_file(&launch_lua).expect("delete src/Launch.lua");
    assert!(!launch_lua.exists());
    let recovered_nested = ensure_runtime_ready(&source, &lifecycle_mu, &cancelled, &hooks)
        .expect("extraction MUST recover when src/Launch.lua is missing (N2)");
    assert_eq!(recovered_nested, first_dir);
    assert_eq!(
        fs::read(&launch_lua).expect("read restored src/Launch.lua"),
        b"-- launch\n"
    );
}

#[cfg(windows)]
#[test]
fn n1_prune_stale_runtime_siblings_never_follows_windows_directory_junctions() {
    use std::process::Command;

    let temp = tempfile::tempdir().expect("tempdir");
    let extract_root = temp.path().join("pob2-runtime");
    fs::create_dir_all(&extract_root).expect("mkdir extract_root");

    // Two external target directories with sentinel files that MUST survive untouched.
    let nested_target = temp.path().join("precious_nested_target");
    let top_target = temp.path().join("precious_top_target");
    fs::create_dir_all(&nested_target).expect("mkdir nested_target");
    fs::create_dir_all(&top_target).expect("mkdir top_target");
    let nested_sentinel = nested_target.join("sentinel.txt");
    let top_sentinel = top_target.join("sentinel.txt");
    fs::write(&nested_sentinel, b"DO_NOT_DELETE_NESTED").expect("write nested sentinel");
    fs::write(&top_sentinel, b"DO_NOT_DELETE_TOP").expect("write top sentinel");

    // 1. Stale sibling directory containing a nested Windows directory junction.
    let stale_dir = extract_root.join("deadbeef11112222.stale.42.1");
    fs::create_dir_all(&stale_dir).expect("mkdir stale_dir");
    let nested_junction = stale_dir.join("linked_dir");
    let status_nested = Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &nested_junction.to_string_lossy(),
            &nested_target.to_string_lossy(),
        ])
        .status()
        .expect("mklink /J nested");
    assert!(
        status_nested.success(),
        "mklink /J for nested junction failed"
    );

    // 2. Top-level stale sibling that is itself a Windows directory junction.
    let top_junction = extract_root.join("deadbeef33334444");
    let status_top = Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &top_junction.to_string_lossy(),
            &top_target.to_string_lossy(),
        ])
        .status()
        .expect("mklink /J top");
    assert!(status_top.success(), "mklink /J for top junction failed");

    // Active sibling that must remain intact.
    let keep_dir = extract_root.join("keep000011112222");
    fs::create_dir_all(&keep_dir).expect("mkdir keep_dir");
    fs::write(keep_dir.join(".ready"), b"ok").expect("write keep ready");

    let cancelled = AtomicBool::new(false);
    prune_stale_runtime_siblings_cancellable(&extract_root, "keep000011112222", &cancelled);

    // Both stale siblings & junctions must be removed, keep_dir preserved, and BOTH external
    // target directories + sentinel files MUST remain completely untouched (N1).
    assert!(
        !stale_dir.exists(),
        "stale dir with junction must be removed"
    );
    assert!(
        !top_junction.exists(),
        "top-level junction sibling must be removed"
    );
    assert!(
        keep_dir.join(".ready").is_file(),
        "active runtime dir must be preserved"
    );
    assert_eq!(
        fs::read(&nested_sentinel).expect("nested sentinel MUST survive untouched (N1)"),
        b"DO_NOT_DELETE_NESTED"
    );
    assert_eq!(
        fs::read(&top_sentinel).expect("top sentinel MUST survive untouched (N1)"),
        b"DO_NOT_DELETE_TOP"
    );
}

#[test]
fn nb1_prune_stale_runtime_siblings_aborts_immediately_when_cancelled() {
    let temp = tempfile::tempdir().expect("tempdir");
    let extract_root = temp.path().join("pob2-runtime");
    fs::create_dir_all(&extract_root).expect("mkdir");
    for i in 0..8 {
        let stale = extract_root.join(format!("deadbeef0000000{i}.stale.999.{i}"));
        fs::create_dir_all(&stale).expect("mkdir stale");
        fs::write(stale.join("payload.bin"), vec![0xAA; 1024]).expect("write payload");
    }

    let cancelled = AtomicBool::new(true);
    let started = Instant::now();
    prune_stale_runtime_siblings_cancellable(&extract_root, "keep1234567890ab", &cancelled);
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "cancelled stale pruning should return immediately"
    );
    let remaining_when_cancelled = fs::read_dir(&extract_root)
        .expect("read_dir")
        .flatten()
        .count();
    assert_eq!(
        remaining_when_cancelled, 8,
        "cancelled pruning MUST leave siblings untouched instead of blocking release()"
    );

    cancelled.store(false, Ordering::SeqCst);
    prune_stale_runtime_siblings_cancellable(&extract_root, "keep1234567890ab", &cancelled);
    let remaining_after_prune = fs::read_dir(&extract_root)
        .expect("read_dir")
        .flatten()
        .count();
    assert_eq!(
        remaining_after_prune, 0,
        "uncancelled pruning MUST clean all stale sibling dirs"
    );
}

#[test]
fn b4_starter_xml_selects_damage_socket_group_and_maps_mail_breaker_dagger() {
    // 1. Minion Army Spirit Walker stages 3..10 have Pain Offering as group 1 and Wild Protector
    //    in spirit_gem_entries; mainSocketGroup MUST NOT stay hardcoded to 1.
    let minion_pack =
        bundled_build_pack_by_id("minion_army_spirit_walker").expect("minion starter pack");
    let equipped = BTreeMap::new();
    for (idx, bracket) in minion_pack.brackets.iter().enumerate() {
        let input = Pob2XmlInput {
            build: &minion_pack,
            bracket,
            effective_level: bracket.min_level.max(1),
            effective_allocated_nodes: &bracket.passive_node_ids,
            equipped_gear: &equipped,
            baseline_slot_override: None,
        };
        let xml = synthesize_pob2_xml(&input, None);
        let group_idx = xml
            .split("mainSocketGroup=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .and_then(|s| s.parse::<usize>().ok())
            .expect("mainSocketGroup attribute");
        if idx >= 2 {
            assert!(
                group_idx > 1,
                "minion_army_spirit_walker stage {} ({}) should not select group 1 Pain Offering (got {group_idx})",
                idx + 1,
                bracket.id
            );
        }
    }

    // 2. Eclipse Blade Assassin stages 1..9: Mail Breaker maps to Dagger (Glass Shank), and
    //    final stage b9 MUST skip group 1 Bloodstalker (0 DPS).
    let assassin_pack =
        bundled_build_pack_by_id("eclipse_blade_assassin").expect("assassin starter pack");
    let first_bracket = &assassin_pack.brackets[0];
    let first_input = Pob2XmlInput {
        build: &assassin_pack,
        bracket: first_bracket,
        effective_level: first_bracket.min_level.max(1),
        effective_allocated_nodes: &first_bracket.passive_node_ids,
        equipped_gear: &equipped,
        baseline_slot_override: None,
    };
    let first_xml = synthesize_pob2_xml(&first_input, None);
    assert!(
        first_xml.contains("Item Class: Daggers") && first_xml.contains("Glass Shank"),
        "Mail Breaker MUST map to a Dagger base (Glass Shank) for PoB2:\n{first_xml}"
    );
    let last_bracket = assassin_pack.brackets.last().expect("last bracket");
    let last_input = Pob2XmlInput {
        build: &assassin_pack,
        bracket: last_bracket,
        effective_level: last_bracket.min_level.max(1),
        effective_allocated_nodes: &last_bracket.passive_node_ids,
        equipped_gear: &equipped,
        baseline_slot_override: None,
    };
    let last_xml = synthesize_pob2_xml(&last_input, None);
    let last_group = last_xml
        .split("mainSocketGroup=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .and_then(|s| s.parse::<usize>().ok())
        .expect("mainSocketGroup attribute");
    assert!(
        last_group > 1,
        "eclipse_blade_assassin final stage ({}) MUST skip group 1 Bloodstalker (got {last_group})",
        last_bracket.id
    );

    // 3. Blocker 1 + N5: Every one of the 29 bundled starter stages selects its exact
    //    canonical main skill (aligned with `core::primary_skill_of_stage`, never Snipe
    //    or Ravenous Swarm by support-gem count).
    for build_id in nem_poe2_core::STARTER_BUILD_IDS {
        let pack = bundled_build_pack_by_id(build_id).expect("starter pack");
        for (idx, bracket) in pack.brackets.iter().enumerate() {
            let expected = match (build_id, idx) {
                ("eclipse_blade_assassin", 0..=6) => "Blade of Night",
                ("eclipse_blade_assassin", 7..=8) => "Shadow Assault",
                ("minion_army_spirit_walker", 0..=1) => "Crossbow Shot",
                ("minion_army_spirit_walker", 2..=9) => "Wild Protector",
                ("ice_shot_deadeye", 0..=1) => "Lightning Arrow",
                ("ice_shot_deadeye", 2..=9) => "Ice Shot",
                other => panic!("unexpected stage {other:?}"),
            };
            assert_eq!(
                nem_poe2_core::primary_skill_of_stage(bracket),
                Some(expected),
                "core::primary_skill_of_stage mismatch on {build_id}[{idx}] ({})",
                bracket.id
            );
            let input = Pob2XmlInput {
                build: &pack,
                bracket,
                effective_level: bracket.max_level.clamp(1, 100),
                effective_allocated_nodes: &bracket.passive_node_ids,
                equipped_gear: &equipped,
                baseline_slot_override: None,
            };
            let xml = synthesize_pob2_xml(&input, None);
            let group_idx = xml
                .split("mainSocketGroup=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .and_then(|s| s.parse::<usize>().ok())
                .expect("mainSocketGroup attribute");
            assert_eq!(
                Some(group_idx),
                nem_poe2_core::primary_skill_group_index_of_stage(bracket),
                "xml_bridge mainSocketGroup MUST match core::primary_skill_group_index_of_stage on {build_id}[{idx}]"
            );
        }
    }
}

#[test]
fn b1_controller_emits_superseded_and_never_drops_completed_outcomes() {
    let base = Pob2StatSnapshot {
        combined_dps: 1000.0,
        total_ehp: 2000.0,
        life: 600.0,
        energy_shield: 0.0,
        main_skill: "Ice Shot".to_string(),
    };
    let cand = Pob2StatSnapshot {
        combined_dps: 1120.0,
        total_ehp: 2100.0,
        life: 650.0,
        energy_shield: 0.0,
        main_skill: "Ice Shot".to_string(),
    };

    // 1. Slow first request allows queueing rapid Boots -> Helmet -> Gloves requests while
    //    Equipped + Candidate coexist without overwriting each other.
    let first_entered = Arc::new(Barrier::new(2));
    let first_entered_bg = Arc::clone(&first_entered);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&calls);

    struct NoopKill;
    impl WorkerKillHandle for NoopKill {
        fn kill_now(&self) {}
    }

    struct GateAdapter {
        base: Pob2StatSnapshot,
        cand: Pob2StatSnapshot,
        calls: Arc<AtomicUsize>,
        first_entered: Arc<Barrier>,
    }
    impl Pob2EnginePort for GateAdapter {
        fn kill_handle(&self) -> Arc<dyn WorkerKillHandle> {
            Arc::new(NoopKill)
        }
        fn evaluate_swap(&mut self, req: &WorkerSwapRequest) -> Result<Pob2DeltaReport, Pob2Error> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                self.first_entered.wait();
                std::thread::sleep(Duration::from_millis(60));
            }
            Ok(Pob2DeltaReport::from_snapshots(
                req.slot,
                req.fidelity.clone(),
                self.base.clone(),
                self.cand.clone(),
                1,
                false,
            ))
        }
        fn shutdown(&mut self) {}
    }

    let mut ctrl = Pob2WorkerController::spawn(Box::new(GateAdapter {
        base,
        cand,
        calls: calls_bg,
        first_entered: first_entered_bg,
    }));

    let mut req_boots = dummy_swap_request();
    req_boots.request_key = "eq:boots".to_string();
    req_boots.target = Pob2EvalTarget::Equipped(EquippedSlot::Boots);

    let mut req_helm = dummy_swap_request();
    req_helm.request_key = "eq:helm".to_string();
    req_helm.target = Pob2EvalTarget::Equipped(EquippedSlot::Helmet);
    req_helm.worker_req.slot = EquippedSlot::Helmet;
    req_helm.worker_req.slot_name = "Helmet";

    let mut req_gloves = dummy_swap_request();
    req_gloves.request_key = "eq:gloves".to_string();
    req_gloves.target = Pob2EvalTarget::Equipped(EquippedSlot::Gloves);
    req_gloves.worker_req.slot = EquippedSlot::Gloves;
    req_gloves.worker_req.slot_name = "Gloves";

    let mut req_cand = dummy_swap_request();
    req_cand.request_key = "cand:gloves".to_string();
    req_cand.target = Pob2EvalTarget::Candidate(EquippedSlot::Gloves);
    req_cand.worker_req.slot = EquippedSlot::Gloves;
    req_cand.worker_req.slot_name = "Gloves";

    ctrl.request_eval(req_boots, None);
    first_entered.wait();

    // While eq:boots is running, queue eq:helm, overwrite with eq:gloves, and also queue cand:gloves.
    ctrl.request_eval(req_helm, None);
    ctrl.request_eval(req_gloves, None);
    ctrl.request_eval(req_cand, None);

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut seen = Vec::new();
    while seen.len() < 4 && Instant::now() < deadline {
        seen.extend(ctrl.poll_results());
        std::thread::sleep(Duration::from_millis(5));
    }
    ctrl.release();

    assert_eq!(
        seen.len(),
        4,
        "every submitted request MUST produce a terminal outcome (completed or Superseded): {seen:?}"
    );
    let by_key: BTreeMap<String, &Result<Pob2DeltaReport, Pob2Error>> = seen
        .iter()
        .map(|o| (o.request_key.clone(), &o.result))
        .collect();
    assert!(by_key["eq:boots"].is_ok(), "eq:boots should complete");
    assert_eq!(
        *by_key["eq:helm"],
        Err(Pob2Error::Superseded),
        "overwritten pending eq:helm MUST report Superseded"
    );
    assert!(by_key["eq:gloves"].is_ok(), "eq:gloves should complete");
    assert!(
        by_key["cand:gloves"].is_ok(),
        "cand:gloves MUST NOT be overwritten by Equipped requests"
    );
}

#[test]
fn snipe_first_generic_import_preserves_snipe_primary_skill_and_import_id() {
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use nem_poe2_core::{
        BuildImportInput, import_build, primary_skill_group_index_of_stage, primary_skill_of_stage,
    };

    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="55" targetVersion="0_1" className="Ranger" ascendClassName="Deadeye" mainSocketGroup="1"/>
  <Tree activeSpec="1">
    <Spec title="Snipe Setup" treeVersion="1_0" classId="2" ascendClassId="1" nodes="50459,56651"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Snipe">
      <Skill enabled="true" label="Snipe">
        <Gem nameSpec="Snipe" level="14" quality="0" enabled="true"/>
        <Gem nameSpec="Concentrated Area" level="14" quality="0" enabled="true"/>
      </Skill>
      <Skill enabled="true" label="Lightning Arrow">
        <Gem nameSpec="Lightning Arrow" level="14" quality="0" enabled="true"/>
        <Gem nameSpec="Martial Tempo" level="14" quality="0" enabled="true"/>
        <Gem nameSpec="Primal Armament" level="14" quality="0" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">Item Class: Bows
Rarity: Normal
Shortbow</Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1"/>
    </ItemSet>
  </Items>
</PathOfBuilding2>"#;

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(xml.as_bytes()).expect("zlib write");
    let share_code = base64::engine::general_purpose::URL_SAFE.encode(enc.finish().expect("zlib"));

    let pack =
        import_build(BuildImportInput::Pob2ShareCode(&share_code)).expect("import snipe pob2");
    let id_lower = pack.id.to_ascii_lowercase();
    assert!(
        id_lower.contains("snipe") && !id_lower.contains("lightning"),
        "generated import ID MUST preserve first-listed Snipe, got '{}'",
        pack.id
    );
    assert!(
        pack.name.starts_with("Snipe "),
        "generated build title MUST preserve Snipe, got '{}'",
        pack.name
    );

    let bracket = &pack.brackets[0];
    assert_eq!(primary_skill_of_stage(bracket), Some("Snipe"));
    assert_eq!(primary_skill_group_index_of_stage(bracket), Some(1));

    let empty_gear = BTreeMap::new();
    let synth = synthesize_pob2_xml(
        &Pob2XmlInput {
            build: &pack,
            bracket,
            effective_level: 55,
            effective_allocated_nodes: &bracket.passive_node_ids,
            equipped_gear: &empty_gear,
            baseline_slot_override: None,
        },
        None,
    );
    assert!(
        synth.contains(r#"mainSocketGroup="1""#),
        "synthesized XML for Snipe-first build MUST select mainSocketGroup=\"1\", got:\n{synth}"
    );
}
