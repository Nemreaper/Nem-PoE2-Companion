//! Behavior-first integration tests for `nem-poe2-lan` covering both
//! `InMemoryLanTransport` and real `127.0.0.1:0` loopback `LanNode` actors.
//!
//! Zero host directories or fixed ports are ever touched (`tempfile::TempDir`
//! + `127.0.0.1:0` + injected `discovery_target` everywhere).

use std::fs;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nem_poe2_core::{BonusSyncDelta, PlayerSlot, PlayerStatus};
use nem_poe2_filter::{
    FilterBundle, FilterMode, FilterProfile, SoundAttachment, SoundMode,
    compile_with_builtin_baseline, sha256_hex,
};
use nem_poe2_lan::protocol::{DiscoveryOffer, DiscoveryProbe};
use nem_poe2_lan::{
    DISCOVERY_MAGIC, InMemoryLanTransport, LanCommand, LanConfig, LanEvent, LanHandle, LanNode,
    LanTransport, MAX_FILTER_BUNDLE_BYTES, RealLanTransport,
};
use tempfile::TempDir;

fn noop_wake() -> Box<dyn Fn() + Send + Sync> {
    Box::new(|| {})
}

fn counting_wake() -> (Arc<AtomicUsize>, Box<dyn Fn() + Send + Sync>) {
    let count = Arc::new(AtomicUsize::new(0));
    let cloned = Arc::clone(&count);
    (
        count,
        Box::new(move || {
            cloned.fetch_add(1, Ordering::Relaxed);
        }),
    )
}

fn wait_for_event<F>(handle: &LanHandle, timeout: Duration, mut pred: F) -> LanEvent
where
    F: FnMut(&LanEvent) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        while let Some(evt) = handle.try_recv() {
            if pred(&evt) {
                return evt;
            }
            seen.push(evt);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for expected LanEvent; observed: {seen:?}");
}

fn make_valid_coop_bundle(with_wav: bool) -> FilterBundle {
    let mut profile = FilterProfile::default_coop();
    if with_wav {
        profile.sound_mode = SoundMode::ChimesPlusWav;
        profile.sound_attachments = vec![SoundAttachment::new(
            "nem_coop_slot1_dagger.wav",
            b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec(),
        )];
    }
    compile_with_builtin_baseline(&profile)
        .expect("valid coop filter")
        .into_bundle()
}

fn make_valid_solo_bundle() -> FilterBundle {
    let profile = FilterProfile {
        mode: FilterMode::Solo,
        ..FilterProfile::default_solo()
    };
    compile_with_builtin_baseline(&profile)
        .expect("valid solo filter")
        .into_bundle()
}

fn sample_bonus_delta(
    bonus_id: &str,
    slot: PlayerSlot,
    claimed: bool,
    updated_at_ms: u64,
    seq: u64,
) -> BonusSyncDelta {
    BonusSyncDelta {
        bonus_id: bonus_id.to_owned(),
        player_slot: slot,
        claimed,
        updated_at_ms,
        seq,
        writer_id: slot.as_writer_id().to_owned(),
    }
}

