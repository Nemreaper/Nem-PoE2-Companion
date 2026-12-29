//! Track R10 offline unit tests for PoE 2 Trade2 Instant Buyout Delta
//! (`PoE2-Trade2-Query-Spec.md`):
//! - All 12 verified Trade2 currencies (including the 5 new currencies:
//!   `exalted_divine`, `aug`, `transmute`, `annul`, `mirror`)
//! - Gold Fee cap (`trade_filters.filters.fee.max`)
//! - Attribute requirement caps (`req_filters.filters.str/dex/int.max`)
//! - Instant Buyout Only (`query.status.option = "securable"`) & lossless `state.json` compat

use nem_poe2_core::{
    EquippedSlot, PlayerStatus, ResistanceKind, TRADE2_SEARCH_URL_PREFIX, Trade2AttrCaps,
    Trade2Currency, Trade2Settings, Trade2Status, build_trade2_equipped_slot_search_with_options,
    build_trade2_slot_search_with_options, build_trade2_unique_search, bundled_build_pack_by_id,
};

#[test]
fn r10_all_12_verified_currencies_serialize_exact_official_options_and_roundtrip() {
    assert_eq!(Trade2Currency::ALL.len(), 12);

    let expected_five: [(Trade2Currency, &str); 5] = [
        (Trade2Currency::ExaltedDivine, "exalted_divine"),
        (Trade2Currency::Aug, "aug"),
        (Trade2Currency::Transmute, "transmute"),
        (Trade2Currency::Annul, "annul"),
        (Trade2Currency::Mirror, "mirror"),
    ];

    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").expect("deadeye");
    let bracket = &deadeye.brackets[3];
    let gp = &bracket.gear_priorities[0];
    let status = PlayerStatus {
        level: 28,
        ..PlayerStatus::new()
    };

    for (currency, wire_opt) in expected_five {
        assert_eq!(currency.as_query_option(), Some(wire_opt));
        let settings = Trade2Settings {
            status: Trade2Status::Securable,
            max_buyout_amount: Some(15),
            max_buyout_currency: currency,
            ..Trade2Settings::default()
        };

        // Round-trip Trade2Settings via JSON cleanly.
        let json_str = serde_json::to_string(&settings).expect("serialize settings");
        let back: Trade2Settings = serde_json::from_str(&json_str).expect("deserialize settings");
        assert_eq!(back, settings);

        let plan =
            build_trade2_slot_search_with_options(gp, bracket, &status, &settings, None, None);
        assert!(plan.url.starts_with(TRADE2_SEARCH_URL_PREFIX));
        let payload: serde_json::Value =
            serde_json::from_str(&plan.payload_json).expect("valid payload JSON");
        assert_eq!(
            payload
                .pointer("/query/status/option")
                .and_then(|v| v.as_str()),
            Some("securable")
        );
        assert_eq!(
            payload
                .pointer("/query/filters/trade_filters/filters/price/option")
                .and_then(|v| v.as_str()),
            Some(wire_opt)
        );
        assert_eq!(
            payload
                .pointer("/query/filters/trade_filters/filters/price/max")
                .and_then(|v| v.as_u64()),
            Some(15)
        );
    }
}

