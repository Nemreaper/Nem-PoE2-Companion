//! Zero-`unsafe` PoB2 XML synthesizer and native PoB2 XML alignment/splicing engine.
//!
//! Enforces:
//! - `F6` / `NB5` / `Rev3-F6` / `Rev4-F3` / `IN2`: `Exact PoB2` ONLY when native PoB2 XML
//!   (`treeVersion == "1_0"`) aligns on pre-filter 1-based `<Spec>` ordinal, `<SkillSet>`,
//!   level, passive allocations, and `!build.user_modified`; automatic `Est. PoB2` downgrade
//!   with explicit mismatch reason on any divergence or pre-`1_0` tree version.
//! - `F13`: `<= 512 KiB` compressed / `<= 4 MiB` decompressed cap, `Event::DocType` rejection,
//!   and `<Import>` stripping on every decode path via `nem_poe2_core::decode_sanitized_pob2_xml_b64_gz`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use nem_poe2_core::{
    BuildPack, BuildSource, EquippedItem, EquippedSlot, ItemDefenseStats, ItemRarity, LevelBracket,
    decode_sanitized_pob2_xml_b64_gz, load_embedded_gem_catalog,
};
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use sha2::{Digest, Sha256};

use crate::protocol::{Pob2Error, Pob2Fidelity, equipped_slot_to_pob2_slot_name};

/// Inputs required to construct a PoB2 `<PathOfBuilding2>` evaluation XML document.
pub struct Pob2XmlInput<'a> {
    pub build: &'a BuildPack,
    pub bracket: &'a LevelBracket,
    pub effective_level: u8,
    pub effective_allocated_nodes: &'a [u32],
    pub equipped_gear: &'a BTreeMap<EquippedSlot, EquippedItem>,
    /// Optional single-slot override for baseline XML (e.g. evaluating an already-equipped
    /// item against the stage's reference item or an empty slot).
    pub baseline_slot_override: Option<(EquippedSlot, Option<&'a EquippedItem>)>,
}

/// Built PoB2 evaluation XML plus its deterministic SHA-256 cache key and honesty tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltPob2Xml {
    pub xml: String,
    pub build_hash: String,
    pub fidelity: Pob2Fidelity,
}

#[derive(Debug, Clone)]
struct NativeSpecMeta {
    /// Raw pre-filter 1-based ordinal of `<Spec>` under `<Tree>` (`IN2`).
    raw_ordinal: u32,
    title: Option<String>,
    tree_version: String,
    nodes: BTreeSet<u32>,
}

#[derive(Debug, Clone)]
struct NativeSkillSetMeta {
    /// `<SkillSet id="...">` when numeric, else 1-based ordinal.
    id: u32,
    title: Option<String>,
}

#[derive(Debug, Default)]
struct NativeXmlSummary {
    build_level: Option<u8>,
    specs: Vec<NativeSpecMeta>,
    skill_sets: Vec<NativeSkillSetMeta>,
    active_item_set_id: Option<String>,
    max_item_id: u32,
    config_xml: Option<String>,
}

fn sha256_build_hash(xml: &str) -> String {
    let digest = Sha256::digest(xml.as_bytes());
    let mut hex = String::with_capacity(7 + digest.len() * 2);
    hex.push_str("sha256:");
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn attr_str(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref().eq_ignore_ascii_case(key) {
            return attr.unescape_value().ok().map(|s| s.into_owned());
        }
    }
    None
}

fn parse_node_list(raw: &str) -> BTreeSet<u32> {
    raw.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|tok| tok.trim().parse::<u32>().ok())
        .collect()
}

