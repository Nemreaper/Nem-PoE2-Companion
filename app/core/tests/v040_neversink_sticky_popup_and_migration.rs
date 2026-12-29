use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use nem_poe2_core::{
    ActiveZonePrompt, CompanionSession, DeployedFilterInfo, EquippedSlot, GearSlot, HttpGetOutcome,
    LogEvent, NEVERSINK_CACHE_DIRNAME, NEVERSINK_LATEST_RELEASE_API_URL,
    NEVERSINK_MAX_FILTER_BYTES, NEVERSINK_TAGS_API_URL, NEVERSINK_USER_AGENT, NeverSinkError,
    NeverSinkStrictness, NeverSinkTransport, PlayerStatus, STATE_FILENAME, STATE_SCHEMA_VERSION,
    SessionEffect, SessionEvent, Trade2Settings, Trade2Status, WeaponSet, atomic_write_with_backup,
    build_trade2_slot_search, bundled_build_packs, deploy_neversink_filter_with,
    humanize_stat_priority_label, load_session, load_session_with_migration_flag,
    read_bounded_stream, resolve_neversink_redirect, resolve_trade2_stat_id, save_session_atomic,
    validate_deploy_directory, validate_filter_filename, validate_neversink_filter_bytes,
    validate_neversink_url, validate_release_tag,
};
use tempfile::TempDir;

const SAMPLE_NEVERSINK_FILTER_103A: &str = "\
#===============================================================================================================
# NeverSink's Indepth Loot Filter - for Path of Exile 2
#===============================================================================================================
# VERSION:  1.0.3a
# TYPE:     2-SEMI-STRICT
# AUTHOR:   NeverSink

Show
    Class \"Currency\"
    BaseType \"Divine Orb\"
    SetFontSize 45
";

const SAMPLE_NEVERSINK_FILTER_104: &str = "\
#===============================================================================================================
# NeverSink's Indepth Loot Filter - for Path of Exile 2
#===============================================================================================================
# VERSION:  1.0.4
# TYPE:     3-STRICT
# AUTHOR:   NeverSink

Show
    Class \"Currency\"
    BaseType \"Mirror of Kalandra\"
    SetFontSize 45
";

type MockResponder = Box<
    dyn Fn(&str, Option<&str>, bool, usize) -> Result<HttpGetOutcome, NeverSinkError> + Send + Sync,
>;

struct MockNeverSinkTransport {
    calls: Mutex<Vec<(String, Option<String>)>>,
    responder: MockResponder,
}

impl MockNeverSinkTransport {
    fn new<F>(f: F) -> Self
    where
        F: Fn(&str, Option<&str>, bool, usize) -> Result<HttpGetOutcome, NeverSinkError>
            + Send
            + Sync
            + 'static,
    {
        Self {
            calls: Mutex::new(Vec::new()),
            responder: Box::new(f),
        }
    }

    fn calls(&self) -> Vec<(String, Option<String>)> {
        self.calls.lock().unwrap().clone()
    }
}

impl NeverSinkTransport for MockNeverSinkTransport {
    fn get_bytes(
        &self,
        url: &str,
        etag: Option<&str>,
        accept_github_json: bool,
        max_bytes: usize,
    ) -> Result<HttpGetOutcome, NeverSinkError> {
        self.calls
            .lock()
            .unwrap()
            .push((url.to_string(), etag.map(str::to_string)));
        (self.responder)(url, etag, accept_github_json, max_bytes)
    }
}

#[test]
fn atomic_write_with_backup_creates_clean_file_and_bak_without_orphan_tmp() {
    let dir = TempDir::new().expect("tempdir");
    let target = dir
        .path()
        .join("NeverSink's filter 2 - 2-SEMI-STRICT.filter");

    // 1. Fresh write creates file with no .bak and no leftover .tmp files.
    let first_bak = atomic_write_with_backup(&target, b"version 1").expect("fresh atomic write");
    assert!(first_bak.is_none());
    assert_eq!(fs::read(&target).unwrap(), b"version 1");

    // 2. Overwrite creates .bak containing old contents and atomically replaces target.
    let second_bak = atomic_write_with_backup(&target, b"version 2")
        .expect("overwrite atomic write")
        .expect("backup path returned");
    assert_eq!(fs::read(&target).unwrap(), b"version 2");
    assert_eq!(fs::read(&second_bak).unwrap(), b"version 1");

    let entries: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries.len(), 2);
    assert!(!entries.iter().any(|name| name.contains(".tmp.")));
}