#[test]
fn r10_gold_fee_cap_req_str_dex_int_and_securable_serialize_cleanly_with_v040_compat() {
    let deadeye = bundled_build_pack_by_id("ice_shot_deadeye").expect("deadeye");
    let bracket = &deadeye.brackets[3];
    let status = PlayerStatus {
        level: 32,
        ..PlayerStatus::new()
    };

    // 1. Standalone Gold Fee cap (`fee.max`) + `securable` + `req_filters.str/dex/int.max` + Auto-Flex!
    let settings = Trade2Settings {
        status: Trade2Status::Securable,
        max_buyout_amount: None,
        max_gold_fee: Some(50_000),
        cap_req_level: true,
        cap_req_attributes: true,
        ..Trade2Settings::default()
    };
    let caps = Trade2AttrCaps {
        max_str: Some(42),
        max_dex: Some(98),
        max_int: Some(36),
    };
    let plan = build_trade2_equipped_slot_search_with_options(
        EquippedSlot::Boots,
        Some(bracket),
        None,
        &status,
        &settings,
        Some(ResistanceKind::Lightning),
        Some(caps),
    );
    assert!(plan.url.starts_with(TRADE2_SEARCH_URL_PREFIX));
    assert_eq!(plan.gold_fee_max, Some(50_000));
    assert_eq!(plan.req_str_max, Some(42));
    assert_eq!(plan.req_dex_max, Some(98));
    assert_eq!(plan.req_int_max, Some(36));

    let payload: serde_json::Value = serde_json::from_str(&plan.payload_json).unwrap();
    assert_eq!(
        payload
            .pointer("/query/status/option")
            .and_then(|v| v.as_str()),
        Some("securable")
    );
    assert_eq!(
        payload
            .pointer("/query/filters/trade_filters/filters/fee/max")
            .and_then(|v| v.as_u64()),
        Some(50_000)
    );
    assert!(
        payload
            .pointer("/query/filters/trade_filters/filters/price")
            .is_none(),
        "price filter must be omitted when max_buyout_amount is None"
    );
    assert_eq!(
        payload
            .pointer("/query/filters/req_filters/filters/lvl/max")
            .and_then(|v| v.as_u64()),
        Some(32)
    );
    assert_eq!(
        payload
            .pointer("/query/filters/req_filters/filters/str/max")
            .and_then(|v| v.as_u64()),
        Some(42)
    );
    assert_eq!(
        payload
            .pointer("/query/filters/req_filters/filters/dex/max")
            .and_then(|v| v.as_u64()),
        Some(98)
    );
    assert_eq!(
        payload
            .pointer("/query/filters/req_filters/filters/int/max")
            .and_then(|v| v.as_u64()),
        Some(36)
    );

    // 2. Unique search also respects `fee.max` and `securable`!
    let uniq_plan = build_trade2_unique_search("Wanderlust", &settings);
    let uniq_payload: serde_json::Value = serde_json::from_str(&uniq_plan.payload_json).unwrap();
    assert_eq!(
        uniq_payload
            .pointer("/query/filters/trade_filters/filters/fee/max")
            .and_then(|v| v.as_u64()),
        Some(50_000)
    );
    assert_eq!(
        uniq_payload
            .pointer("/query/status/option")
            .and_then(|v| v.as_str()),
        Some("securable")
    );

    // 3. Zero fee (`Some(0)`) is ignored cleanly (never emits `fee: { max: 0 }`).
    let zero_fee_settings = Trade2Settings {
        max_gold_fee: Some(0),
        ..Trade2Settings::default()
    };
    let z_plan = build_trade2_equipped_slot_search_with_options(
        EquippedSlot::Boots,
        Some(bracket),
        None,
        &status,
        &zero_fee_settings,
        None,
        None,
    );
    let z_payload: serde_json::Value = serde_json::from_str(&z_plan.payload_json).unwrap();
    assert!(z_payload.pointer("/query/filters/trade_filters").is_none());
    assert!(
        z_payload
            .pointer("/query/filters/req_filters/filters/str")
            .is_none()
    );

    // 4. Lossless backward-compatibility: pre-R10 JSON without `max_gold_fee` or `cap_req_attributes` loads cleanly!
    let legacy_json = r#"{"league":"Conquerors of Wraeclast","status":"available","max_buyout_amount":10,"max_buyout_currency":"exalted","cap_req_level":true}"#;
    let parsed: Trade2Settings = serde_json::from_str(legacy_json).expect("legacy Trade2Settings");
    assert_eq!(parsed.max_gold_fee, None);
    assert!(!parsed.cap_req_attributes);
}
