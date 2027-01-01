use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Structured events extracted from PoE 2 `1.0` `logs\Client.txt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogEvent {
    AreaGenerated {
        area_level: u8,
        zone_id: String,
        seed: u64,
    },
    SceneEntered {
        zone_name: String,
    },
    LevelUp {
        character_name: String,
        class_name: String,
        level: u8,
    },
    PassiveAllocated {
        skill_id: u32,
        name: String,
    },
    /// Real PoE 2 `1.0` `Client.txt` passive allocation using a non-numeric `stringId`
    /// (e.g., `projectiles15`, `attack35`) (`V2-F2`).
    PassiveAllocatedByStringId {
        string_id: String,
        name: String,
    },
    /// Real PoE 2 `1.0` `Client.txt` passive unallocation / respec line (`V2-F2`).
    PassiveUnallocatedByStringId {
        string_id: String,
        name: String,
    },
    PlayerSlain {
        character_name: String,
    },
    PeerJoinedArea {
        character_name: String,
    },
    /// Filter reload confirmation from `[Item Filter]`.
    ///
    /// Verification note (`P2-F2`): live `Client.txt` logs contain online-filter
    /// reload lines; one real PoE 2 `1.0` local `.filter` reload line must be
    /// captured and verified in-game before freezing the local-file regex.
    FilterReloaded {
        filter_name: String,
        succeeded: bool,
        is_online: bool,
    },
    /// PoE 2 connected back to a login gateway (`*.login.pathofexile2.com`),
    /// indicating the player logged out to Character Select or started a fresh
    /// login session (character-switch boundary).
    LoginScreenConnected,
}

/// Anchored PoE 2 `Client.txt` prefix (`D3`):
/// `YYYY/MM/DD HH:MM:SS <tick> <hex> [INFO|DEBUG|WARN Client <pid>] `
const LOG_PREFIX: &str =
    r"^\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2} \d+ [0-9a-fA-F]+ \[(?:INFO|DEBUG|WARN) Client \d+\] ";

struct ParserRegexes {
    area_generated: Regex,
    scene_entered: Regex,
    level_up: Regex,
    passive_allocated: Regex,
    passive_unallocated: Regex,
    player_slain: Regex,
    peer_joined_area: Regex,
    filter_reloaded: Regex,
    login_connected: Regex,
    act_placeholder: Regex,
}

fn regexes() -> &'static ParserRegexes {
    static REGEXES: OnceLock<ParserRegexes> = OnceLock::new();
    REGEXES.get_or_init(|| ParserRegexes {
        area_generated: Regex::new(&format!(
            r#"{LOG_PREFIX}Generating level (?P<level>\d+) area "(?P<zone_id>[^"]+)" with seed (?P<seed>\d+)\s*$"#
        ))
        .expect("area_generated regex"),
        scene_entered: Regex::new(&format!(
            r#"{LOG_PREFIX}\[SCENE\] Set Source \[(?P<zone>[^\]]*)\]\s*$"#
        ))
        .expect("scene_entered regex"),
        // Anchored strictly on `] : ` (LOG_PREFIX ends with `] `, followed by `: `)
        // so chat lines (`#Global`, `%Party`, `@From`, or `Player: ...`) cannot spoof events.
        level_up: Regex::new(&format!(
            r#"{LOG_PREFIX}: (?P<char>[^()]+?) \((?P<class>[^()]+?)\) is now level (?P<level>\d+)\s*$"#
        ))
        .expect("level_up regex"),
        passive_allocated: Regex::new(&format!(
            r#"{LOG_PREFIX}Successfully allocated passive skill id: (?P<id>[^,]+), name: (?P<name>.+?)\s*$"#
        ))
        .expect("passive_allocated regex"),
        passive_unallocated: Regex::new(&format!(
            r#"{LOG_PREFIX}Successfully unallocated passive skill id: (?P<id>[^,]+), name: (?P<name>.+?)\s*$"#
        ))
        .expect("passive_unallocated regex"),
        player_slain: Regex::new(&format!(
            r#"{LOG_PREFIX}: (?P<char>.+?) has been slain\.\s*$"#
        ))
        .expect("player_slain regex"),
        peer_joined_area: Regex::new(&format!(
            r#"{LOG_PREFIX}: (?P<char>.+?) has joined the area\.\s*$"#
        ))
        .expect("peer_joined_area regex"),
        filter_reloaded: Regex::new(&format!(
            r#"{LOG_PREFIX}\[Item Filter\] Finished reloading (?P<online>online )?filter (?P<name>.+?)\. Result: (?P<ok>true|false)\.\s*$"#
        ))
        .expect("filter_reloaded regex"),
        login_connected: Regex::new(&format!(
            r#"{LOG_PREFIX}Connected to [^\s]+\.login\.pathofexile2\.com in \d+ms\.?\s*$"#
        ))
        .expect("login_connected regex"),
        act_placeholder: Regex::new(r"(?i)^Act\s+\d+$").expect("act_placeholder regex"),
    })
}