#[test]
fn neversink_safety_validators_enforce_allowlist_tag_filename_online_filters_and_2mib_cap() {
    // 1. User-Agent matches current package version (`Nem-PoE2-Companion/<CARGO_PKG_VERSION>`).
    assert_eq!(
        NEVERSINK_USER_AGENT,
        concat!("Nem-PoE2-Companion/", env!("CARGO_PKG_VERSION"))
    );

    // 2. Strict URL encoding for official NeverSink filenames.
    assert_eq!(
        NeverSinkStrictness::default(),
        NeverSinkStrictness::SemiStrict
    );
    assert_eq!(
        NeverSinkStrictness::SemiStrict
            .raw_download_url("1.0.3a")
            .unwrap(),
        "https://raw.githubusercontent.com/NeverSinkDev/NeverSink-Filter-for-PoE2/1.0.3a/NeverSink%27s%20filter%202%20-%202-SEMI-STRICT.filter"
    );
    for tier in NeverSinkStrictness::ALL {
        let url = tier.raw_download_url("1.0.3a").expect("valid raw url");
        assert!(validate_neversink_url(&url).is_ok());
        assert!(validate_filter_filename(tier.filename()).is_ok());
    }

    // 3. Disallowed URLs rejected (HTTP, wrong host, userinfo, port, IP literal, whitespace).
    for bad_url in [
        "http://api.github.com/repos/NeverSinkDev/NeverSink-Filter-for-PoE2/releases/latest",
        "https://evil.example.com/NeverSink.filter",
        "https://user:pass@raw.githubusercontent.com/NeverSinkDev/NeverSink-Filter-for-PoE2/1.0.3a/x.filter",
        "https://raw.githubusercontent.com:8443/NeverSinkDev/NeverSink-Filter-for-PoE2/1.0.3a/x.filter",
        "https://127.0.0.1/NeverSink.filter",
        "https://api.github.com/bad url",
    ] {
        assert!(
            matches!(
                validate_neversink_url(bad_url),
                Err(NeverSinkError::InvalidUrl(_))
            ),
            "must reject bad url: {bad_url}"
        );
    }

    // 4. Tag & filename path traversal rejected.
    for bad_tag in [
        "",
        "../main",
        "1.0/../../etc",
        "tag with space",
        "v1?foo=bar",
    ] {
        assert!(
            matches!(
                validate_release_tag(bad_tag),
                Err(NeverSinkError::InvalidTag(_))
            ),
            "must reject bad tag: {bad_tag}"
        );
    }
    for bad_name in [
        "",
        "../evil.filter",
        "sub/evil.filter",
        r"sub\evil.filter",
        "not_a_filter.txt",
    ] {
        assert!(
            matches!(
                validate_filter_filename(bad_name),
                Err(NeverSinkError::UnsafeFilename(_))
            ),
            "must reject bad filename: {bad_name}"
        );
    }

    // 5. OnlineFilters directory strictly rejected (case-insensitive, direct or nested).
    let dir = TempDir::new().expect("tempdir");
    assert!(validate_deploy_directory(dir.path()).is_ok());
    assert!(matches!(
        validate_deploy_directory(&dir.path().join("OnlineFilters")),
        Err(NeverSinkError::OnlineFiltersForbidden(_))
    ));
    assert!(matches!(
        validate_deploy_directory(&dir.path().join("onlinefilters").join("sub")),
        Err(NeverSinkError::OnlineFiltersForbidden(_))
    ));

    // 6. Content validation: valid NeverSink accepted; HTML, invalid UTF-8, missing header/VERSION,
    //    empty, and > 2 MiB payloads rejected strictly.
    let valid = validate_neversink_filter_bytes(SAMPLE_NEVERSINK_FILTER_103A.as_bytes())
        .expect("valid NeverSink filter");
    assert_eq!(valid.filter_version, "1.0.3a");
    assert_eq!(valid.sha256_hex.len(), 64);

    assert!(validate_neversink_filter_bytes(b"").is_err());
    assert!(validate_neversink_filter_bytes(b"\xff\xfe\xfd").is_err());
    assert!(
        validate_neversink_filter_bytes(
            b"<!DOCTYPE html><html><body>NeverSink VERSION: 1.0</body></html>"
        )
        .is_err()
    );
    assert!(
        validate_neversink_filter_bytes(b"# VERSION: 1.0.3a\nShow\n  Class \"Currency\"\n")
            .is_err(),
        "missing NeverSink marker must fail"
    );
    assert!(
        validate_neversink_filter_bytes(b"# NeverSink PoE 2 Filter\nShow\n  Class \"Currency\"\n")
            .is_err(),
        "missing VERSION: header must fail"
    );

    let mut oversized = SAMPLE_NEVERSINK_FILTER_103A.as_bytes().to_vec();
    oversized.resize(NEVERSINK_MAX_FILTER_BYTES + 1, b' ');
    assert!(matches!(
        validate_neversink_filter_bytes(&oversized),
        Err(NeverSinkError::PayloadTooLarge {
            max_bytes: NEVERSINK_MAX_FILTER_BYTES
        })
    ));
}

#[test]
fn neversink_deploy_supports_releases_latest_etag_304_tags_fallback_and_offline_cache() {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().join("data");
    let poe2_dir = dir.path().join("poe2_user");

    // 1. Online deploy via /releases/latest -> caches filter & ETag, writes atomically to poe2_user.
    let t1 = MockNeverSinkTransport::new(|url, _etag, _json, max_bytes| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            Ok(HttpGetOutcome::Ok {
                bytes: br#"{"tag_name":"1.0.3a","draft":false,"prerelease":false}"#.to_vec(),
                etag: Some("\"rel-etag-1\"".to_string()),
            })
        } else {
            assert_eq!(max_bytes, NEVERSINK_MAX_FILTER_BYTES);
            assert!(url.contains("/1.0.3a/NeverSink%27s%20filter%202%20-%202-SEMI-STRICT.filter"));
            Ok(HttpGetOutcome::Ok {
                bytes: SAMPLE_NEVERSINK_FILTER_103A.as_bytes().to_vec(),
                etag: Some("\"filter-etag-103a\"".to_string()),
            })
        }
    });

    let r1 =
        deploy_neversink_filter_with(NeverSinkStrictness::SemiStrict, &data_dir, &poe2_dir, &t1)
            .expect("first online deploy");
    assert_eq!(r1.tag, "1.0.3a");
    assert_eq!(r1.filter_version, "1.0.3a");
    assert_eq!(r1.filename, NeverSinkStrictness::SemiStrict.filename());
    assert!(r1.backup_path.is_none());
    assert!(!r1.from_offline_cache);
    assert!(!r1.reused_cache_via_etag);
    assert_eq!(
        fs::read_to_string(&r1.deployed_path).unwrap(),
        SAMPLE_NEVERSINK_FILTER_103A
    );

    // 2. Second deploy sends conditional If-None-Match ETags -> 304 Not Modified reuses verified cache
    //    AND skips rewriting byte-identical content on disk (`v0.4.0 F1`)!
    let t2 = MockNeverSinkTransport::new(|url, etag, _json, _max_bytes| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            assert_eq!(etag, Some("\"rel-etag-1\""));
            Ok(HttpGetOutcome::NotModified)
        } else {
            assert_eq!(etag, Some("\"filter-etag-103a\""));
            Ok(HttpGetOutcome::NotModified)
        }
    });

    let r2 =
        deploy_neversink_filter_with(NeverSinkStrictness::SemiStrict, &data_dir, &poe2_dir, &t2)
            .expect("ETag 304 redeploy");
    assert_eq!(r2.tag, "1.0.3a");
    assert!(r2.reused_cache_via_etag);
    assert!(!r2.from_offline_cache);
    assert!(
        r2.backup_path.is_none(),
        "F1: byte-identical redeploy must skip rewriting and not create a redundant .bak"
    );
    assert_eq!(r2.sha256_hex, r1.sha256_hex);

    // 3. Network outage falls back cleanly to verified offline cache for previously downloaded preset!
    let t_offline = MockNeverSinkTransport::new(|_url, _etag, _json, _max_bytes| {
        Err(NeverSinkError::Network("simulated DNS failure".to_string()))
    });
    let r3 = deploy_neversink_filter_with(
        NeverSinkStrictness::SemiStrict,
        &data_dir,
        &poe2_dir,
        &t_offline,
    )
    .expect("offline cache fallback");
    assert!(r3.from_offline_cache);
    assert_eq!(r3.tag, "1.0.3a");
    assert_eq!(r3.filter_version, "1.0.3a");

    // 4. /releases/latest failure falls back cleanly to /tags for Strict preset!
    let t_tags = MockNeverSinkTransport::new(|url, _etag, _json, _max_bytes| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            Err(NeverSinkError::Network("404 no releases".to_string()))
        } else if url == NEVERSINK_TAGS_API_URL {
            Ok(HttpGetOutcome::Ok {
                bytes: br#"[{"name":"1.0.4"}]"#.to_vec(),
                etag: None,
            })
        } else {
            assert!(url.contains("/1.0.4/NeverSink%27s%20filter%202%20-%203-STRICT.filter"));
            Ok(HttpGetOutcome::Ok {
                bytes: SAMPLE_NEVERSINK_FILTER_104.as_bytes().to_vec(),
                etag: Some("\"filter-etag-104\"".to_string()),
            })
        }
    });

    let r4 =
        deploy_neversink_filter_with(NeverSinkStrictness::Strict, &data_dir, &poe2_dir, &t_tags)
            .expect("/tags fallback deploy");
    assert_eq!(r4.tag, "1.0.4");
    assert_eq!(r4.filter_version, "1.0.4");
    assert_eq!(t_tags.calls().len(), 3);
    assert!(r4.deployed_path.is_file());

    // 5. Reject deploying into OnlineFilters\ BEFORE touching the network!
    let t_never_called = MockNeverSinkTransport::new(|_url, _etag, _json, _max_bytes| {
        panic!("transport must not be called when deploy dir is OnlineFilters")
    });
    let err = deploy_neversink_filter_with(
        NeverSinkStrictness::SemiStrict,
        &data_dir,
        &poe2_dir.join("OnlineFilters"),
        &t_never_called,
    )
    .unwrap_err();
    assert!(matches!(err, NeverSinkError::OnlineFiltersForbidden(_)));
}

