use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use nem_poe2_core::{
    AppPaths, CompanionSession, LogEvent, LogTailer, MAX_SEED_TAIL_BYTES, STATE_SCHEMA_VERSION,
    SessionEffect, SessionEvent, bundled_build_packs, detect_client_log_path, load_session,
    parse_client_log_line, parse_steam_library_folders_vdf, save_session_atomic,
};
use tempfile::TempDir;

#[test]
fn steam_vdf_parser_extracts_escaped_non_c_libraries_and_auto_detects_client_log() {
    let dir = TempDir::new().expect("tempdir");
    let steam_lib = dir.path().join("SteamLibD");
    let log_file = steam_lib
        .join("steamapps")
        .join("common")
        .join("Path of Exile 2")
        .join("logs")
        .join("Client.txt");
    fs::create_dir_all(log_file.parent().unwrap()).unwrap();
    fs::write(&log_file, "").unwrap();

    let escaped_d = steam_lib.to_string_lossy().replace('\\', "\\\\");
    let synthetic_vdf = format!(
        r#"
"libraryfolders"
{{
	"0"
	{{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}}
	"1"
	{{
		"path"		"{escaped_d}"
		"label"		"GamesSSD"
	}}
	"2"
	{{
		"path"		"Z:\\NonExistent\\Steam"
	}}
}}
"#
    );

    let parsed = parse_steam_library_folders_vdf(&synthetic_vdf);
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0], PathBuf::from(r"C:\Program Files (x86)\Steam"));
    assert_eq!(parsed[1], steam_lib);
    assert_eq!(parsed[2], PathBuf::from(r"Z:\NonExistent\Steam"));

    let detected = detect_client_log_path(Some(&synthetic_vdf), &[]);
    assert_eq!(detected, Some(log_file));
}

#[test]
fn standalone_ggg_install_path_detected_when_steam_absent() {
    let dir = TempDir::new().expect("tempdir");
    let standalone_log = dir
        .path()
        .join("Grinding Gear Games")
        .join("Path of Exile 2")
        .join("logs")
        .join("Client.txt");
    fs::create_dir_all(standalone_log.parent().unwrap()).unwrap();
    fs::write(&standalone_log, "").unwrap();

    let detected = detect_client_log_path(None, &[dir.path().to_path_buf()]);
    assert_eq!(detected, Some(standalone_log));
}

#[test]
fn parser_recognizes_all_seven_poe2_events_and_filters_scene_noise() {
    assert_eq!(
        parse_client_log_line(
            r#"2026/12/25 19:00:01 123456 8a9b0c1d [INFO Client 4242] Generating level 4 area "G1_2" with seed 987654321"#
        ),
        Some(LogEvent::AreaGenerated {
            area_level: 4,
            zone_id: "G1_2".to_string(),
            seed: 987654321,
        })
    );

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:00:02 123457 8a9b0c1d [INFO Client 4242] [SCENE] Set Source [Clearfell]"
        ),
        Some(LogEvent::SceneEntered {
            zone_name: "Clearfell".to_string(),
        })
    );

    // P2-F2: ignore (null), (unknown), Act N (case-insensitive), and blank scene names.
    for noisy in [
        "2026/12/25 19:00:02 123457 8a9b0c1d [INFO Client 4242] [SCENE] Set Source [(null)]",
        "2026/12/25 19:00:02 123457 8a9b0c1d [INFO Client 4242] [SCENE] Set Source [(unknown)]",
        "2026/12/25 19:00:02 123457 8a9b0c1d [INFO Client 4242] [SCENE] Set Source [Act 1]",
        "2026/12/25 19:00:02 123457 8a9b0c1d [INFO Client 4242] [SCENE] Set Source [act 2]",
        "2026/12/25 19:00:02 123457 8a9b0c1d [INFO Client 4242] [SCENE] Set Source [   ]",
    ] {
        assert_eq!(parse_client_log_line(noisy), None, "should ignore: {noisy}");
    }

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:05:10 123500 8a9b0c1d [INFO Client 4242] : NemBlade (Assassin) is now level 14"
        ),
        Some(LogEvent::LevelUp {
            character_name: "NemBlade".to_string(),
            class_name: "Assassin".to_string(),
            level: 14,
        })
    );

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:05:15 123505 8a9b0c1d [INFO Client 4242] Successfully allocated passive skill id: 10101, name: Blur"
        ),
        Some(LogEvent::PassiveAllocated {
            skill_id: 10101,
            name: "Blur".to_string(),
        })
    );

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:06:00 123600 8a9b0c1d [INFO Client 4242] : NemBlade has been slain."
        ),
        Some(LogEvent::PlayerSlain {
            character_name: "NemBlade".to_string(),
        })
    );

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:06:05 123605 8a9b0c1d [INFO Client 4242] : PartnerBolts has joined the area."
        ),
        Some(LogEvent::PeerJoinedArea {
            character_name: "PartnerBolts".to_string(),
        })
    );

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:07:00 123700 8a9b0c1d [INFO Client 4242] [Item Filter] Finished reloading online filter NeverSink_PoE2_SemiStrict. Result: true."
        ),
        Some(LogEvent::FilterReloaded {
            filter_name: "NeverSink_PoE2_SemiStrict".to_string(),
            succeeded: true,
            is_online: true,
        })
    );

    assert_eq!(
        parse_client_log_line(
            "2026/12/25 19:07:10 123710 8a9b0c1d [INFO Client 4242] [Item Filter] Finished reloading filter Nem-CoOp-NeverSink.filter. Result: false."
        ),
        Some(LogEvent::FilterReloaded {
            filter_name: "Nem-CoOp-NeverSink.filter".to_string(),
            succeeded: false,
            is_online: false,
        })
    );
}