#[test]
fn in_memory_transport_covers_discovery_auth_lockout_lww_and_filter_rejections() {
    let host_dir = TempDir::new().expect("host tempdir");
    let joiner_dir = TempDir::new().expect("joiner tempdir");
    let pin = "4829";
    let lockout = Duration::from_secs(30);
    let mut transport = InMemoryLanTransport::new(
        "Player1 PC",
        47222,
        pin,
        host_dir.path().to_path_buf(),
        joiner_dir.path().to_path_buf(),
        5,
        lockout,
    );

    // 1. Discovery omits PIN.
    let probe = DiscoveryProbe::new("abcdef1234567890".to_owned());
    let offer = transport.probe_discovery(&probe).expect("discovery offer");
    let offer_json = serde_json::to_string(&offer).expect("serialize offer");
    assert_eq!(offer.host_name, "Player1 PC");
    assert_eq!(offer.tcp_port, 47222);
    assert!(
        !offer_json.contains(pin) && !offer_json.to_ascii_lowercase().contains("\"pin\""),
        "discovery offer must never leak PIN: {offer_json}"
    );

    // 2. 5 bad attempts -> 401; 6th attempt -> 429; after lockout -> 200.
    let ip = InMemoryLanTransport::default_peer_ip();
    let t0 = Instant::now();
    for _ in 0..5 {
        let err = transport
            .authenticate(ip, Some("Bearer 0000"), t0)
            .expect_err("wrong PIN must fail");
        assert_eq!(err.0, 401);
    }
    let locked = transport
        .authenticate(ip, Some("Bearer 4829"), t0 + Duration::from_secs(1))
        .expect_err("6th attempt during lockout must be 429");
    assert_eq!(locked.0, 429);
    transport
        .authenticate(ip, Some("Bearer 4829"), t0 + lockout)
        .expect("valid PIN after lockout expiry must succeed");

    // 3. Status + offline LWW bonus convergence on reconnect.
    let mut host_status = PlayerStatus::new(PlayerSlot::David);
    host_status.level = 18;
    host_status.friendly_zone = Some("Freythorn".to_owned());
    transport.send_status(true, host_status.clone());
    assert_eq!(transport.joiner_remote_status, Some(host_status));

    transport.disconnect();
    transport.send_bonus_delta(
        true,
        sample_bonus_delta("b1", PlayerSlot::David, true, 100, 1),
    );
    transport.send_bonus_delta(
        false,
        sample_bonus_delta("b2", PlayerSlot::Dj, true, 200, 1),
    );
    transport
        .reconnect(
            ip,
            Some("Bearer 4829"),
            t0 + lockout + Duration::from_secs(1),
        )
        .expect("reconnect");
    assert_eq!(
        transport.host_bonuses.snapshot(),
        transport.joiner_bonuses.snapshot()
    );
    assert_eq!(transport.host_bonuses.snapshot().len(), 2);

    // 4. Valid Host -> Joiner and Joiner -> Host filter transfer.
    let coop_bundle = make_valid_coop_bundle(true);
    let ack_hj = transport.transfer_filter_bundle(true, &coop_bundle);
    assert!(ack_hj.accepted, "Host -> Joiner ack: {ack_hj:?}");
    assert!(joiner_dir.path().join(&coop_bundle.filename).is_file());

    let solo_bundle = make_valid_solo_bundle();
    let ack_jh = transport.transfer_filter_bundle(false, &solo_bundle);
    assert!(ack_jh.accepted, "Joiner -> Host ack: {ack_jh:?}");
    assert!(host_dir.path().join(&solo_bundle.filename).is_file());

    // 5. All 5 explicit rejections (01-Spec.md:165).
    // (a) > 8 MiB
    let mut huge = coop_bundle.clone();
    huge.attachments = vec![SoundAttachment::new(
        "nem_huge.wav",
        vec![0u8; MAX_FILTER_BUNDLE_BYTES + 64],
    )];
    let ack_huge = transport.transfer_filter_bundle(false, &huge);
    assert!(!ack_huge.accepted);

    // (b) Tampered SHA-256
    let mut tampered = coop_bundle.clone();
    tampered.content.push_str("\n# tampered\n");
    let ack_tampered = transport.transfer_filter_bundle(false, &tampered);
    assert!(!ack_tampered.accepted);

    // (c) Import outside fence
    let mut with_import = coop_bundle.clone();
    with_import.content.push_str("\nImport \"evil.filter\"\n");
    with_import.sha256_hex = sha256_hex(with_import.content.as_bytes());
    let ack_import = transport.transfer_filter_bundle(false, &with_import);
    assert!(!ack_import.accepted);

    // (d) Non-Nem-* filename
    let mut bad_name = coop_bundle.clone();
    bad_name.filename = "CustomUser.filter".to_owned();
    let ack_name = transport.transfer_filter_bundle(false, &bad_name);
    assert!(!ack_name.accepted);

    // (e) Unmanaged existing target .filter file
    let unmanaged_path = host_dir.path().join(&coop_bundle.filename);
    fs::write(&unmanaged_path, "Show\n    Class \"Currency\"\n").expect("write unmanaged");
    let ack_unmanaged = transport.transfer_filter_bundle(false, &coop_bundle);
    assert!(!ack_unmanaged.accepted);
    assert_eq!(
        fs::read_to_string(&unmanaged_path).expect("read unmanaged"),
        "Show\n    Class \"Currency\"\n"
    );
}