#[test]
fn pillar3_sticky_zone_bonus_popup_fixes_all_three_root_causes() {
    let dir = TempDir::new().expect("tempdir");

    // --- Root Cause 1: DismissZonePrompt persists immediately AND blocks re-trigger for that build ---
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });

    // Entering Freythorn (G1_12) triggers b2 zone prompt.
    let fx_enter = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 6,
        zone_id: "G1_12".to_string(),
        seed: 1,
    }));
    assert!(fx_enter.iter().any(|e| matches!(
        e,
        SessionEffect::PromptPermanentBonus { bonus_id, .. } if bonus_id == "b2"
    )));
    assert_eq!(
        session
            .active_zone_prompt
            .as_ref()
            .map(|p| p.bonus_id.as_str()),
        Some("b2")
    );

    // Dismissing MUST emit PersistSnapshot and record ("ice_shot_deadeye", "b2") dismissed.
    let fx_dismiss = session.apply(SessionEvent::DismissZonePrompt);
    assert_eq!(fx_dismiss, vec![SessionEffect::PersistSnapshot]);
    assert!(session.active_zone_prompt.is_none());
    assert!(session.is_build_bonus_dismissed("ice_shot_deadeye", "b2"));

    // Repeated PoE 2 AreaGenerated / SceneEntered lines for Freythorn MUST NOT re-trigger b2 on Deadeye!
    let fx_repeat_area = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 6,
        zone_id: "G1_12".to_string(),
        seed: 2,
    }));
    assert!(
        !fx_repeat_area
            .iter()
            .any(|e| matches!(e, SessionEffect::PromptPermanentBonus { .. })),
        "dismissed zone prompt must NOT re-trigger on repeated AreaGenerated"
    );
    assert!(session.active_zone_prompt.is_none());

    let fx_repeat_scene = session.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Freythorn".to_string(),
    }));
    assert!(
        !fx_repeat_scene
            .iter()
            .any(|e| matches!(e, SessionEffect::PromptPermanentBonus { .. })),
        "dismissed zone prompt must NOT re-trigger on repeated SceneEntered"
    );
    assert!(session.active_zone_prompt.is_none());

    // Dismissal is per-build: switching to Assassin (which has NOT dismissed b2) STILL prompts!
    session.apply(SessionEvent::SelectBuild {
        build_id: "eclipse_blade_assassin".to_string(),
    });
    let fx_assassin = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 6,
        zone_id: "G1_12".to_string(),
        seed: 3,
    }));
    assert!(fx_assassin.iter().any(|e| matches!(
        e,
        SessionEffect::PromptPermanentBonus { bonus_id, .. } if bonus_id == "b2"
    )));
    assert_eq!(
        session
            .active_zone_prompt
            .as_ref()
            .map(|p| p.bonus_id.as_str()),
        Some("b2")
    );

    // --- Root Cause 2: Claiming a bonus via ToggleBuildBonus clears matching active_zone_prompt ---
    let fx_claim = session.apply(SessionEvent::ToggleBuildBonus {
        build_id: "eclipse_blade_assassin".to_string(),
        bonus_id: "b2".to_string(),
        claimed: true,
        now_ms: 5_000,
    });
    assert!(fx_claim.contains(&SessionEffect::PersistSnapshot));
    assert!(
        session.active_zone_prompt.is_none(),
        "claiming the active zone bonus must immediately clear active_zone_prompt"
    );

    // Persist and verify dismissed set survives restart cleanly.
    save_session_atomic(dir.path(), &session).expect("save");
    let reloaded = load_session(dir.path()).expect("load").expect("session");
    assert!(reloaded.is_build_bonus_dismissed("ice_shot_deadeye", "b2"));
    assert!(reloaded.is_build_bonus_claimed("eclipse_blade_assassin", "b2"));

    // --- Root Cause 3: Startup sanitization clears stale active_zone_prompt from disk ---
    // Case A: Stale prompt whose bonus is ALREADY CLAIMED for active build.
    let mut stuck_claimed = CompanionSession::new();
    stuck_claimed.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    stuck_claimed.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 6_000,
    });
    stuck_claimed.active_zone_prompt = Some(ActiveZonePrompt {
        bonus_id: "b1".to_string(),
        zone_label: "Clearfell".to_string(),
        reward_summary: "+10% Cold Resistance".to_string(),
        requires_right_click: true,
    });
    save_session_atomic(dir.path(), &stuck_claimed).expect("save stuck claimed");
    let (healed_claimed, did_migrate) = load_session_with_migration_flag(dir.path())
        .expect("load healed claimed")
        .expect("session");
    assert!(
        did_migrate,
        "clearing stale active_zone_prompt must flag persistence"
    );
    assert!(
        healed_claimed.active_zone_prompt.is_none(),
        "startup sanitization must clear already-claimed active_zone_prompt"
    );

    // Case B: Stale prompt whose bonus is ALREADY DISMISSED for active build.
    let mut stuck_dismissed = CompanionSession::new();
    stuck_dismissed.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    stuck_dismissed
        .dismissed_zone_bonuses_by_build
        .entry("ice_shot_deadeye".to_string())
        .or_default()
        .insert("b5".to_string());
    stuck_dismissed.active_zone_prompt = Some(ActiveZonePrompt {
        bonus_id: "b5".to_string(),
        zone_label: "Spires of Garukhan".to_string(),
        reward_summary: "+10% Lightning Resistance".to_string(),
        requires_right_click: false,
    });
    save_session_atomic(dir.path(), &stuck_dismissed).expect("save stuck dismissed");
    let (healed_dismissed, did_migrate_2) = load_session_with_migration_flag(dir.path())
        .expect("load healed dismissed")
        .expect("session");
    assert!(did_migrate_2);
    assert!(
        healed_dismissed.active_zone_prompt.is_none(),
        "startup sanitization must clear already-dismissed active_zone_prompt"
    );
}