/// Returns `true` if a `[SCENE] Set Source [...]` label is known PoE 2 engine
/// noise (`"(null)"`, `"(unknown)"`, `"Act N"`, or blank) (`P2-F2`).
pub fn is_ignored_scene_name(raw_name: &str) -> bool {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("(null)") || trimmed.eq_ignore_ascii_case("(unknown)") {
        return true;
    }
    regexes().act_placeholder.is_match(trimmed)
}

/// Pure anti-spoofed parser for a single PoE 2 `1.0` `Client.txt` line (`D3`, `P2-F2`, `P2-N6`).
pub fn parse_client_log_line(line: &str) -> Option<LogEvent> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return None;
    }
    let rx = regexes();

    if let Some(caps) = rx.area_generated.captures(line) {
        let area_level = caps["level"].parse::<u8>().ok()?;
        let seed = caps["seed"].parse::<u64>().ok()?;
        return Some(LogEvent::AreaGenerated {
            area_level,
            zone_id: caps["zone_id"].to_string(),
            seed,
        });
    }

    if let Some(caps) = rx.scene_entered.captures(line) {
        let zone = caps["zone"].trim();
        if is_ignored_scene_name(zone) {
            return None;
        }
        return Some(LogEvent::SceneEntered {
            zone_name: zone.to_string(),
        });
    }

    if let Some(caps) = rx.level_up.captures(line) {
        let level = caps["level"].parse::<u8>().ok()?;
        return Some(LogEvent::LevelUp {
            character_name: caps["char"].trim().to_string(),
            class_name: caps["class"].trim().to_string(),
            level,
        });
    }

    if let Some(caps) = rx.passive_allocated.captures(line) {
        let raw_id = caps["id"].trim();
        if raw_id.is_empty() {
            return None;
        }
        let name = caps["name"].trim().to_string();
        if let Ok(skill_id) = raw_id.parse::<u32>() {
            return Some(LogEvent::PassiveAllocated { skill_id, name });
        }
        return Some(LogEvent::PassiveAllocatedByStringId {
            string_id: raw_id.to_string(),
            name,
        });
    }

    if let Some(caps) = rx.passive_unallocated.captures(line) {
        let raw_id = caps["id"].trim();
        if raw_id.is_empty() {
            return None;
        }
        return Some(LogEvent::PassiveUnallocatedByStringId {
            string_id: raw_id.to_string(),
            name: caps["name"].trim().to_string(),
        });
    }

    if let Some(caps) = rx.player_slain.captures(line) {
        return Some(LogEvent::PlayerSlain {
            character_name: caps["char"].trim().to_string(),
        });
    }

    if let Some(caps) = rx.peer_joined_area.captures(line) {
        return Some(LogEvent::PeerJoinedArea {
            character_name: caps["char"].trim().to_string(),
        });
    }

    if let Some(caps) = rx.filter_reloaded.captures(line) {
        return Some(LogEvent::FilterReloaded {
            filter_name: caps["name"].trim().to_string(),
            succeeded: &caps["ok"] == "true",
            is_online: caps.name("online").is_some(),
        });
    }

    if rx.login_connected.is_match(line) {
        return Some(LogEvent::LoginScreenConnected);
    }

    None
}