#[test]
fn loopback_joiner_ephemeral_udp_probe_omits_pin_and_manual_ip_fallback_works() {
    let host_dir = TempDir::new().expect("host dir");
    let joiner_dir = TempDir::new().expect("joiner dir");

    let host_cfg = LanConfig::loopback_for_tests("Player1 PC", host_dir.path().to_path_buf());
    let (host_wakes, wake_fn) = counting_wake();
    let host = RealLanTransport::spawn(host_cfg, wake_fn).expect("spawn host");

    host.send(LanCommand::StartHost {
        pin: Some("7391".to_owned()),
    })
    .expect("start host");

    let (tcp_addr, udp_addr, pin) = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted {
            tcp_addr,
            udp_addr,
            pin,
        } => (tcp_addr, udp_addr, pin),
        other => unreachable!("{other:?}"),
    };
    assert_eq!(pin, "7391");
    assert!(host_wakes.load(Ordering::Relaxed) >= 1);

    // 1a. Raw ephemeral 0.0.0.0:0 UDP probe verifies unicast reply wire JSON omits PIN.
    let probe_sock = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))
        .expect("ephemeral probe socket");
    probe_sock
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");
    let probe = DiscoveryProbe::new("deadbeef00112233".to_owned());
    let probe_bytes = serde_json::to_vec(&probe).expect("serialize probe");
    probe_sock
        .send_to(&probe_bytes, udp_addr)
        .expect("send probe");

    let mut reply_buf = [0u8; 2048];
    let (len, _from) = probe_sock
        .recv_from(&mut reply_buf)
        .expect("receive unicast offer");
    let raw_reply = std::str::from_utf8(&reply_buf[..len]).expect("UTF-8 offer");
    assert!(
        !raw_reply.contains(&pin) && !raw_reply.to_ascii_lowercase().contains("\"pin\""),
        "UDP unicast reply MUST NEVER include PIN: {raw_reply}"
    );
    let offer: DiscoveryOffer = serde_json::from_str(raw_reply).expect("parse DiscoveryOffer");
    assert_eq!(offer.magic, DISCOVERY_MAGIC);
    assert_eq!(offer.nonce, "deadbeef00112233");
    assert_eq!(offer.host_name, "Player1 PC");
    assert_eq!(offer.tcp_port, tcp_addr.port());
    drop(probe_sock);

    // 1b. Joiner actor DiscoverHosts over injected loopback discovery_target.
    let mut joiner_cfg =
        LanConfig::loopback_for_tests("Partner Laptop", joiner_dir.path().to_path_buf());
    joiner_cfg.discovery_target = udp_addr;
    let joiner = LanNode::spawn(joiner_cfg, noop_wake()).expect("spawn joiner");

    joiner
        .send(LanCommand::DiscoverHosts {
            target_override: None,
        })
        .expect("discover");
    let discovered = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostDiscovered { .. })
    });
    match discovered {
        LanEvent::HostDiscovered {
            name,
            tcp_addr: found_tcp,
            ..
        } => {
            assert_eq!(name, "Player1 PC");
            assert_eq!(found_tcp.port(), tcp_addr.port());
        }
        other => panic!("unexpected event: {other:?}"),
    }
    let _ = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::DiscoveryFinished { found: 1 })
    });

    // 1c. Manual IP:port fallback with a fresh Joiner that never runs discovery.
    let manual_dir = TempDir::new().expect("manual dir");
    let manual_cfg =
        LanConfig::loopback_for_tests("Partner Manual", manual_dir.path().to_path_buf());
    let manual_joiner = LanNode::spawn(manual_cfg, noop_wake()).expect("spawn manual joiner");
    manual_joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin: pin.clone(),
        })
        .expect("manual join");
    let _ = wait_for_event(&manual_joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });
    let _ = wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });

    manual_joiner.shutdown();
    joiner.shutdown();
    host.shutdown();
}