fn normalize_stage_label(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Inspects sanitized native PoB2 XML, mirroring `importers.rs::parse_pob2_xml`'s exact
/// pre-filter 1-based `<Spec>` ordinal counter and retention predicate (`IN2`):
/// skips ONLY `nodes.is_empty() && title.is_none()` and retains titled nodeless specs.
fn inspect_native_pob2_xml(xml_text: &str) -> Result<NativeXmlSummary, Pob2Error> {
    let mut reader = Reader::from_str(xml_text);
    let mut buf = Vec::new();
    let mut summary = NativeXmlSummary::default();

    let mut in_tree = false;
    let mut raw_spec_ordinal: u32 = 0;
    let mut in_skills = false;
    let mut skill_set_ordinal: u32 = 0;
    let mut in_items = false;

    let mut config_depth: usize = 0;
    let mut config_writer: Option<Writer<Cursor<Vec<u8>>>> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::DocType(_)) => {
                return Err(Pob2Error::InvalidXml(
                    "XML DOCTYPE declarations are forbidden".to_string(),
                ));
            }
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if config_depth > 0 {
                    config_depth += 1;
                    if let Some(w) = config_writer.as_mut() {
                        w.write_event(Event::Start(e.to_owned()))
                            .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                    }
                } else if tag.eq_ignore_ascii_case("Config") && summary.config_xml.is_none() {
                    config_depth = 1;
                    let mut w = Writer::new(Cursor::new(Vec::new()));
                    w.write_event(Event::Start(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                    config_writer = Some(w);
                } else if tag.eq_ignore_ascii_case("Build") {
                    if let Some(lvl) = attr_str(e, b"level").and_then(|s| s.parse::<u8>().ok()) {
                        summary.build_level = Some(lvl);
                    }
                } else if tag.eq_ignore_ascii_case("Tree") {
                    in_tree = true;
                } else if in_tree && tag.eq_ignore_ascii_case("Spec") {
                    raw_spec_ordinal = raw_spec_ordinal.saturating_add(1);
                    record_spec(&mut summary, e, raw_spec_ordinal);
                } else if tag.eq_ignore_ascii_case("Skills") {
                    in_skills = true;
                } else if in_skills && tag.eq_ignore_ascii_case("SkillSet") {
                    skill_set_ordinal = skill_set_ordinal.saturating_add(1);
                    record_skill_set(&mut summary, e, skill_set_ordinal);
                } else if tag.eq_ignore_ascii_case("Items") {
                    in_items = true;
                    summary.active_item_set_id = attr_str(e, b"activeItemSet");
                } else if in_items
                    && tag.eq_ignore_ascii_case("Item")
                    && let Some(id) = attr_str(e, b"id").and_then(|s| s.parse::<u32>().ok())
                {
                    summary.max_item_id = summary.max_item_id.max(id);
                }
            }
            Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if config_depth > 0 {
                    if let Some(w) = config_writer.as_mut() {
                        w.write_event(Event::Empty(e.to_owned()))
                            .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                    }
                } else if tag.eq_ignore_ascii_case("Config") && summary.config_xml.is_none() {
                    let mut w = Writer::new(Cursor::new(Vec::new()));
                    w.write_event(Event::Empty(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                    let bytes = w.into_inner().into_inner();
                    if let Ok(s) = String::from_utf8(bytes) {
                        summary.config_xml = Some(s);
                    }
                } else if tag.eq_ignore_ascii_case("Build") {
                    if let Some(lvl) = attr_str(e, b"level").and_then(|s| s.parse::<u8>().ok()) {
                        summary.build_level = Some(lvl);
                    }
                } else if in_tree && tag.eq_ignore_ascii_case("Spec") {
                    raw_spec_ordinal = raw_spec_ordinal.saturating_add(1);
                    record_spec(&mut summary, e, raw_spec_ordinal);
                } else if in_skills && tag.eq_ignore_ascii_case("SkillSet") {
                    skill_set_ordinal = skill_set_ordinal.saturating_add(1);
                    record_skill_set(&mut summary, e, skill_set_ordinal);
                } else if in_items
                    && tag.eq_ignore_ascii_case("Item")
                    && let Some(id) = attr_str(e, b"id").and_then(|s| s.parse::<u32>().ok())
                {
                    summary.max_item_id = summary.max_item_id.max(id);
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if config_depth > 0 {
                    if let Some(w) = config_writer.as_mut() {
                        w.write_event(Event::End(e.to_owned()))
                            .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                    }
                    config_depth -= 1;
                    if config_depth == 0
                        && let Some(w) = config_writer.take()
                    {
                        let bytes = w.into_inner().into_inner();
                        if let Ok(s) = String::from_utf8(bytes) {
                            summary.config_xml = Some(s);
                        }
                    }
                } else if tag.eq_ignore_ascii_case("Tree") {
                    in_tree = false;
                } else if tag.eq_ignore_ascii_case("Skills") {
                    in_skills = false;
                } else if tag.eq_ignore_ascii_case("Items") {
                    in_items = false;
                }
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                if config_depth > 0
                    && let Some(w) = config_writer.as_mut()
                {
                    w.write_event(ev.into_owned())
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                }
            }
            Err(err) => return Err(Pob2Error::InvalidXml(err.to_string())),
        }
        buf.clear();
    }

    Ok(summary)
}

fn record_spec(summary: &mut NativeXmlSummary, e: &BytesStart<'_>, raw_ordinal: u32) {
    let title = attr_str(e, b"title")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let tree_version = attr_str(e, b"treeVersion")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1_0".to_string());
    let nodes = attr_str(e, b"nodes")
        .map(|s| parse_node_list(&s))
        .unwrap_or_default();

    // Mirror importers.rs:4181-4186 exact retention predicate (`IN2`):
    // skip ONLY untitled nodeless `<Spec/>`, retain titled nodeless specs.
    if nodes.is_empty() && title.is_none() {
        return;
    }

    summary.specs.push(NativeSpecMeta {
        raw_ordinal,
        title,
        tree_version,
        nodes,
    });
}

fn record_skill_set(summary: &mut NativeXmlSummary, e: &BytesStart<'_>, ordinal: u32) {
    let id = attr_str(e, b"id")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(ordinal);
    let title = attr_str(e, b"title")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    summary.skill_sets.push(NativeSkillSetMeta { id, title });
}

fn match_native_spec<'a>(
    summary: &'a NativeXmlSummary,
    bracket: &LevelBracket,
) -> Option<&'a NativeSpecMeta> {
    if let Some(ord) = bracket.pob2_spec_ordinal {
        return summary.specs.iter().find(|s| s.raw_ordinal == ord);
    }
    if summary.specs.len() == 1 {
        return summary.specs.first();
    }
    let needle = normalize_stage_label(&bracket.act_hint);
    if !needle.is_empty()
        && let Some(found) = summary.specs.iter().find(|s| {
            s.title.as_deref().is_some_and(|t| {
                let norm = normalize_stage_label(t);
                !norm.is_empty()
                    && (norm == needle || needle.contains(&norm) || norm.contains(&needle))
            })
        })
    {
        return Some(found);
    }
    None
}

fn match_native_skill_set<'a>(
    summary: &'a NativeXmlSummary,
    bracket: &LevelBracket,
) -> Option<&'a NativeSkillSetMeta> {
    if let Some(id) = bracket.pob2_skill_set_id {
        return summary.skill_sets.iter().find(|s| s.id == id);
    }
    if summary.skill_sets.len() == 1 {
        return summary.skill_sets.first();
    }
    let needle = normalize_stage_label(&bracket.act_hint);
    if !needle.is_empty()
        && let Some(found) = summary.skill_sets.iter().find(|s| {
            s.title.as_deref().is_some_and(|t| {
                let norm = normalize_stage_label(t);
                !norm.is_empty()
                    && (norm == needle || needle.contains(&norm) || norm.contains(&needle))
            })
        })
    {
        return Some(found);
    }
    None
}