#[test]
fn pillar4_lossless_v033_to_v040_state_json_migration_ignores_legacy_lan_filter_fields_and_preserves_all_solo_progress()
 {
    // Construct a real v0.3.3 session snapshot with full build progress, bonuses, equipped gear,
    // weapon set, manual passives, Trade2 settings, and custom bracket notes/regex, then inject
    // all legacy v0.3.3 Co-Op / LAN / Partner / AI-Filter fields that v0.4.0 removed!
    let mut base = CompanionSession::new();
    base.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    base.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerSolo".to_string(),
        class_name: "Deadeye".to_string(),
        level: 38,
    }));
    base.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 38,
        zone_id: "G3_1".to_string(),
        seed: 777,
    }));
    base.apply(SessionEvent::Log(LogEvent::SceneEntered {
        zone_name: "Sandswept Marsh".to_string(),
    }));
    base.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b1".to_string(),
        claimed: true,
        now_ms: 100,
    });
    base.apply(SessionEvent::ToggleBuildBonus {
        build_id: "ice_shot_deadeye".to_string(),
        bonus_id: "b2".to_string(),
        claimed: true,
        now_ms: 101,
    });
    base.apply(SessionEvent::SetActiveWeaponSet {
        weapon_set: WeaponSet::Set2,
    });
    let _ = base.apply_paste_equipped_gear(
        "Item Class: Bows\nRarity: Rare\nFrost String\nDualstring Bow\n--------\nPhysical Damage: 64-128\nAttacks per Second: 1.50\n--------\nRequires: Level 36\n--------\nItem Level: 40\n--------\n+25 to 50 Added Cold Damage\n",
        None,
        200,
    );
    base.apply(SessionEvent::SetManualPassiveTaken {
        build_id: "ice_shot_deadeye".to_string(),
        skill_id: 56651,
        taken: true,
    });
    base.apply(SessionEvent::UpdateBracket {
        build_id: "ice_shot_deadeye".to_string(),
        bracket_index: 3,
        vendor_regex: Some("dualstring|cold|crit|custom".to_string()),
        notes: Some("My custom Act 3 v0.3.3 note.".to_string()),
    });
    base.apply(SessionEvent::UpdateTradeSettings(Trade2Settings {
        league: "Fate of the Vaal".to_string(),
        status: Trade2Status::Online,
        ..Trade2Settings::default()
    }));

    let mut val = serde_json::to_value(&base).expect("serialize");
    let obj = val.as_object_mut().expect("root object");
    // Strip v0.4.0 fields and inject real legacy v0.3.3 LAN / Co-Op / AI-Filter fields!
    obj.remove("dismissed_zone_bonuses_by_build");
    obj.remove("neversink_strictness");
    obj.remove("neversink_deployed");
    obj.insert("local_player_slot".to_string(), serde_json::json!("David"));
    obj.insert(
        "local_player_name".to_string(),
        serde_json::json!("SoloOne"),
    );
    obj.insert("partner_name".to_string(), serde_json::json!("CoopTwo"));
    obj.insert(
        "remote_status".to_string(),
        serde_json::json!({
            "player_slot": "Dj",
            "character_name": "PartnerChar",
            "class_name": "Huntress",
            "level": 35
        }),
    );
    obj.insert(
        "bonus_claims".to_string(),
        serde_json::json!({
            "b1:david": { "claimed": true, "updated_at_ms": 100, "seq": 1, "writer_id": "david" }
        }),
    );
    obj.insert("bonuses_migrated_v024".to_string(), serde_json::json!(true));
    obj.insert(
        "base_filter_path".to_string(),
        serde_json::json!(r"C:\Filters\Old_CoOp_Base.filter"),
    );
    obj.insert(
        "last_peer_joined".to_string(),
        serde_json::json!("PartnerChar"),
    );
    obj.insert("co_op_mode".to_string(), serde_json::json!(true));
    obj.insert("lan_host_pin".to_string(), serde_json::json!("1234"));
    if let Some(ls) = obj.get_mut("local_status").and_then(|v| v.as_object_mut()) {
        ls.insert("player_slot".to_string(), serde_json::json!("David"));
    }
    if let Some(builds) = obj.get_mut("builds").and_then(|v| v.as_array_mut()) {
        for b in builds {
            if let Some(bo) = b.as_object_mut() {
                bo.insert(
                    "default_player_slot".to_string(),
                    serde_json::json!("David"),
                );
            }
        }
    }

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&val).unwrap(),
    )
    .expect("write v0.3.3 state.json");

    let mut loaded = load_session(dir.path())
        .expect("v0.3.3 state.json MUST deserialize cleanly with zero errors")
        .expect("session present");

    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(loaded.active_build_id, "ice_shot_deadeye");
    assert_eq!(
        loaded.local_status.character_name.as_deref(),
        Some("RangerSolo")
    );
    assert_eq!(loaded.local_status.level, 38);
    assert_eq!(loaded.local_status.zone_id.as_deref(), Some("G3_1"));
    assert_eq!(
        loaded.local_status.friendly_zone.as_deref(),
        Some("Sandswept Marsh")
    );
    assert_eq!(loaded.active_weapon_set(), WeaponSet::Set2);
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b2"));
    assert!(
        loaded
            .equipped_gear
            .get("ice_shot_deadeye")
            .is_some_and(|m| m.contains_key(&EquippedSlot::Weapon2))
    );
    assert!(
        loaded
            .effective_allocated_passives("ice_shot_deadeye")
            .contains(&56651)
    );
    assert_eq!(loaded.trade2_settings.league, "Fate of the Vaal");
    assert_eq!(loaded.trade2_settings.status, Trade2Status::Online);
    assert_eq!(loaded.neversink_strictness, NeverSinkStrictness::SemiStrict);
    assert!(loaded.neversink_deployed.is_none());

    let dd = loaded
        .builds
        .iter()
        .find(|b| b.id == "ice_shot_deadeye")
        .unwrap();
    assert_eq!(dd.brackets[3].vendor_regex, "dualstring|cold|crit|custom");
    assert_eq!(dd.brackets[3].notes, "My custom Act 3 v0.3.3 note.");

    // Recording a NeverSink deploy persists cleanly across save/reload!
    let info = DeployedFilterInfo {
        strictness: NeverSinkStrictness::Strict,
        tag: "1.0.3a".to_string(),
        filter_version: "1.0.3a".to_string(),
        filename: NeverSinkStrictness::Strict.filename().to_string(),
        sha256_hex: "0".repeat(64),
        deployed_at_ms: 999,
        from_offline_cache: false,
    };
    let fx_dep = loaded.apply(SessionEvent::RecordNeverSinkDeployed(info.clone()));
    assert_eq!(fx_dep, vec![SessionEffect::PersistSnapshot]);
    save_session_atomic(dir.path(), &loaded).expect("save v0.4.0");
    let reloaded = load_session(dir.path()).expect("reload").expect("session");
    assert_eq!(reloaded.neversink_strictness, NeverSinkStrictness::Strict);
    assert_eq!(reloaded.neversink_deployed, Some(info));

    // Also verify unused imports guard: BTreeMap/BTreeSet used cleanly.
    let _check_types: (BTreeMap<String, BTreeSet<String>>, usize) = (
        reloaded.dismissed_zone_bonuses_by_build,
        reloaded.builds.len(),
    );
}