#[test]
fn loopback_two_peer_status_bonus_sync_and_reconnect_lww_convergence() {
    let host_dir = TempDir::new().expect("host dir");
    let joiner_dir = TempDir::new().expect("joiner dir");

    let host = LanNode::spawn(
        LanConfig::loopback_for_tests("Player1", host_dir.path().to_path_buf()),
        noop_wake(),
    )
    .expect("spawn host");
    let joiner = LanNode::spawn(
        LanConfig::loopback_for_tests("Partner", joiner_dir.path().to_path_buf()),
        noop_wake(),
    )
    .expect("spawn joiner");

    host.send(LanCommand::StartHost { pin: None })
        .expect("start host");
    let (tcp_addr, pin) = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted { tcp_addr, pin, .. } => (tcp_addr, pin),
        other => unreachable!("{other:?}"),
    };

    joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin: pin.clone(),
        })
        .expect("join host");
    let _ = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });
    let _ = wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });

    // Live status exchange.
    let mut p1_status = PlayerStatus::new(PlayerSlot::David);
    p1_status.level = 14;
    p1_status.friendly_zone = Some("Clearfell".to_owned());
    host.send(LanCommand::UpdateLocalStatus(p1_status.clone()))
        .expect("host status");
    let recv_status = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::RemoteStatus(_))
    });
    assert_eq!(recv_status, LanEvent::RemoteStatus(p1_status));

    // Live incremental bonus delta exchange.
    let b1_p1 = sample_bonus_delta("b1", PlayerSlot::David, true, 1000, 1);
    host.send(LanCommand::BroadcastBonusDelta(b1_p1.clone()))
        .expect("broadcast b1");
    let recv_delta = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::RemoteBonusDelta(_))
    });
    assert_eq!(recv_delta, LanEvent::RemoteBonusDelta(b1_p1));

    // Disconnect Joiner, make concurrent offline bonus edits on both sides, then reconnect.
    joiner.send(LanCommand::Disconnect).expect("disconnect");
    let _ = wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerDisconnected { .. })
    });

    let offline_host_delta = sample_bonus_delta("b2", PlayerSlot::David, true, 2000, 1);
    let offline_joiner_delta = sample_bonus_delta("b3", PlayerSlot::Dj, true, 2500, 1);
    host.send(LanCommand::BroadcastBonusDelta(offline_host_delta.clone()))
        .expect("offline host delta");
    joiner
        .send(LanCommand::BroadcastBonusDelta(
            offline_joiner_delta.clone(),
        ))
        .expect("offline joiner delta");

    // Reconnect: full LWW snapshots exchange automatically in both directions.
    joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin,
        })
        .expect("reconnect");
    let _ = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });

    let joiner_snap = wait_for_event(
        &joiner,
        Duration::from_secs(3),
        |e| matches!(e, LanEvent::RemoteBonusSnapshot(deltas) if deltas.contains(&offline_host_delta)),
    );
    assert!(matches!(joiner_snap, LanEvent::RemoteBonusSnapshot(_)));

    let host_snap = wait_for_event(
        &host,
        Duration::from_secs(3),
        |e| matches!(e, LanEvent::RemoteBonusSnapshot(deltas) if deltas.contains(&offline_joiner_delta)),
    );
    assert!(matches!(host_snap, LanEvent::RemoteBonusSnapshot(_)));

    joiner.shutdown();
    host.shutdown();
}