/// Builds a PoB2 evaluation XML document from `(build, bracket, effective_level,
/// effective_allocated_nodes, equipped_gear)` and determines exact honesty provenance (`F6`).
pub fn build_pob2_eval_xml(input: &Pob2XmlInput<'_>) -> Result<BuiltPob2Xml, Pob2Error> {
    if input.build.source == BuildSource::Pob2ShareCode
        && let Some(b64_gz) = input.build.raw_pob2_xml_b64_gz.as_deref()
    {
        let native_xml = decode_sanitized_pob2_xml_b64_gz(b64_gz)
            .map_err(|e| Pob2Error::InvalidXml(e.to_string()))?;
        let summary = inspect_native_pob2_xml(&native_xml)?;
        let matched_spec = match_native_spec(&summary, input.bracket);
        let matched_skill_set = match_native_skill_set(&summary, input.bracket);

        // NB5: Pre-1.0 native tree versions cannot load TreeData/0_* (stripped); preserve <Config>
        // and synthesize 1_0 XML with an explicit Est. PoB2 reason.
        if let Some(spec) = matched_spec
            && spec.tree_version != "1_0"
        {
            let xml = synthesize_pob2_xml(input, summary.config_xml.as_deref());
            return Ok(BuiltPob2Xml {
                build_hash: sha256_build_hash(&xml),
                xml,
                fidelity: Pob2Fidelity::Estimated {
                    reason: "Imported PoB2 tree version predates 1.0; using 1.0 synthesis"
                        .to_string(),
                },
            });
        }

        // Check every native alignment invariant for Exact PoB2 (`F6`).
        let mut mismatch_reason: Option<String> = None;
        if input.build.user_modified {
            mismatch_reason =
                Some("Build has been modified since PoB2 import; using estimated PoB2".to_string());
        } else if matched_spec.is_none() || matched_skill_set.is_none() {
            mismatch_reason =
                Some("Active stage does not match an imported PoB2 spec or skill set".to_string());
        } else if let Some(spec) = matched_spec {
            let level_aligned = (input.effective_level >= input.bracket.min_level
                && input.effective_level <= input.bracket.max_level)
                || summary.build_level == Some(input.effective_level);
            if !level_aligned {
                mismatch_reason = Some(format!(
                    "Character level {} diverges from imported PoB2 stage (Lv {}-{})",
                    input.effective_level, input.bracket.min_level, input.bracket.max_level
                ));
            } else {
                let active_nodes: BTreeSet<u32> = if input.effective_allocated_nodes.is_empty() {
                    input.bracket.passive_node_ids.iter().copied().collect()
                } else {
                    input.effective_allocated_nodes.iter().copied().collect()
                };
                if active_nodes != spec.nodes {
                    mismatch_reason = Some(
                        "Passive tree allocations diverge from imported PoB2 spec".to_string(),
                    );
                }
            }
        }

        if let (None, Some(spec), Some(skill_set)) =
            (&mismatch_reason, matched_spec, matched_skill_set)
        {
            let spliced = splice_native_pob2_xml(
                &native_xml,
                &summary,
                spec.raw_ordinal,
                skill_set.id,
                input.effective_level,
                input.equipped_gear,
                input.baseline_slot_override,
            )?;
            return Ok(BuiltPob2Xml {
                build_hash: sha256_build_hash(&spliced),
                xml: spliced,
                fidelity: Pob2Fidelity::Exact,
            });
        }

        let xml = synthesize_pob2_xml(input, summary.config_xml.as_deref());
        return Ok(BuiltPob2Xml {
            build_hash: sha256_build_hash(&xml),
            xml,
            fidelity: Pob2Fidelity::Estimated {
                reason: mismatch_reason.unwrap_or_else(|| {
                    "Passive tree or stage edits diverge from imported PoB2 spec".to_string()
                }),
            },
        });
    }

    let xml = synthesize_pob2_xml(input, None);
    Ok(BuiltPob2Xml {
        build_hash: sha256_build_hash(&xml),
        xml,
        fidelity: Pob2Fidelity::Estimated {
            reason: "Synthesized from tree, gems & pasted gear; PoB2 config buffs/charges unset"
                .to_string(),
        },
    })
}