#[test]
fn v_f1_humanize_stat_priority_label_produces_plain_english_without_affecting_trade2_resolution() {
    // 1. Designer Visual QA examples convert cleanly into natural plain English.
    let cases = [
        (
            "#% increased Physical Damage (local)",
            "Increased Physical Damage",
        ),
        ("Adds # to # Cold Damage (local)", "Added Cold Damage"),
        (
            "# to Level of all Projectile Skills",
            "+Level to Projectile Skills",
        ),
        (
            "#% increased Evasion Rating (local)",
            "Increased Evasion Rating",
        ),
        ("# to maximum Life", "Maximum Life"),
        ("#% increased Attack Speed", "Increased Attack Speed"),
        ("#% to Lightning Resistance", "Lightning Resistance"),
        (
            "[Required] #% increased Movement Speed",
            "Increased Movement Speed",
        ),
        ("Pseudo +#% total Resistance", "Total Resistances"),
    ];
    for (raw, expected) in cases {
        assert_eq!(
            humanize_stat_priority_label(raw),
            expected,
            "humanize({raw:?})"
        );
    }

    // 2. Every ranked_stat across all 3 bundled packs produces non-empty plain English
    //    with ZERO `#`, ZERO `(local)`, and ZERO `[Required]`/`[Optional]` placeholders,
    //    while underlying raw strings still resolve Trade2 stat IDs identically.
    let packs = bundled_build_packs();
    let settings = Trade2Settings::default();
    let status = PlayerStatus::new();
    let mut verified_trade2_weapons = 0usize;
    for pack in &packs {
        for bk in &pack.brackets {
            for gp in &bk.gear_priorities {
                for raw in &gp.ranked_stats {
                    let display = humanize_stat_priority_label(raw);
                    assert!(!display.is_empty(), "empty humanized stat for {raw:?}");
                    assert!(
                        !display.contains('#'),
                        "V-F1: display stat must not contain '#' (raw={raw:?} -> {display:?})"
                    );
                    assert!(
                        !display.to_ascii_lowercase().contains("(local)"),
                        "V-F1: display stat must not contain '(local)' (raw={raw:?} -> {display:?})"
                    );
                    assert!(
                        !display.contains("[Required]") && !display.contains("[Optional]"),
                        "V-F1: display stat must not contain tag brackets (raw={raw:?} -> {display:?})"
                    );
                }
                if gp.slot == GearSlot::Weapon
                    && gp
                        .ranked_stats
                        .iter()
                        .any(|s| resolve_trade2_stat_id(s).is_some())
                {
                    let plan = build_trade2_slot_search(gp, bk, &status, &settings);
                    assert!(
                        !plan.url.is_empty() && !plan.mapped_stats.is_empty(),
                        "Trade2 stat resolution must remain intact for {} ({})",
                        pack.id,
                        bk.id
                    );
                    verified_trade2_weapons += 1;
                }
            }
        }
    }
    assert!(
        verified_trade2_weapons >= 20,
        "expected >= 20 Trade2-mapped weapon brackets across bundled packs, got {verified_trade2_weapons}"
    );
    assert_eq!(
        resolve_trade2_stat_id("#% increased Physical Damage (local)"),
        Some("explicit.stat_1509134228")
    );
    assert_eq!(
        resolve_trade2_stat_id("Adds # to # Cold Damage (local)"),
        Some("explicit.stat_1037193709")
    );
    assert_eq!(
        resolve_trade2_stat_id("# to Level of all Projectile Skills"),
        Some("explicit.stat_1202301673")
    );
}