#[test]
fn loopback_pin_mismatch_five_attempt_lockout_and_expiry_recovery() {
    let host_dir = TempDir::new().expect("host dir");
    let joiner_dir = TempDir::new().expect("joiner dir");

    let mut host_cfg = LanConfig::loopback_for_tests("Player1", host_dir.path().to_path_buf());
    host_cfg.lockout_max_attempts = 5;
    host_cfg.lockout_duration = Duration::from_millis(250);

    let host = LanNode::spawn(host_cfg, noop_wake()).expect("spawn host");
    let joiner = LanNode::spawn(
        LanConfig::loopback_for_tests("Partner", joiner_dir.path().to_path_buf()),
        noop_wake(),
    )
    .expect("spawn joiner");

    host.send(LanCommand::StartHost {
        pin: Some("5924".to_owned()),
    })
    .expect("start host");
    let tcp_addr = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted { tcp_addr, .. } => tcp_addr,
        other => unreachable!("{other:?}"),
    };

    // 5 failed attempts -> each rejected with HTTP 401.
    for attempt in 1..=5 {
        joiner
            .send(LanCommand::JoinHost {
                addr: tcp_addr,
                pin: "0000".to_owned(),
            })
            .expect("join wrong pin");
        let evt = wait_for_event(&joiner, Duration::from_secs(3), |e| {
            matches!(e, LanEvent::AuthRejected { .. })
        });
        match evt {
            LanEvent::AuthRejected { status, .. } => {
                assert_eq!(status, 401, "attempt {attempt} expected 401");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    // 6th attempt even with the CORRECT PIN during lockout -> HTTP 429.
    joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin: "5924".to_owned(),
        })
        .expect("join while locked out");
    let locked_evt = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::AuthRejected { .. })
    });
    match locked_evt {
        LanEvent::AuthRejected {
            status,
            retry_after_secs,
            ..
        } => {
            assert_eq!(status, 429);
            assert!(retry_after_secs.is_some());
        }
        other => panic!("unexpected: {other:?}"),
    }

    // Wait past the injected 250ms lockout -> valid PIN succeeds.
    std::thread::sleep(Duration::from_millis(320));
    joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin: "5924".to_owned(),
        })
        .expect("join after lockout expiry");
    let _ = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });

    joiner.shutdown();
    host.shutdown();
}