#[test]
fn parser_blocks_spoofed_chat_lines_for_all_event_types() {
    // D3 & P2-N6: chat lines with global/party/whisper/local senders or missing
    // timestamp+Client prefix must NEVER parse as game events.
    let spoofed_lines = [
        r#"2026/12/25 19:10:00 124000 8a9b0c1d [INFO Client 4242] #Troll: Generating level 65 area "G1_2" with seed 123"#,
        "2026/12/25 19:10:01 124001 8a9b0c1d [INFO Client 4242] %PartyTroll: [SCENE] Set Source [Freythorn]",
        "2026/12/25 19:10:02 124002 8a9b0c1d [INFO Client 4242] @From Whisperer: : NemBlade (Assassin) is now level 99",
        "2026/12/25 19:10:03 124003 8a9b0c1d [INFO Client 4242] LocalPlayer: NemBlade (Assassin) is now level 99",
        "2026/12/25 19:10:04 124004 8a9b0c1d [INFO Client 4242] #Global: : NemBlade has been slain.",
        "2026/12/25 19:10:05 124005 8a9b0c1d [INFO Client 4242] #Global: : FakePeer has joined the area.",
        "2026/12/25 19:10:06 124006 8a9b0c1d [INFO Client 4242] &Guild: [Item Filter] Finished reloading filter Evil.filter. Result: true.",
        "2026/12/25 19:10:07 124007 8a9b0c1d [INFO Client 4242] $Trade: Successfully allocated passive skill id: 10101, name: Blur",
        r#"Generating level 4 area "G1_2" with seed 987654321"#,
        ": NemBlade (Assassin) is now level 50",
    ];

    for line in spoofed_lines {
        assert_eq!(
            parse_client_log_line(line),
            None,
            "spoofed line must be rejected: {line}"
        );
    }
}