#[test]
fn f1_two_deploy_preserves_original_user_bak_and_skips_identical_redeploy() {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().join("data");
    let poe2_dir = dir.path().join("poe2_user");
    fs::create_dir_all(&poe2_dir).unwrap();

    let filename = NeverSinkStrictness::SemiStrict.filename();
    let target = poe2_dir.join(filename);
    let user_custom_original = b"# User custom hand-tuned PoE 2 filter\nShow\n  BaseType \"Orb\"\n";
    fs::write(&target, user_custom_original).unwrap();

    // Deploy #1 (v1.0.3a) over user's custom .filter -> creates .bak containing user's original!
    let t1 = MockNeverSinkTransport::new(|url, _etag, _json, _max| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            Ok(HttpGetOutcome::Ok {
                bytes: br#"{"tag_name":"1.0.3a","draft":false,"prerelease":false}"#.to_vec(),
                etag: Some("\"rel-1\"".to_string()),
            })
        } else {
            Ok(HttpGetOutcome::Ok {
                bytes: SAMPLE_NEVERSINK_FILTER_103A.as_bytes().to_vec(),
                etag: Some("\"filt-1\"".to_string()),
            })
        }
    });
    let r1 =
        deploy_neversink_filter_with(NeverSinkStrictness::SemiStrict, &data_dir, &poe2_dir, &t1)
            .expect("deploy #1");
    let bak_path = r1.backup_path.expect("deploy #1 must create .bak");
    assert_eq!(fs::read(&bak_path).unwrap(), user_custom_original);
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        SAMPLE_NEVERSINK_FILTER_103A
    );

    // Deploy #2 (v1.0.4 updated bytes) -> updates target AND preserves user's original .bak untouched!
    let updated_semi_strict = SAMPLE_NEVERSINK_FILTER_103A.replace("1.0.3a", "1.0.4");
    let updated_clone = updated_semi_strict.clone();
    let t2 = MockNeverSinkTransport::new(move |url, _etag, _json, _max| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            Ok(HttpGetOutcome::Ok {
                bytes: br#"{"tag_name":"1.0.4","draft":false,"prerelease":false}"#.to_vec(),
                etag: Some("\"rel-2\"".to_string()),
            })
        } else {
            Ok(HttpGetOutcome::Ok {
                bytes: updated_clone.as_bytes().to_vec(),
                etag: Some("\"filt-2\"".to_string()),
            })
        }
    });
    let r2 =
        deploy_neversink_filter_with(NeverSinkStrictness::SemiStrict, &data_dir, &poe2_dir, &t2)
            .expect("deploy #2");
    assert_eq!(r2.backup_path.as_deref(), Some(bak_path.as_path()));
    assert_eq!(fs::read_to_string(&target).unwrap(), updated_semi_strict);
    assert_eq!(
        fs::read(&bak_path).unwrap(),
        user_custom_original,
        "F1: second deploy MUST NEVER overwrite user's original .bak"
    );

    // Deploy #3 (byte-identical content) -> skips rewriting completely!
    let before_mtime = fs::metadata(&target).unwrap().modified().unwrap();
    let skipped =
        atomic_write_with_backup(&target, updated_semi_strict.as_bytes()).expect("identical skip");
    assert!(
        skipped.is_none(),
        "F1: byte-identical write must skip and return Ok(None)"
    );
    let after_mtime = fs::metadata(&target).unwrap().modified().unwrap();
    assert_eq!(before_mtime, after_mtime);
    assert_eq!(fs::read(&bak_path).unwrap(), user_custom_original);
}

#[test]
fn f2_deploy_directory_rejects_trailing_dot_space_and_junction_to_online_filters() {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().join("data");

    // 1. Windows trailing dot / trailing space OnlineFilters variants MUST be rejected!
    for sneaky in [
        dir.path().join("OnlineFilters."),
        dir.path().join("OnlineFilters ."),
        dir.path().join("OnlineFilters..").join("sub"),
        dir.path().join("onlinefilters "),
    ] {
        assert!(
            matches!(
                validate_deploy_directory(&sneaky),
                Err(NeverSinkError::OnlineFiltersForbidden(_))
            ),
            "F2: must reject trailing-dot/space variant: {}",
            sneaky.display()
        );
    }

    // 2. Directory junction / symlink pointing into OnlineFilters MUST be rejected via canonicalize!
    let real_online = dir.path().join("OnlineFilters");
    fs::create_dir_all(&real_online).unwrap();
    let alias_link = dir.path().join("SafeLookingFilters");

    #[cfg(windows)]
    let link_created = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &alias_link.display().to_string(),
            &real_online.display().to_string(),
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    #[cfg(unix)]
    let link_created = std::os::unix::fs::symlink(&real_online, &alias_link).is_ok();

    assert!(
        link_created,
        "test must create junction/symlink to OnlineFilters"
    );

    let t_never_called = MockNeverSinkTransport::new(|_url, _etag, _json, _max| {
        panic!("transport must not be called for junction resolving into OnlineFilters")
    });
    let err = deploy_neversink_filter_with(
        NeverSinkStrictness::SemiStrict,
        &data_dir,
        &alias_link,
        &t_never_called,
    )
    .unwrap_err();
    assert!(
        matches!(err, NeverSinkError::OnlineFiltersForbidden(_)),
        "F2: junction/symlink pointing to OnlineFilters must be rejected, got: {err:?}"
    );
    assert!(
        fs::read_dir(&real_online).unwrap().next().is_none(),
        "no filter file may be written through an OnlineFilters junction"
    );
}