#[test]
fn loopback_bidirectional_filter_transfer_and_all_five_rejections() {
    let host_dir = TempDir::new().expect("host dir");
    let joiner_dir = TempDir::new().expect("joiner dir");

    let host = LanNode::spawn(
        LanConfig::loopback_for_tests("Player1", host_dir.path().to_path_buf()),
        noop_wake(),
    )
    .expect("spawn host");
    let joiner = LanNode::spawn(
        LanConfig::loopback_for_tests("Partner", joiner_dir.path().to_path_buf()),
        noop_wake(),
    )
    .expect("spawn joiner");

    host.send(LanCommand::StartHost {
        pin: Some("8142".to_owned()),
    })
    .expect("start host");
    let tcp_addr = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted { tcp_addr, .. } => tcp_addr,
        other => unreachable!("{other:?}"),
    };

    joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin: "8142".to_owned(),
        })
        .expect("join");
    let _ = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });
    let _ = wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });

    // 1. Host -> Joiner (WS FilterBundleOffer -> Joiner GET /v1/filter-bundle/{id} -> WS FilterSyncAck).
    let coop_bundle = make_valid_coop_bundle(true);
    host.send(LanCommand::PushFilterBundle(coop_bundle.clone()))
        .expect("host offer filter");

    let host_ack = wait_for_event(
        &host,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == coop_bundle.filename),
    );
    match host_ack {
        LanEvent::FilterSyncAck(ack) => {
            assert!(ack.accepted, "expected accepted ack: {ack:?}");
            assert_eq!(ack.filename, coop_bundle.filename);
            assert_eq!(ack.sha256_hex, coop_bundle.sha256_hex);
        }
        other => panic!("unexpected: {other:?}"),
    }
    let _joiner_step1_ack = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == coop_bundle.filename && ack.accepted),
    );
    assert!(joiner_dir.path().join(&coop_bundle.filename).is_file());
    assert!(
        joiner_dir
            .path()
            .join("nem_coop_slot1_dagger.wav")
            .is_file()
    );

    // 2. Joiner -> Host (Joiner POST /v1/filter-bundle -> Host validates & writes -> FilterSyncAck).
    let solo_bundle = make_valid_solo_bundle();
    joiner
        .send(LanCommand::PushFilterBundle(solo_bundle.clone()))
        .expect("joiner push filter");

    let joiner_ack = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == solo_bundle.filename),
    );
    match joiner_ack {
        LanEvent::FilterSyncAck(ack) => {
            assert!(ack.accepted, "expected accepted ack: {ack:?}");
            assert_eq!(ack.filename, solo_bundle.filename);
            assert_eq!(ack.sha256_hex, solo_bundle.sha256_hex);
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(host_dir.path().join(&solo_bundle.filename).is_file());

    // 3. Explicit loopback rejections (01-Spec.md:165) via Joiner -> Host POST /v1/filter-bundle:
    // (a) > 8 MiB bundle rejected.
    let mut huge_bundle = solo_bundle.clone();
    huge_bundle.filename = "Nem-TooBig-NeverSink.filter".to_owned();
    huge_bundle.attachments = vec![SoundAttachment::new(
        "nem_huge.wav",
        vec![0u8; MAX_FILTER_BUNDLE_BYTES + 128],
    )];
    joiner
        .send(LanCommand::PushFilterBundle(huge_bundle.clone()))
        .expect("push huge");
    let ack_huge = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if !ack.accepted),
    );
    assert!(matches!(
        ack_huge,
        LanEvent::FilterSyncAck(ack) if !ack.accepted
    ));
    assert!(!host_dir.path().join(&huge_bundle.filename).exists());

    // (b) Tampered SHA-256 rejected.
    let mut tampered = solo_bundle.clone();
    tampered.filename = "Nem-Tampered-NeverSink.filter".to_owned();
    tampered.content.push_str("\n# tampered\n");
    joiner
        .send(LanCommand::PushFilterBundle(tampered.clone()))
        .expect("push tampered");
    let ack_tampered = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == tampered.filename),
    );
    assert!(matches!(
        ack_tampered,
        LanEvent::FilterSyncAck(ack) if !ack.accepted
    ));
    assert!(!host_dir.path().join(&tampered.filename).exists());

    // (c) Import directive outside fence rejected.
    let mut with_import = solo_bundle.clone();
    with_import.filename = "Nem-Import-NeverSink.filter".to_owned();
    with_import
        .content
        .push_str("\nImport \"malicious.filter\"\n");
    with_import.sha256_hex = sha256_hex(with_import.content.as_bytes());
    joiner
        .send(LanCommand::PushFilterBundle(with_import.clone()))
        .expect("push import");
    let ack_import = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == with_import.filename),
    );
    assert!(matches!(
        ack_import,
        LanEvent::FilterSyncAck(ack) if !ack.accepted
    ));
    assert!(!host_dir.path().join(&with_import.filename).exists());

    // (d) Non-Nem-* filename rejected.
    let mut non_nem = solo_bundle.clone();
    non_nem.filename = "NotOwned.filter".to_owned();
    joiner
        .send(LanCommand::PushFilterBundle(non_nem.clone()))
        .expect("push non-Nem");
    let ack_non_nem = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == non_nem.filename),
    );
    assert!(matches!(
        ack_non_nem,
        LanEvent::FilterSyncAck(ack) if !ack.accepted
    ));
    assert!(!host_dir.path().join(&non_nem.filename).exists());

    // (e) Unmanaged existing target .filter file rejected (Joiner -> Host).
    let unmanaged_host_path = host_dir.path().join(&coop_bundle.filename);
    fs::write(&unmanaged_host_path, "Show\n    Class \"Currency\"\n")
        .expect("write unmanaged host target");
    joiner
        .send(LanCommand::PushFilterBundle(coop_bundle.clone()))
        .expect("push over unmanaged");
    let ack_unmanaged = wait_for_event(
        &joiner,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(ack) if ack.filename == coop_bundle.filename && !ack.accepted),
    );
    assert!(matches!(
        ack_unmanaged,
        LanEvent::FilterSyncAck(ack) if !ack.accepted
    ));
    assert_eq!(
        fs::read_to_string(&unmanaged_host_path).expect("read unmanaged"),
        "Show\n    Class \"Currency\"\n"
    );

    joiner.shutdown();
    host.shutdown();
}