#[test]
fn session_handles_ascendancy_level_ups_bracket_advance_and_build_switch_suggestion() {
    let mut session = CompanionSession::new();
    assert_eq!(session.active_build_id, "eclipse_blade_assassin");

    // 3 bundled live Maxroll PoE 2 1.0 packs: 9 Assassin, 10 Spirit Walker, 10 Deadeye (29 total).
    let packs = bundled_build_packs();
    assert_eq!(packs.len(), 3);
    let total_brackets: usize = packs.iter().map(|p| p.brackets.len()).sum();
    assert_eq!(total_brackets, 29);

    let expected_ranges = [
        (
            "eclipse_blade_assassin",
            vec![
                (1, 15),
                (16, 32),
                (33, 45),
                (46, 53),
                (54, 60),
                (61, 65),
                (66, 84),
                (85, 94),
                (95, 100),
            ],
        ),
        (
            "minion_army_spirit_walker",
            vec![
                (1, 15),
                (16, 21),
                (22, 32),
                (33, 45),
                (46, 53),
                (54, 60),
                (61, 65),
                (66, 84),
                (85, 89),
                (90, 100),
            ],
        ),
        (
            "ice_shot_deadeye",
            vec![
                (1, 5),
                (6, 14),
                (15, 15),
                (16, 32),
                (33, 45),
                (46, 53),
                (54, 60),
                (61, 65),
                (66, 89),
                (90, 100),
            ],
        ),
    ];
    for (id, expected) in expected_ranges {
        let pack = packs.iter().find(|p| p.id == id).expect("bundled pack");
        let ranges: Vec<(u8, u8)> = pack
            .brackets
            .iter()
            .map(|b| (b.min_level, b.max_level))
            .collect();
        assert_eq!(ranges, expected, "pack {id} bracket ranges mismatch");
    }

    // First Shadow level-up binds character name to active Assassin pack.
    let effects = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "NemBlade".to_string(),
        class_name: "Shadow".to_string(),
        level: 10,
    }));
    assert_eq!(session.local_status.level, 10);
    assert_eq!(session.active_bracket_index(), Some(0));
    assert!(effects.contains(&SessionEffect::PersistSnapshot));

    // Ascendancy alias "Assassin" advances bracket from 1-15 to 16-32.
    let effects = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "NemBlade".to_string(),
        class_name: "Assassin".to_string(),
        level: 16,
    }));
    assert_eq!(session.local_status.level, 16);
    assert_eq!(session.active_bracket_index(), Some(1));
    assert!(effects.contains(&SessionEffect::BracketAdvanced {
        build_id: "eclipse_blade_assassin".to_string(),
        bracket_index: 1,
        min_level: 16,
        max_level: 32,
    }));

    // Level-up for Slot 1 Solo Deadeye ("RangerHero") emits SuggestBuildSwitch
    // WITHOUT overwriting active Assassin level or bracket!
    let effects = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerHero".to_string(),
        class_name: "Deadeye".to_string(),
        level: 45,
    }));
    assert_eq!(session.local_status.level, 16);
    assert_eq!(session.active_build_id, "eclipse_blade_assassin");
    assert_eq!(session.active_bracket_index(), Some(1));
    assert!(effects.contains(&SessionEffect::SuggestBuildSwitch {
        suggested_build_id: "ice_shot_deadeye".to_string(),
        suggested_build_name: "Ice Shot Arrow Deadeye".to_string(),
        character_name: "RangerHero".to_string(),
        class_name: "Deadeye".to_string(),
        level: 45,
    }));

    // Level-up for another class build (Amazon -> Spirit Walker pack) suggests a switch
    // WITHOUT overwriting the active Assassin's level or bracket.
    let effects = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "AltAmazon".to_string(),
        class_name: "Amazon".to_string(),
        level: 15,
    }));
    assert_eq!(session.local_status.level, 16);
    assert!(effects.iter().any(|e| matches!(
        e,
        SessionEffect::SuggestBuildSwitch {
            suggested_build_id,
            ..
        } if suggested_build_id == "minion_army_spirit_walker"
    )));

    // Inline bracket edit updates vendor regex & notes and requests persistence.
    let edit_effects = session.apply(SessionEvent::UpdateBracket {
        build_id: "eclipse_blade_assassin".to_string(),
        bracket_index: 1,
        vendor_regex: Some("custom|regex".to_string()),
        notes: Some("Updated Act 2 note".to_string()),
    });
    assert_eq!(edit_effects, vec![SessionEffect::PersistSnapshot]);
    let active_bracket = session.active_bracket().unwrap();
    assert_eq!(active_bracket.vendor_regex, "custom|regex");
    assert_eq!(active_bracket.notes, "Updated Act 2 note");
}

#[test]
fn seed_from_tail_reads_only_trailing_256kib_and_applies_silently() {
    let dir = TempDir::new().expect("tempdir");
    let log_path = dir.path().join("Client.txt");

    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
        .unwrap();

    // Write an early historical event that will be pushed beyond the 256 KiB tail window.
    writeln!(
        file,
        r#"2026/12/25 18:00:00 1000 00000001 [INFO Client 1] Generating level 1 area "G1_1" with seed 111"#
    )
    .unwrap();
    let filler_line =
        "2026/12/25 18:00:01 1001 00000001 [INFO Client 1] [SCENE] Set Source [(null)]\n";
    let repetitions = (MAX_SEED_TAIL_BYTES as usize / filler_line.len()) + 50;
    for _ in 0..repetitions {
        file.write_all(filler_line.as_bytes()).unwrap();
    }
    writeln!(
        file,
        r#"2026/12/25 19:30:00 9000 00000002 [INFO Client 1] Generating level 16 area "G2_1" with seed 222"#
    )
    .unwrap();
    writeln!(
        file,
        "2026/12/25 19:30:01 9001 00000002 [INFO Client 1] [SCENE] Set Source [Vastiri Outskirts]"
    )
    .unwrap();
    file.flush().unwrap();

    let (seed_events, end_offset) = LogTailer::seed_from_tail(&log_path).unwrap();
    assert!(end_offset > MAX_SEED_TAIL_BYTES);
    assert_eq!(seed_events.len(), 2);
    assert!(matches!(
        &seed_events[0],
        LogEvent::AreaGenerated {
            area_level: 16,
            zone_id,
            ..
        } if zone_id == "G2_1"
    ));

    // Applying seeded events restores state WITHOUT emitting live alerts.
    let mut session = CompanionSession::new();
    let effects = session.apply(SessionEvent::SeedLogEvents(seed_events));
    assert!(effects.is_empty());
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G2_1"));
    assert_eq!(session.local_status.area_level, Some(16));
    assert_eq!(
        session.local_status.friendly_zone.as_deref(),
        Some("Vastiri Outskirts")
    );
}