#[test]
fn f3_unknown_party_character_levelup_emits_suggest_switch_without_mutating_state() {
    let mut session = CompanionSession::new();
    session.apply(SessionEvent::SelectBuild {
        build_id: "ice_shot_deadeye".to_string(),
    });
    // Bind active Deadeye build to local character "RangerMain" at Lv 35 in Act 3.
    let _ = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "RangerMain".to_string(),
        class_name: "Deadeye".to_string(),
        level: 35,
    }));
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 35,
        zone_id: "G3_1".to_string(),
        seed: 10,
    }));
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye")
    );
    let progress_before = session.build_progress.clone();

    // An unknown / party member ("PartyShadow", class Assassin) levels up while
    // `eclipse_blade_assassin` is an unbound sibling build.
    let fx = session.apply(SessionEvent::Log(LogEvent::LevelUp {
        character_name: "PartyShadow".to_string(),
        class_name: "Assassin".to_string(),
        level: 34,
    }));

    // May still emit SuggestBuildSwitch...
    assert!(fx.iter().any(|e| matches!(
        e,
        SessionEffect::SuggestBuildSwitch {
            suggested_build_id,
            character_name,
            ..
        } if suggested_build_id == "eclipse_blade_assassin" && character_name == "PartyShadow"
    )));
    // ...but MUST NOT mutate last_local_log_build_id, build_progress, or PersistSnapshot!
    assert!(
        !fx.contains(&SessionEffect::PersistSnapshot),
        "F3: unaccepted unknown-character SuggestBuildSwitch must not mutate persisted state"
    );
    assert_eq!(
        session.last_local_log_build_id.as_deref(),
        Some("ice_shot_deadeye"),
        "F3: last_local_log_build_id must remain on active bound build"
    );
    assert_eq!(
        session.build_progress, progress_before,
        "F3: sibling build_progress must remain completely untouched"
    );

    // Subsequent zone transition MUST STILL route to active bound Deadeye build (zone_follows_active_build intact)!
    let _ = session.apply(SessionEvent::Log(LogEvent::AreaGenerated {
        area_level: 36,
        zone_id: "G3_2".to_string(),
        seed: 11,
    }));
    assert_eq!(session.local_status.zone_id.as_deref(), Some("G3_2"));
    assert!(
        !session
            .build_progress
            .contains_key("eclipse_blade_assassin"),
        "F3: sibling build must not receive active player's zone transitions"
    );
}

#[test]
fn f4_legacy_v010_v023_bonus_claims_migrate_losslessly_into_bonuses_by_build() {
    let mut base = CompanionSession::new();
    base.active_build_id = "ice_shot_deadeye".to_string();
    let mut val = serde_json::to_value(&base).expect("serialize");
    let obj = val.as_object_mut().unwrap();
    // Simulate a v0.1.0-v0.2.3 state.json with legacy `bonus_claims` and NO `bonuses_by_build`.
    obj.remove("bonuses_by_build");
    obj.remove("bonuses_migrated_v024");
    obj.insert(
        "bonus_claims".to_string(),
        serde_json::json!({
            "b1:david": { "claimed": true, "updated_at_ms": 100, "seq": 1, "writer_id": "david" },
            "b2:david": { "claimed": true, "updated_at_ms": 101, "seq": 2, "writer_id": "david" },
            "b3:david": { "claimed": false, "updated_at_ms": 102, "seq": 3, "writer_id": "david" },
            "b5:dj": { "claimed": true, "updated_at_ms": 103, "seq": 4, "writer_id": "dj" },
            "b8:p2": { "claimed": true, "updated_at_ms": 104, "seq": 5, "writer_id": "p2" }
        }),
    );

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join(STATE_FILENAME),
        serde_json::to_vec_pretty(&val).unwrap(),
    )
    .unwrap();

    let (loaded, changed) = load_session_with_migration_flag(dir.path())
        .expect("load legacy v0.2.3 state.json")
        .expect("session");
    assert!(
        changed,
        "F4: migrating legacy bonus_claims must flag persistence"
    );
    assert_eq!(loaded.schema_version, STATE_SCHEMA_VERSION);
    assert!(loaded.bonuses_migrated_v024);
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b1"));
    assert!(loaded.is_build_bonus_claimed("ice_shot_deadeye", "b2"));
    assert!(!loaded.is_build_bonus_claimed("ice_shot_deadeye", "b3"));
    assert!(loaded.is_build_bonus_claimed("minion_army_spirit_walker", "b5"));
    assert!(loaded.is_build_bonus_claimed("minion_army_spirit_walker", "b8"));

    // Re-saving produces clean v0.4.0 JSON with no legacy `bonus_claims` key written back.
    save_session_atomic(dir.path(), &loaded).expect("save");
    let raw_saved = fs::read_to_string(dir.path().join(STATE_FILENAME)).unwrap();
    assert!(
        !raw_saved.contains("\"bonus_claims\""),
        "F4: legacy bonus_claims shim must be read-only and never re-serialized"
    );
}

#[test]
fn f5_tampered_cached_filter_fails_sha256_check_and_triggers_fresh_download() {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().join("data");
    let poe2_dir = dir.path().join("poe2_user");

    // 1. Seed verified cache via initial online deploy.
    let t1 = MockNeverSinkTransport::new(|url, _etag, _json, _max| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            Ok(HttpGetOutcome::Ok {
                bytes: br#"{"tag_name":"1.0.3a","draft":false,"prerelease":false}"#.to_vec(),
                etag: Some("\"rel-1\"".to_string()),
            })
        } else {
            Ok(HttpGetOutcome::Ok {
                bytes: SAMPLE_NEVERSINK_FILTER_103A.as_bytes().to_vec(),
                etag: Some("\"filt-1\"".to_string()),
            })
        }
    });
    let r1 =
        deploy_neversink_filter_with(NeverSinkStrictness::SemiStrict, &data_dir, &poe2_dir, &t1)
            .expect("initial deploy");

    // 2. Tamper with the cached .filter file while keeping valid NeverSink + VERSION: headers
    //    so only the SHA-256 verification against CachedPresetEntry.sha256_hex catches it!
    let cache_file = data_dir
        .join(NEVERSINK_CACHE_DIRNAME)
        .join(NeverSinkStrictness::SemiStrict.filename());
    let tampered = format!("{SAMPLE_NEVERSINK_FILTER_103A}\n# TAMPERED CACHE LINE\n");
    fs::write(&cache_file, &tampered).unwrap();

    // 3. Next deploy MUST NOT send filter If-None-Match from the tampered entry and MUST fetch fresh!
    let t2 = MockNeverSinkTransport::new(|url, etag, _json, _max| {
        if url == NEVERSINK_LATEST_RELEASE_API_URL {
            Ok(HttpGetOutcome::NotModified)
        } else {
            assert!(
                etag.is_none(),
                "F5: tampered cache must be discarded so conditional filter ETag is not sent"
            );
            Ok(HttpGetOutcome::Ok {
                bytes: SAMPLE_NEVERSINK_FILTER_103A.as_bytes().to_vec(),
                etag: Some("\"filt-fresh\"".to_string()),
            })
        }
    });
    let r2 =
        deploy_neversink_filter_with(NeverSinkStrictness::SemiStrict, &data_dir, &poe2_dir, &t2)
            .expect("fresh re-fetch after cache tamper");
    assert!(!r2.reused_cache_via_etag);
    assert!(!r2.from_offline_cache);
    assert_eq!(r2.sha256_hex, r1.sha256_hex);
    assert_eq!(
        fs::read_to_string(&cache_file).unwrap(),
        SAMPLE_NEVERSINK_FILTER_103A,
        "F5: fresh download must repair the tampered cache file"
    );
}