#[test]
fn loopback_immediate_tcp_and_udp_port_release_on_stop_host_and_shutdown() {
    let host_dir = TempDir::new().expect("host dir");
    let host = LanNode::spawn(
        LanConfig::loopback_for_tests("Player1", host_dir.path().to_path_buf()),
        noop_wake(),
    )
    .expect("spawn host");

    // 1. StartHost -> StopHost immediately releases BOTH TCP and UDP ports.
    host.send(LanCommand::StartHost {
        pin: Some("1122".to_owned()),
    })
    .expect("start host 1");
    let (tcp_addr_1, udp_addr_1) = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted {
            tcp_addr, udp_addr, ..
        } => (tcp_addr, udp_addr),
        other => unreachable!("{other:?}"),
    };

    host.send(LanCommand::StopHost).expect("stop host");
    let _ = wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStopped)
    });

    // Both sockets must be immediately re-bindable after HostStopped.
    let rebind_tcp_1 = TcpListener::bind(tcp_addr_1)
        .expect("TCP port must be immediately released after StopHost");
    let rebind_udp_1 =
        UdpSocket::bind(udp_addr_1).expect("UDP port must be immediately released after StopHost");
    drop(rebind_tcp_1);
    drop(rebind_udp_1);

    // 2. StartHost -> shutdown() immediately releases BOTH TCP and UDP ports.
    host.send(LanCommand::StartHost {
        pin: Some("3344".to_owned()),
    })
    .expect("start host 2");
    let (tcp_addr_2, udp_addr_2) = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted {
            tcp_addr, udp_addr, ..
        } => (tcp_addr, udp_addr),
        other => unreachable!("{other:?}"),
    };

    host.shutdown();

    let rebind_tcp_2 = TcpListener::bind(tcp_addr_2)
        .expect("TCP port must be immediately released after shutdown()");
    let rebind_udp_2 = UdpSocket::bind(udp_addr_2)
        .expect("UDP port must be immediately released after shutdown()");
    drop(rebind_tcp_2);
    drop(rebind_udp_2);
}