#[test]
fn log_tailer_handles_missing_file_partial_lines_non_utf8_rotation_and_clean_join() {
    let dir = TempDir::new().expect("tempdir");
    let log_path = dir.path().join("Client.txt");

    // Start tailer BEFORE Client.txt exists.
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let handle = LogTailer::spawn_with_options(
        log_path.clone(),
        0,
        Duration::from_millis(15),
        tx,
        Arc::clone(&stop),
    );

    // Create file with a partial line (no trailing newline yet).
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&log_path)
            .unwrap();
        f.write_all(b"2026/12/25 20:00:00 100 aabbccdd [INFO Client 7] [SCENE] Set Source [Clea")
            .unwrap();
        f.flush().unwrap();
    }

    // Should not emit anything yet while line is incomplete.
    assert!(rx.recv_timeout(Duration::from_millis(60)).is_err());

    // Finish the partial line + append a line containing invalid UTF-8 bytes.
    {
        let mut f = OpenOptions::new().append(true).open(&log_path).unwrap();
        f.write_all(b"rfell]\n").unwrap();
        let mut non_utf8_line =
            b"2026/12/25 20:00:01 101 aabbccdd [INFO Client 7] : Hero\xFF (Shadow) is now level 5\n"
                .to_vec();
        f.write_all(&non_utf8_line).unwrap();
        non_utf8_line.clear();
        f.flush().unwrap();
    }

    let ev1 = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("scene event");
    assert_eq!(
        ev1,
        LogEvent::SceneEntered {
            zone_name: "Clearfell".to_string()
        }
    );

    let ev2 = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("lossy utf8 level up event");
    assert_eq!(
        ev2,
        LogEvent::LevelUp {
            character_name: "Hero\u{FFFD}".to_string(),
            class_name: "Shadow".to_string(),
            level: 5,
        }
    );

    // Simulate log rotation/truncation (file shrinks below current offset).
    {
        let mut f = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&log_path)
            .unwrap();
        writeln!(
            f,
            "2026/12/25 20:01:00 200 aabbccdd [INFO Client 8] : PartnerBolts has joined the area."
        )
        .unwrap();
        f.flush().unwrap();
    }

    let ev3 = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("post-rotation event");
    assert_eq!(
        ev3,
        LogEvent::PeerJoinedArea {
            character_name: "PartnerBolts".to_string()
        }
    );

    // Signal stop and confirm clean thread join.
    stop.store(true, Ordering::Release);
    handle.join().expect("tailer thread joins cleanly");
}

#[test]
fn atomic_state_json_persistence_round_trips_inside_tempdir() {
    let dir = TempDir::new().expect("tempdir");
    let paths = AppPaths::with_roots(dir.path().join("data"), None, dir.path().join("poe2_user"));

    assert!(load_session(&paths.data_dir).unwrap().is_none());

    let mut session = CompanionSession::new();
    session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "NemBlade".to_string(),
        class_name: "Assassin".to_string(),
        level: 27,
    }));

    let saved_path = save_session_atomic(&paths.data_dir, &session).unwrap();
    assert_eq!(saved_path, paths.state_file_path());
    assert!(saved_path.is_file());

    // No stray .tmp file left behind after atomic rename.
    let entries: Vec<_> = fs::read_dir(&paths.data_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["state.json"]);

    let loaded = load_session(&paths.data_dir)
        .unwrap()
        .expect("loaded session");
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.local_status.level, 27);
    assert_eq!(
        loaded.local_status.character_name.as_deref(),
        Some("NemBlade")
    );
    assert_eq!(loaded.active_bracket_index(), Some(1));
}