#[test]
fn f6_read_bounded_stream_cap_and_redirect_allowlist_security() {
    let deadline = Instant::now() + Duration::from_secs(10);

    // 1. Exact 2 MiB passes cleanly.
    let exact = vec![b'A'; NEVERSINK_MAX_FILTER_BYTES];
    let read_ok = read_bounded_stream(io::Cursor::new(exact), NEVERSINK_MAX_FILTER_BYTES, deadline)
        .expect("exact 2 MiB must pass");
    assert_eq!(read_ok.len(), NEVERSINK_MAX_FILTER_BYTES);

    // 2. 2 MiB + 1 byte is rejected with PayloadTooLarge.
    let over = vec![b'B'; NEVERSINK_MAX_FILTER_BYTES + 1];
    assert!(matches!(
        read_bounded_stream(io::Cursor::new(over), NEVERSINK_MAX_FILTER_BYTES, deadline),
        Err(NeverSinkError::PayloadTooLarge {
            max_bytes: NEVERSINK_MAX_FILTER_BYTES
        })
    ));

    // 3. Endless stream terminates cleanly with PayloadTooLarge without OOM.
    assert!(matches!(
        read_bounded_stream(io::repeat(b'C'), NEVERSINK_MAX_FILTER_BYTES, deadline),
        Err(NeverSinkError::PayloadTooLarge {
            max_bytes: NEVERSINK_MAX_FILTER_BYTES
        })
    ));

    // 4. Redirect allowlist resolution: approved hosts + safe relative path pass;
    //    downgrades, untrusted external hosts, protocol-relative escapes, userinfo,
    //    custom ports, and IP literals are strictly rejected.
    let base = validate_neversink_url(NEVERSINK_LATEST_RELEASE_API_URL).unwrap();
    let ok_abs = resolve_neversink_redirect(
        &base,
        "https://raw.githubusercontent.com/NeverSinkDev/NeverSink-Filter-for-PoE2/1.0.3a/test.filter",
    )
    .expect("approved raw host redirect");
    assert_eq!(ok_abs.host_str(), Some("raw.githubusercontent.com"));

    let ok_rel = resolve_neversink_redirect(
        &base,
        "/repos/NeverSinkDev/NeverSink-Filter-for-PoE2/releases/123",
    )
    .expect("same-host relative redirect");
    assert_eq!(ok_rel.host_str(), Some("api.github.com"));

    for bad_loc in [
        "",
        "http://raw.githubusercontent.com/NeverSinkDev/NeverSink-Filter-for-PoE2/1.0.3a/test.filter",
        "https://evil.example.com/filter.filter",
        "//evil.example.com/filter.filter",
        "https://user:pass@raw.githubusercontent.com/filter.filter",
        "https://raw.githubusercontent.com:8443/filter.filter",
        "https://127.0.0.1/filter.filter",
        "https://api.github.com/bad\r\nheader",
    ] {
        assert!(
            matches!(
                resolve_neversink_redirect(&base, bad_loc),
                Err(NeverSinkError::InvalidUrl(_))
            ),
            "F6: redirect Location must be rejected: {bad_loc:?}"
        );
    }
}

#[test]
fn f8_record_neversink_deployed_clears_prior_filter_reloaded_until_new_log_event() {
    let mut session = CompanionSession::new();
    // Simulate a prior [Item Filter] reload event in Client.txt.
    session.apply(SessionEvent::Log(LogEvent::FilterReloaded {
        filter_name: NeverSinkStrictness::SemiStrict.filename().to_string(),
        succeeded: true,
        is_online: false,
    }));
    assert!(session.local_status.filter_last_reloaded.is_some());

    // Deploying a new filter MUST clear prior `filter_last_reloaded` until a subsequent reload log arrives!
    let info = DeployedFilterInfo {
        strictness: NeverSinkStrictness::SemiStrict,
        tag: "1.0.4".to_string(),
        filter_version: "1.0.4".to_string(),
        filename: NeverSinkStrictness::SemiStrict.filename().to_string(),
        sha256_hex: "a".repeat(64),
        deployed_at_ms: 2_000,
        from_offline_cache: false,
    };
    let fx = session.apply(SessionEvent::RecordNeverSinkDeployed(info));
    assert_eq!(fx, vec![SessionEffect::PersistSnapshot]);
    assert!(
        session.local_status.filter_last_reloaded.is_none(),
        "F8: RecordNeverSinkDeployed must clear stale filter_last_reloaded"
    );

    // Subsequent Client.txt [Item Filter] event restores reload confirmation.
    session.apply(SessionEvent::Log(LogEvent::FilterReloaded {
        filter_name: NeverSinkStrictness::SemiStrict.filename().to_string(),
        succeeded: true,
        is_online: false,
    }));
    assert!(session.local_status.filter_last_reloaded.is_some());
}

#[test]
fn f10_validate_filter_filename_rejects_colons_control_chars_and_windows_device_names() {
    for bad in [
        "C:evil.filter",
        "stream:ads.filter",
        "bad\x01name.filter",
        "bad\nname.filter",
        "bad\x7fname.filter",
        "CON.filter",
        "con.filter",
        "PRN.filter",
        "AUX.extra.filter",
        "nul.filter",
        "COM1.filter",
        "com9.filter",
        "LPT1.filter",
        "LPT9.filter",
        "CON .filter",
        ".filter",
    ] {
        assert!(
            matches!(
                validate_filter_filename(bad),
                Err(NeverSinkError::UnsafeFilename(_))
            ),
            "F10: must reject unsafe filename: {bad:?}"
        );
    }
    assert!(validate_filter_filename("NeverSink's filter 2 - 2-SEMI-STRICT.filter").is_ok());
}