#[test]
fn loopback_abrupt_drop_and_immediate_reconnect_does_not_emit_spurious_peer_disconnected() {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    let host_dir = TempDir::new().expect("host dir");
    let joiner_dir = TempDir::new().expect("joiner dir");

    let mut host_cfg = LanConfig::loopback_for_tests("Player1", host_dir.path().to_path_buf());
    host_cfg.ping_interval = Duration::from_millis(40);
    host_cfg.pong_timeout = Duration::from_millis(150);

    let host = LanNode::spawn(host_cfg, noop_wake()).expect("spawn host");
    host.send(LanCommand::StartHost {
        pin: Some("6193".to_owned()),
    })
    .expect("start host");

    let tcp_addr = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::HostStarted { .. })
    }) {
        LanEvent::HostStarted { tcp_addr, .. } => tcp_addr,
        other => unreachable!("{other:?}"),
    };

    // 1. Establish a raw WebSocket handshake as "stale peer #1" and then freeze
    //    (never answer pings, never send Close) to simulate an abrupt laptop sleep/drop.
    let mut stale_stream = TcpStream::connect(tcp_addr).expect("connect stale socket");
    stale_stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("read timeout");
    let ws_key = "AAAAAAAAAAAAAAAAAAAAAA==";
    let upgrade_req = format!(
        "GET /v1/ws HTTP/1.1\r\n\
         Host: {tcp_addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {ws_key}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         Authorization: Bearer 6193\r\n\r\n"
    );
    stale_stream
        .write_all(upgrade_req.as_bytes())
        .expect("send upgrade");
    let mut resp_buf = [0u8; 512];
    let n = stale_stream.read(&mut resp_buf).expect("read upgrade resp");
    let resp_str = String::from_utf8_lossy(&resp_buf[..n]);
    assert!(
        resp_str.contains("101"),
        "expected HTTP 101 Switching Protocols, got: {resp_str}"
    );

    let first_peer_addr = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    }) {
        LanEvent::PeerConnected { peer_addr } => peer_addr,
        other => unreachable!("{other:?}"),
    };

    // 2. Immediately reconnect with a real Joiner BEFORE stale_stream closes or times out.
    let mut joiner_cfg = LanConfig::loopback_for_tests("Partner", joiner_dir.path().to_path_buf());
    joiner_cfg.ping_interval = Duration::from_millis(40);
    joiner_cfg.pong_timeout = Duration::from_millis(500);
    let joiner = LanNode::spawn(joiner_cfg, noop_wake()).expect("spawn joiner");
    joiner
        .send(LanCommand::JoinHost {
            addr: tcp_addr,
            pin: "6193".to_owned(),
        })
        .expect("join host");

    let _ = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    });
    let second_peer_addr = match wait_for_event(&host, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::PeerConnected { .. })
    }) {
        LanEvent::PeerConnected { peer_addr } => peer_addr,
        other => unreachable!("{other:?}"),
    };
    assert_ne!(first_peer_addr, second_peer_addr);

    // 3. Wait well past Host's pong_timeout AND drop the stale TCP socket; Host
    //    MUST NOT emit any spurious PeerDisconnected for the superseded socket.
    std::thread::sleep(Duration::from_millis(250));
    drop(stale_stream);
    std::thread::sleep(Duration::from_millis(150));

    let mut host_events = Vec::new();
    while let Some(ev) = host.try_recv() {
        host_events.push(ev);
    }
    assert!(
        !host_events
            .iter()
            .any(|ev| matches!(ev, LanEvent::PeerDisconnected { .. })),
        "superseded socket MUST NOT emit PeerDisconnected for active peer; observed: {host_events:?}"
    );

    // 4. Confirm the active reconnected Joiner is still live and accepts a Host filter push.
    let bundle = make_valid_coop_bundle(false);
    host.send(LanCommand::PushFilterBundle(bundle.clone()))
        .expect("push filter to reconnected joiner");
    let ack = wait_for_event(
        &host,
        Duration::from_secs(5),
        |e| matches!(e, LanEvent::FilterSyncAck(a) if a.filename == bundle.filename),
    );
    assert!(matches!(ack, LanEvent::FilterSyncAck(a) if a.accepted));

    joiner.shutdown();
    host.shutdown();
}

#[test]
fn loopback_joiner_emits_reconnecting_events_and_cancels_cleanly_on_disconnect() {
    let joiner_dir = TempDir::new().expect("joiner dir");

    // Grab an ephemeral unused loopback port by binding and immediately dropping a TcpListener.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind temp listener");
    let closed_addr = listener.local_addr().expect("local addr");
    drop(listener);

    let mut joiner_cfg = LanConfig::loopback_for_tests("Partner", joiner_dir.path().to_path_buf());
    joiner_cfg.reconnect_min = Duration::from_millis(40);
    joiner_cfg.reconnect_max = Duration::from_millis(80);
    let joiner = LanNode::spawn(joiner_cfg, noop_wake()).expect("spawn joiner");

    joiner
        .send(LanCommand::JoinHost {
            addr: closed_addr,
            pin: "1234".to_owned(),
        })
        .expect("start join against closed port");

    let evt = wait_for_event(&joiner, Duration::from_secs(3), |e| {
        matches!(e, LanEvent::Reconnecting { .. })
    });
    match evt {
        LanEvent::Reconnecting {
            host_addr,
            attempt,
            retry_in_ms,
            reason,
        } => {
            assert_eq!(host_addr, closed_addr);
            assert!(attempt >= 1);
            assert!(retry_in_ms >= 40);
            assert!(!reason.is_empty());
        }
        other => unreachable!("{other:?}"),
    }

    // Cancel reconnect loop cleanly via LanCommand::Disconnect.
    joiner.send(LanCommand::Disconnect).expect("cancel join");
    std::thread::sleep(Duration::from_millis(120));
    while joiner.try_recv().is_some() {}
    std::thread::sleep(Duration::from_millis(160));
    assert!(
        joiner.try_recv().is_none(),
        "no further Reconnecting events should arrive after Disconnect/Cancel"
    );

    joiner.shutdown();
}