/// Rewrites a sanitized native PoB2 XML document in place, setting:
/// - `<Build level="<effective_level>">`
/// - `<Tree activeSpec="<raw_spec_ordinal>">` (pre-filter 1-based ordinal per `IN2`)
/// - `<Skills activeSkillSet="<skill_set_id>">`
/// - Splicing user-pasted `equipped_gear` (and optional `baseline_slot_override`) into the
///   active `<ItemSet>` while preserving untouched reference items and `<Config>` verbatim.
fn splice_native_pob2_xml(
    native_xml: &str,
    summary: &NativeXmlSummary,
    raw_spec_ordinal: u32,
    skill_set_id: u32,
    effective_level: u8,
    equipped_gear: &BTreeMap<EquippedSlot, EquippedItem>,
    baseline_slot_override: Option<(EquippedSlot, Option<&EquippedItem>)>,
) -> Result<String, Pob2Error> {
    // Prepare the map of PoB2 slot name -> Optional raw item text to splice.
    // Some(raw_text) => replace slot with a fresh <Item id="...">.
    // None => clear that slot in the active <ItemSet> (when explicitly overriding baseline to empty).
    let mut splice_slots: BTreeMap<&'static str, Option<String>> = BTreeMap::new();
    for (&slot, item) in equipped_gear {
        let pob_slot = equipped_slot_to_pob2_slot_name(slot);
        let text = item
            .raw_clipboard_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| reconstruct_pob2_item_text(item));
        splice_slots.insert(pob_slot, Some(text));
    }
    if let Some((slot, override_item)) = baseline_slot_override {
        let pob_slot = equipped_slot_to_pob2_slot_name(slot);
        match override_item {
            Some(item) => {
                let text = item
                    .raw_clipboard_text
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| reconstruct_pob2_item_text(item));
                splice_slots.insert(pob_slot, Some(text));
            }
            None => {
                splice_slots.insert(pob_slot, None);
            }
        }
    }

    let mut next_item_id = summary.max_item_id.saturating_add(1).max(1);
    let mut new_items: Vec<(u32, String)> = Vec::new();
    let mut slot_to_new_id: BTreeMap<&'static str, Option<u32>> = BTreeMap::new();
    for (pob_slot, maybe_text) in splice_slots {
        if let Some(text) = maybe_text {
            let id = next_item_id;
            next_item_id = next_item_id.saturating_add(1);
            new_items.push((id, text));
            slot_to_new_id.insert(pob_slot, Some(id));
        } else {
            slot_to_new_id.insert(pob_slot, None);
        }
    }

    let target_item_set = summary.active_item_set_id.as_deref().unwrap_or("1");
    let mut reader = Reader::from_str(native_xml);
    let mut writer = Writer::new(Cursor::new(Vec::with_capacity(native_xml.len() + 2048)));
    let mut buf = Vec::new();

    let mut in_items = false;
    let mut in_target_item_set = false;
    let mut emitted_new_items = false;
    let mut written_slots: BTreeSet<String> = BTreeSet::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::DocType(_)) => {
                return Err(Pob2Error::InvalidXml(
                    "XML DOCTYPE declarations are forbidden".to_string(),
                ));
            }
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if tag.eq_ignore_ascii_case("Build") {
                    let updated = rewrite_start_attr(e, "level", &effective_level.to_string());
                    writer
                        .write_event(Event::Start(updated))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else if tag.eq_ignore_ascii_case("Tree") {
                    let updated =
                        rewrite_start_attr(e, "activeSpec", &raw_spec_ordinal.to_string());
                    writer
                        .write_event(Event::Start(updated))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else if tag.eq_ignore_ascii_case("Skills") {
                    let updated =
                        rewrite_start_attr(e, "activeSkillSet", &skill_set_id.to_string());
                    writer
                        .write_event(Event::Start(updated))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else if tag.eq_ignore_ascii_case("Items") {
                    in_items = true;
                    writer
                        .write_event(Event::Start(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else if in_items && tag.eq_ignore_ascii_case("ItemSet") {
                    if !emitted_new_items {
                        write_spliced_items(&mut writer, &new_items)?;
                        emitted_new_items = true;
                    }
                    let id = attr_str(e, b"id").unwrap_or_else(|| "1".to_string());
                    in_target_item_set = id == target_item_set;
                    written_slots.clear();
                    writer
                        .write_event(Event::Start(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else {
                    writer
                        .write_event(Event::Start(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                }
            }
            Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if tag.eq_ignore_ascii_case("Build") {
                    let updated = rewrite_start_attr(e, "level", &effective_level.to_string());
                    writer
                        .write_event(Event::Empty(updated))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else if in_target_item_set && tag.eq_ignore_ascii_case("Slot") {
                    if let Some(slot_name) = attr_str(e, b"name")
                        && let Some(new_id_opt) = slot_to_new_id.get(slot_name.as_str())
                    {
                        written_slots.insert(slot_name.clone());
                        if let Some(new_id) = new_id_opt {
                            let updated = rewrite_start_attr(e, "itemId", &new_id.to_string());
                            writer
                                .write_event(Event::Empty(updated))
                                .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                        }
                        // If None, omit slot (cleared to empty).
                        buf.clear();
                        continue;
                    }
                    writer
                        .write_event(Event::Empty(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                } else {
                    writer
                        .write_event(Event::Empty(e.to_owned()))
                        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if in_target_item_set && tag.eq_ignore_ascii_case("ItemSet") {
                    for (&slot_name, &new_id_opt) in &slot_to_new_id {
                        if let Some(new_id) = new_id_opt
                            && !written_slots.contains(slot_name)
                        {
                            let mut slot_elem = BytesStart::new("Slot");
                            slot_elem.push_attribute(("name", slot_name));
                            slot_elem.push_attribute(("itemId", new_id.to_string().as_str()));
                            writer
                                .write_event(Event::Empty(slot_elem))
                                .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
                        }
                    }
                    in_target_item_set = false;
                } else if in_items && tag.eq_ignore_ascii_case("Items") {
                    if !emitted_new_items {
                        write_spliced_items(&mut writer, &new_items)?;
                        emitted_new_items = true;
                    }
                    in_items = false;
                }
                writer
                    .write_event(Event::End(e.to_owned()))
                    .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                writer
                    .write_event(ev.into_owned())
                    .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
            }
            Err(err) => return Err(Pob2Error::InvalidXml(err.to_string())),
        }
        buf.clear();
    }

    String::from_utf8(writer.into_inner().into_inner())
        .map_err(|err| Pob2Error::InvalidXml(err.to_string()))
}

fn rewrite_start_attr(e: &BytesStart<'_>, attr_name: &str, new_val: &str) -> BytesStart<'static> {
    let tag_name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    let mut out = BytesStart::new(tag_name);
    let mut replaced = false;
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
        if key.eq_ignore_ascii_case(attr_name) {
            out.push_attribute((attr_name, new_val));
            replaced = true;
        } else if let Ok(val) = attr.unescape_value() {
            out.push_attribute((key.as_str(), val.as_ref()));
        }
    }
    if !replaced {
        out.push_attribute((attr_name, new_val));
    }
    out
}

fn write_spliced_items(
    writer: &mut Writer<Cursor<Vec<u8>>>,
    items: &[(u32, String)],
) -> Result<(), Pob2Error> {
    for (id, raw_text) in items {
        let mut item_start = BytesStart::new("Item");
        item_start.push_attribute(("id", id.to_string().as_str()));
        writer
            .write_event(Event::Start(item_start))
            .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
        writer
            .write_event(Event::Text(BytesText::new(raw_text)))
            .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
        writer
            .write_event(Event::End(BytesEnd::new("Item")))
            .map_err(|err| Pob2Error::InvalidXml(err.to_string()))?;
    }
    Ok(())
}

/// Resolves PoE 2 `1.0` `(class_name, class_integer_id, ascend_name, ascend_id)` matching
/// `TreeData/1_0/tree.json` `integerId` (which `PassiveTree.lua` indexes `self.classes` by).
fn resolve_pob2_class_ids(build: &BuildPack) -> (&'static str, u32, &'static str, u32) {
    let asc_norm = build
        .ascendancy
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    // Check ascendancy first so e.g. Deadeye -> Ranger(2)/Deadeye(1).
    let by_asc: Option<(&'static str, u32, &'static str, u32)> = match asc_norm.as_str() {
        "deadeye" => Some(("Ranger", 2, "Deadeye", 1)),
        "pathfinder" => Some(("Ranger", 2, "Pathfinder", 2)),
        "amazon" => Some(("Huntress", 8, "Amazon", 1)),
        "spirit walker" => Some(("Huntress", 8, "Spirit Walker", 2)),
        "ritualist" => Some(("Huntress", 8, "Ritualist", 3)),
        "titan" => Some(("Warrior", 6, "Titan", 1)),
        "warbringer" => Some(("Warrior", 6, "Warbringer", 2)),
        "smith of kitava" => Some(("Warrior", 6, "Smith of Kitava", 3)),
        "master at arms" => Some(("Duelist", 3, "Master at Arms", 1)),
        "knight" => Some(("Duelist", 3, "Knight", 2)),
        "tactician" => Some(("Mercenary", 9, "Tactician", 1)),
        "witchhunter" => Some(("Mercenary", 9, "Witchhunter", 2)),
        "gemling legionnaire" => Some(("Mercenary", 9, "Gemling Legionnaire", 3)),
        "oracle" => Some(("Druid", 11, "Oracle", 1)),
        "shaman" => Some(("Druid", 11, "Shaman", 2)),
        "infernalist" => Some(("Witch", 1, "Infernalist", 1)),
        "blood mage" => Some(("Witch", 1, "Blood Mage", 2)),
        "lich" => Some(("Witch", 1, "Lich", 3)),
        "abyssal lich" => Some(("Witch", 1, "Abyssal Lich", 4)),
        "stormweaver" => Some(("Sorceress", 7, "Stormweaver", 1)),
        "chronomancer" => Some(("Sorceress", 7, "Chronomancer", 2)),
        "disciple of varashta" => Some(("Sorceress", 7, "Disciple of Varashta", 3)),
        "assassin" => Some(("Shadow", 4, "Assassin", 1)),
        "infiltrator" => Some(("Shadow", 4, "Infiltrator", 2)),
        "martial artist" => Some(("Monk", 10, "Martial Artist", 1)),
        "invoker" => Some(("Monk", 10, "Invoker", 2)),
        "acolyte of chayula" => Some(("Monk", 10, "Acolyte of Chayula", 3)),
        _ => None,
    };
    if let Some(found) = by_asc {
        return found;
    }

    for cls in &build.accepted_class_names {
        match cls.trim().to_ascii_lowercase().as_str() {
            "witch" => return ("Witch", 1, "None", 0),
            "ranger" => return ("Ranger", 2, "None", 0),
            "duelist" => return ("Duelist", 3, "None", 0),
            "shadow" => return ("Shadow", 4, "None", 0),
            "warrior" => return ("Warrior", 6, "None", 0),
            "sorceress" => return ("Sorceress", 7, "None", 0),
            "huntress" => return ("Huntress", 8, "None", 0),
            "mercenary" => return ("Mercenary", 9, "None", 0),
            "monk" => return ("Monk", 10, "None", 0),
            "druid" => return ("Druid", 11, "None", 0),
            _ => {}
        }
    }

    ("Ranger", 2, "None", 0)
}

fn estimated_gem_level(effective_level: u8) -> u8 {
    match effective_level {
        0..=5 => 1,
        6..=13 => 3,
        14..=21 => 5,
        22..=30 => 7,
        31..=40 => 9,
        41..=51 => 11,
        52..=63 => 14,
        64..=77 => 17,
        _ => 19,
    }
}

/// Computes a deterministic SHA-256 fingerprint of an [`EquippedItem`] mirroring
/// `xml_bridge`'s exact raw-vs-structured fallback so UI cache keys invalidate whenever
/// ANY structured item field affecting PoB2 XML changes (while avoiding full XML synthesis
/// on idle frames).
pub fn pob2_item_fingerprint(item: &EquippedItem) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(equipped_slot_to_pob2_slot_name(item.slot).as_bytes());
    if let Some(raw) = item
        .raw_clipboard_text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        h.update(b"|raw:");
        h.update((raw.len() as u64).to_le_bytes());
        h.update(raw.as_bytes());
    } else {
        h.update(b"|struct:");
        // Exhaustive destructuring ensures any future EquippedItem / ItemDefenseStats field
        // forces an explicit cache-key decision at compile time.
        let EquippedItem {
            slot: _,
            item_class,
            rarity,
            item_name,
            base_type,
            requires_level,
            item_level,
            physical_dps,
            total_dps,
            defenses,
            implicit_mods,
            mods,
            socketed_items,
            is_unidentified,
            pasted_at_ms: _,
            raw_clipboard_text: _,
        } = item;
        let ItemDefenseStats {
            armour,
            evasion,
            energy_shield,
            block_chance,
            spirit,
        } = defenses;
        h.update(item_class.as_bytes());
        h.update(b"\0");
        h.update([match rarity {
            ItemRarity::Normal => 0,
            ItemRarity::Magic => 1,
            ItemRarity::Rare => 2,
            ItemRarity::Unique => 3,
        }]);
        h.update(item_name.as_bytes());
        h.update(b"\0");
        h.update(base_type.as_bytes());
        h.update(b"\0");
        h.update([
            u8::from(requires_level.is_some()),
            requires_level.unwrap_or(0),
        ]);
        h.update([u8::from(item_level.is_some()), item_level.unwrap_or(0)]);
        h.update([u8::from(physical_dps.is_some())]);
        h.update(physical_dps.unwrap_or(0).to_le_bytes());
        h.update([u8::from(total_dps.is_some())]);
        h.update(total_dps.unwrap_or(0).to_le_bytes());
        for val in [*armour, *evasion, *energy_shield, *block_chance, *spirit] {
            h.update([u8::from(val.is_some())]);
            h.update(val.unwrap_or(0).to_le_bytes());
        }
        h.update((implicit_mods.len() as u64).to_le_bytes());
        for m in implicit_mods {
            h.update(m.as_bytes());
            h.update(b"\0");
        }
        h.update((mods.len() as u64).to_le_bytes());
        for m in mods {
            h.update(m.as_bytes());
            h.update(b"\0");
        }
        h.update((socketed_items.len() as u64).to_le_bytes());
        for s in socketed_items {
            h.update(s.as_bytes());
            h.update(b"\0");
        }
        h.update([u8::from(*is_unidentified)]);
    }
    h.finalize().into()
}

/// Reconstructs clean PoB2 item clipboard text from structured [`EquippedItem`] fields
/// when `raw_clipboard_text` is unavailable.
pub fn reconstruct_pob2_item_text(item: &EquippedItem) -> String {
    let mut lines: Vec<String> = Vec::new();
    let item_class = if item.item_class.trim().is_empty() {
        default_item_class_for_slot(item.slot).to_string()
    } else {
        item.item_class.trim().to_string()
    };
    lines.push(format!("Item Class: {item_class}"));
    let rarity = match item.rarity {
        ItemRarity::Normal => "Normal",
        ItemRarity::Magic => "Magic",
        ItemRarity::Rare => "Rare",
        ItemRarity::Unique => "Unique",
    };
    lines.push(format!("Rarity: {rarity}"));
    let base_type = if item.base_type.trim().is_empty() {
        default_base_type_for_slot(item.slot)
    } else {
        item.base_type.trim()
    };
    if matches!(item.rarity, ItemRarity::Rare | ItemRarity::Unique) {
        let name = if item.item_name.trim().is_empty() {
            "Equipped Item"
        } else {
            item.item_name.trim()
        };
        lines.push(name.to_string());
    }
    lines.push(base_type.to_string());

    let mut prop_lines: Vec<String> = Vec::new();
    if let Some(ar) = item.defenses.armour {
        prop_lines.push(format!("Armour: {ar}"));
    }
    if let Some(ev) = item.defenses.evasion {
        prop_lines.push(format!("Evasion Rating: {ev}"));
    }
    if let Some(es) = item.defenses.energy_shield {
        prop_lines.push(format!("Energy Shield: {es}"));
    }
    if let Some(blk) = item.defenses.block_chance {
        prop_lines.push(format!("Chance to Block: {blk}%"));
    }
    if let Some(sp) = item.defenses.spirit {
        prop_lines.push(format!("Spirit: {sp}"));
    }
    if let Some(pdps) = item.physical_dps
        && pdps > 0
    {
        let lo = (pdps * 2 / 3).max(1);
        let hi = (pdps * 4 / 3).max(lo + 1);
        prop_lines.push(format!("Physical Damage: {lo}-{hi}"));
        prop_lines.push("Attacks per Second: 1.25".to_string());
    }
    if !prop_lines.is_empty() {
        lines.push("--------".to_string());
        lines.extend(prop_lines);
    }

    if let Some(ilvl) = item.item_level {
        lines.push("--------".to_string());
        lines.push(format!("Item Level: {ilvl}"));
    }

    if !item.implicit_mods.is_empty() {
        lines.push("--------".to_string());
        for m in &item.implicit_mods {
            let trimmed = m.trim();
            if !trimmed.is_empty() {
                lines.push(format!("{trimmed} (implicit)"));
            }
        }
    }

    if !item.mods.is_empty() {
        lines.push("--------".to_string());
        for m in &item.mods {
            let trimmed = m.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
    }

    lines.join("\n")
}

fn default_item_class_for_slot(slot: EquippedSlot) -> &'static str {
    match slot {
        EquippedSlot::Weapon | EquippedSlot::Weapon2 => "Bows",
        EquippedSlot::Offhand | EquippedSlot::Offhand2 => "Quivers",
        EquippedSlot::Helmet => "Helmets",
        EquippedSlot::BodyArmour => "Body Armours",
        EquippedSlot::Gloves => "Gloves",
        EquippedSlot::Boots => "Boots",
        EquippedSlot::Amulet => "Amulets",
        EquippedSlot::Ring1 | EquippedSlot::Ring2 => "Rings",
        EquippedSlot::Belt => "Belts",
        EquippedSlot::LifeFlask => "Life Flasks",
        EquippedSlot::ManaFlask => "Mana Flasks",
        EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => "Charms",
    }
}

fn default_base_type_for_slot(slot: EquippedSlot) -> &'static str {
    match slot {
        EquippedSlot::Weapon | EquippedSlot::Weapon2 => "Shortbow",
        EquippedSlot::Offhand | EquippedSlot::Offhand2 => "Broadhead Quiver",
        EquippedSlot::Helmet => "Shabby Hood",
        EquippedSlot::BodyArmour => "Leather Vest",
        EquippedSlot::Gloves => "Suede Bracers",
        EquippedSlot::Boots => "Rawhide Boots",
        EquippedSlot::Amulet => "Crimson Amulet",
        EquippedSlot::Ring1 | EquippedSlot::Ring2 => "Iron Ring",
        EquippedSlot::Belt => "Rawhide Belt",
        EquippedSlot::LifeFlask => "Lesser Life Flask",
        EquippedSlot::ManaFlask => "Lesser Mana Flask",
        EquippedSlot::Charm1 | EquippedSlot::Charm2 | EquippedSlot::Charm3 => "Thawing Charm",
    }
}

/// Synthesizes a valid PoE 2 `1.0` `<PathOfBuilding2>` XML document from a build's
/// active stage, passive tree allocations, gem catalog lookups, and equipped/reference gear.
pub fn synthesize_pob2_xml(input: &Pob2XmlInput<'_>, preserved_config_xml: Option<&str>) -> String {
    let (class_name, class_id, ascend_name, ascend_id) = resolve_pob2_class_ids(input.build);
    let level = input.effective_level.clamp(1, 100);
    let gem_level = estimated_gem_level(level);

    let nodes_slice = if input.effective_allocated_nodes.is_empty() {
        input.bracket.passive_node_ids.as_slice()
    } else {
        input.effective_allocated_nodes
    };
    let nodes_csv = nodes_slice
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");

    let gem_catalog = load_embedded_gem_catalog();

    // Merge stage reference gear overlaid by user-pasted equipped gear, then optional baseline override.
    let mut merged_gear: BTreeMap<EquippedSlot, String> = BTreeMap::new();
    for (&slot, item) in &input.bracket.pob2_reference_gear {
        let raw = item
            .raw_clipboard_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| reconstruct_pob2_item_text(item));
        merged_gear.insert(slot, raw);
    }
    for (&slot, item) in input.equipped_gear {
        let raw = item
            .raw_clipboard_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| reconstruct_pob2_item_text(item));
        merged_gear.insert(slot, raw);
    }
    if let Some((slot, override_item)) = input.baseline_slot_override {
        match override_item {
            Some(item) => {
                let raw = item
                    .raw_clipboard_text
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| reconstruct_pob2_item_text(item));
                merged_gear.insert(slot, raw);
            }
            None => {
                merged_gear.remove(&slot);
            }
        }
    }

    // If no weapon is present at all, synthesize a basic weapon matching weapon_bases so
    // attack skills produce finite non-zero baseline DPS in PoB2.
    if !merged_gear.contains_key(&EquippedSlot::Weapon)
        && input
            .baseline_slot_override
            .is_none_or(|(s, _)| s != EquippedSlot::Weapon)
        && let Some(fallback_weapon) = fallback_weapon_raw_text(input.bracket, level)
    {
        merged_gear.insert(EquippedSlot::Weapon, fallback_weapon);
    }

    let mut writer = Writer::new(Cursor::new(Vec::with_capacity(4096)));
    let _ = writer.write_event(Event::Start(BytesStart::new("PathOfBuilding2")));

    // <Build>
    let main_socket_group = select_main_damage_socket_group(input.bracket);
    let mut build_elem = BytesStart::new("Build");
    build_elem.push_attribute(("level", level.to_string().as_str()));
    build_elem.push_attribute(("targetVersion", "0_1"));
    build_elem.push_attribute(("className", class_name));
    build_elem.push_attribute(("ascendClassName", ascend_name));
    build_elem.push_attribute(("mainSocketGroup", main_socket_group.to_string().as_str()));
    let _ = writer.write_event(Event::Empty(build_elem));

    // <Tree>
    let mut tree_elem = BytesStart::new("Tree");
    tree_elem.push_attribute(("activeSpec", "1"));
    let _ = writer.write_event(Event::Start(tree_elem));
    let mut spec_elem = BytesStart::new("Spec");
    spec_elem.push_attribute(("title", input.bracket.act_hint.as_str()));
    spec_elem.push_attribute(("treeVersion", "1_0"));
    spec_elem.push_attribute(("classId", class_id.to_string().as_str()));
    spec_elem.push_attribute(("ascendClassId", ascend_id.to_string().as_str()));
    spec_elem.push_attribute(("nodes", nodes_csv.as_str()));
    let _ = writer.write_event(Event::Empty(spec_elem));
    let _ = writer.write_event(Event::End(BytesEnd::new("Tree")));

    // <Skills>
    let mut skills_elem = BytesStart::new("Skills");
    skills_elem.push_attribute(("activeSkillSet", "1"));
    let _ = writer.write_event(Event::Start(skills_elem));
    let mut skill_set_elem = BytesStart::new("SkillSet");
    skill_set_elem.push_attribute(("id", "1"));
    let _ = writer.write_event(Event::Start(skill_set_elem));

    for link in &input.bracket.skill_links {
        let mut skill_elem = BytesStart::new("Skill");
        skill_elem.push_attribute(("enabled", "true"));
        skill_elem.push_attribute(("label", link.primary_gem.as_str()));
        skill_elem.push_attribute(("mainActiveSkill", "1"));
        skill_elem.push_attribute(("mainActiveSkillCalcs", "1"));
        let _ = writer.write_event(Event::Start(skill_elem));
        write_gem_elem(&mut writer, &link.primary_gem, gem_level, gem_catalog);
        for sup in &link.support_gems {
            write_gem_elem(&mut writer, sup, gem_level, gem_catalog);
        }
        let _ = writer.write_event(Event::End(BytesEnd::new("Skill")));
    }

    for spirit in &input.bracket.spirit_gem_entries {
        let mut skill_elem = BytesStart::new("Skill");
        skill_elem.push_attribute(("enabled", "true"));
        skill_elem.push_attribute(("label", spirit.name.as_str()));
        skill_elem.push_attribute(("mainActiveSkill", "1"));
        skill_elem.push_attribute(("mainActiveSkillCalcs", "1"));
        let _ = writer.write_event(Event::Start(skill_elem));
        write_gem_elem(&mut writer, &spirit.name, gem_level, gem_catalog);
        for sup in &spirit.support_gems {
            write_gem_elem(&mut writer, sup, gem_level, gem_catalog);
        }
        let _ = writer.write_event(Event::End(BytesEnd::new("Skill")));
    }

    let _ = writer.write_event(Event::End(BytesEnd::new("SkillSet")));
    let _ = writer.write_event(Event::End(BytesEnd::new("Skills")));

    // <Items>
    let mut items_elem = BytesStart::new("Items");
    items_elem.push_attribute(("activeItemSet", "1"));
    let _ = writer.write_event(Event::Start(items_elem));
    let mut slot_ids: Vec<(&'static str, u32)> = Vec::new();
    for (idx, (&slot, raw_text)) in merged_gear.iter().enumerate() {
        let id = (idx + 1) as u32;
        let mut item_elem = BytesStart::new("Item");
        item_elem.push_attribute(("id", id.to_string().as_str()));
        let _ = writer.write_event(Event::Start(item_elem));
        let _ = writer.write_event(Event::Text(BytesText::new(raw_text)));
        let _ = writer.write_event(Event::End(BytesEnd::new("Item")));
        slot_ids.push((equipped_slot_to_pob2_slot_name(slot), id));
    }
    let mut item_set_elem = BytesStart::new("ItemSet");
    item_set_elem.push_attribute(("id", "1"));
    let _ = writer.write_event(Event::Start(item_set_elem));
    for (slot_name, id) in slot_ids {
        let mut slot_elem = BytesStart::new("Slot");
        slot_elem.push_attribute(("name", slot_name));
        slot_elem.push_attribute(("itemId", id.to_string().as_str()));
        let _ = writer.write_event(Event::Empty(slot_elem));
    }
    let _ = writer.write_event(Event::End(BytesEnd::new("ItemSet")));
    let _ = writer.write_event(Event::End(BytesEnd::new("Items")));

    let prefix_bytes = writer.into_inner().into_inner();
    let mut out = String::from_utf8(prefix_bytes).unwrap_or_default();
    if let Some(cfg) = preserved_config_xml {
        out.push_str(cfg);
    } else {
        out.push_str(r#"<Config activeConfigSet="1"><ConfigSet id="1" title="Default"/></Config>"#);
    }
    out.push_str("</PathOfBuilding2>");
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{out}")
}

fn write_gem_elem(
    writer: &mut Writer<Cursor<Vec<u8>>>,
    gem_name: &str,
    gem_level: u8,
    catalog: &nem_poe2_core::GemCatalog,
) {
    let mut elem = BytesStart::new("Gem");
    if let Some(entry) = catalog.lookup(gem_name) {
        elem.push_attribute(("nameSpec", entry.name.as_str()));
        if !entry.variant_id.is_empty() {
            elem.push_attribute(("variantId", entry.variant_id.as_str()));
        }
        if !entry.granted_effect_id.is_empty() {
            elem.push_attribute(("skillId", entry.granted_effect_id.as_str()));
        }
        if !entry.game_id.is_empty() {
            elem.push_attribute(("gemId", entry.game_id.as_str()));
        }
    } else {
        elem.push_attribute(("nameSpec", gem_name.trim()));
    }
    elem.push_attribute(("level", gem_level.to_string().as_str()));
    elem.push_attribute(("quality", "0"));
    elem.push_attribute(("enabled", "true"));
    let _ = writer.write_event(Event::Empty(elem));
}

/// Selects the 1-based `<Skill>` group index (spanning `bracket.skill_links` followed by
/// `bracket.spirit_gem_entries`) using the single canonical `nem_poe2_core` stage primary
/// skill selector (`Blocker 1`, `N5`).
fn select_main_damage_socket_group(bracket: &LevelBracket) -> usize {
    nem_poe2_core::primary_skill_group_index_of_stage(bracket).unwrap_or(1)
}

fn classify_weapon_text(raw: &str) -> Option<(&'static str, &'static str)> {
    let s = raw.to_ascii_lowercase();
    if s.contains("crossbow")
        || s.contains("dyad")
        || s.contains("bombard")
        || s.contains("forlorn")
        || s.contains("siege crossbow")
    {
        Some(("Crossbows", "Makeshift Crossbow"))
    } else if s.contains("bow")
        || s.contains("shortbow")
        || s.contains("longbow")
        || s.contains("recurve")
        || s.contains("dualstring")
        || s.contains("zealot bow")
        || s.contains("warmonger")
        || s.contains("guardian bow")
    {
        Some(("Bows", "Shortbow"))
    } else if s.contains("dagger")
        || s.contains("kris")
        || s.contains("mail breaker")
        || s.contains("plate piercer")
        || s.contains("belmund")
        || s.contains("shank")
        || s.contains("stiletto")
        || s.contains("dirk")
        || s.contains("knife")
        || s.contains("sai")
        || s.contains("kukri")
    {
        Some(("Daggers", "Glass Shank"))
    } else if s.contains("quarterstaff") {
        Some(("Quarterstaves", "Wrapped Quarterstaff"))
    } else if s.contains("staff") || s.contains("staves") {
        Some(("Staves", "Ashen Staff"))
    } else if s.contains("wand") {
        Some(("Wands", "Withered Wand"))
    } else if s.contains("sceptre") || s.contains("rattling") || s.contains("omen sceptre") {
        Some(("Sceptres", "Rattling Sceptre"))
    } else if s.contains("spear")
        || s.contains("harpoon")
        || s.contains("javelin")
        || s.contains("pike")
        || s.contains("lance")
        || s.contains("tyranny's grip")
    {
        Some(("Spears", "Hardwood Spear"))
    } else if s.contains("mace")
        || s.contains("club")
        || s.contains("hammer")
        || s.contains("maul")
        || s.contains("trenchtimbre")
    {
        Some(("One Hand Maces", "Wooden Club"))
    } else if s.contains("axe") {
        Some(("One Hand Axes", "Dull Hatchet"))
    } else if s.contains("sword") || s.contains("blade") {
        Some(("One Hand Swords", "Shortsword"))
    } else if s.contains("claw") {
        Some(("Claws", "Nailed Fist"))
    } else if s.contains("flail") {
        Some(("Flails", "Splintered Flail"))
    } else {
        None
    }
}

fn fallback_weapon_raw_text(bracket: &LevelBracket, level: u8) -> Option<String> {
    // Check primary weapon_bases entries first, then gear_priorities Weapon recommended_base (`B4`).
    let mut candidates: Vec<&str> = bracket.weapon_bases.iter().map(String::as_str).collect();
    if let Some(gp) = bracket
        .gear_priorities
        .iter()
        .find(|g| g.slot == nem_poe2_core::GearSlot::Weapon)
        && let Some(base) = gp.recommended_base.as_deref()
    {
        candidates.push(base);
    }

    let (item_class, base_name) = candidates.into_iter().find_map(classify_weapon_text)?;

    Some(format!(
        "Item Class: {item_class}\nRarity: Normal\n{base_name}\n--------\nItem Level: {level}"
    ))
}
