//! Pure, deterministic PoE 2 stash & vendor upgrade regex builder.
//!
//! Converts a [`GearSlotPriority`] (`recommended_base`, `ranked_stats`,
//! `leveling_unique`) plus a [`SlotRegexSelection`] into a valid,
//! case-insensitive PoE 2 search-box regex string strictly `<= 250` Unicode
//! scalar values (`POE2_REGEX_MAX_CHARS`).
//!
//! 100% GGG ToS safe: pure local string transformation with zero game-memory
//! access, zero automation, and zero network calls.

use crate::model::GearSlotPriority;

/// Hard PoE 2 stash & vendor search-box character limit.
pub const POE2_REGEX_MAX_CHARS: usize = 250;

/// Match combination mode for generated PoE 2 stash/vendor search strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegexMatchMode {
    /// Broad vendor/stash scanning (`OR` via `|`): lights up any item matching
    /// any selected token. Default for effortless campaign & map scanning.
    #[default]
    Any,
    /// Stricter upgrade filtering (`AND` via space-separated clauses): lights
    /// up items matching every selected clause.
    All,
}

impl RegexMatchMode {
    pub fn label(self) -> &'static str {
        match self {
            RegexMatchMode::Any => "Any (OR)",
            RegexMatchMode::All => "All (AND)",
        }
    }
}

/// User toggle state for building a per-slot PoE 2 upgrade search regex.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SlotRegexSelection {
    pub include_base: bool,
    pub selected_stat_indices: Vec<usize>,
    pub include_unique: bool,
    pub mode: RegexMatchMode,
}

impl SlotRegexSelection {
    /// Populates sensible defaults for a clicked gear slot:
    /// - All `ranked_stats` checked by default (preserving rank order).
    /// - `include_base` and `include_unique` default to `false` unless the slot
    ///   has no `ranked_stats`, in which case base (or unique) is enabled so
    ///   the builder still yields a ready-to-paste regex.
    pub fn default_for_slot(priority: &GearSlotPriority) -> Self {
        Self::default_for_slot_with_mode(priority, RegexMatchMode::Any)
    }

    /// Same as [`Self::default_for_slot`] while preserving a chosen [`RegexMatchMode`].
    pub fn default_for_slot_with_mode(priority: &GearSlotPriority, mode: RegexMatchMode) -> Self {
        let selected_stat_indices: Vec<usize> = (0..priority.ranked_stats.len()).collect();
        let has_stats = !selected_stat_indices.is_empty();
        let include_base = !has_stats && priority.recommended_base.is_some();
        let include_unique = !has_stats && !include_base && priority.leveling_unique.is_some();
        Self {
            include_base,
            selected_stat_indices,
            include_unique,
            mode,
        }
    }

    pub fn is_stat_selected(&self, index: usize) -> bool {
        self.selected_stat_indices.contains(&index)
    }

    /// Toggles `index` in `selected_stat_indices`, keeping indices sorted and
    /// deduplicated so priority order (`#1`..`#N`) stays deterministic.
    pub fn toggle_stat(&mut self, index: usize) {
        if let Some(pos) = self.selected_stat_indices.iter().position(|&i| i == index) {
            self.selected_stat_indices.remove(pos);
        } else {
            self.selected_stat_indices.push(index);
            self.selected_stat_indices.sort_unstable();
            self.selected_stat_indices.dedup();
        }
    }
}

/// Result of generating a slot regex string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltSlotRegex {
    pub regex: String,
    pub char_count: usize,
    pub was_truncated: bool,
    pub included_count: usize,
    pub dropped_count: usize,
    pub tokens: Vec<String>,
}

/// Live validation summary for any generated or manually edited PoE 2 regex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegexValidation {
    pub char_count: usize,
    pub max_chars: usize,
    pub exceeds_limit: bool,
    pub has_unbalanced_quotes: bool,
}

/// Counts Unicode scalar values and checks PoE 2's 250-char limit and quote
/// balance on any regex string (including live user edits) without modifying it.
pub fn validate_poe2_regex(input: &str) -> RegexValidation {
    let char_count = input.chars().count();
    let mut unescaped_quotes = 0usize;
    let mut consecutive_backslashes = 0usize;
    for ch in input.chars() {
        match ch {
            '\\' => consecutive_backslashes += 1,
            '"' => {
                if consecutive_backslashes.is_multiple_of(2) {
                    unescaped_quotes += 1;
                }
                consecutive_backslashes = 0;
            }
            _ => consecutive_backslashes = 0,
        }
    }
    RegexValidation {
        char_count,
        max_chars: POE2_REGEX_MAX_CHARS,
        exceeds_limit: char_count > POE2_REGEX_MAX_CHARS,
        has_unbalanced_quotes: !unescaped_quotes.is_multiple_of(2),
    }
}

/// Escapes regex metacharacters, drops control characters, strips double
/// quotes, and strips leading PoE 2 negation `!` operators so arbitrary
/// imported `.build` / PoB2 text never emits broken regex syntax, unbalanced
/// quotes, or accidental negated searches.
pub fn sanitize_literal_token(raw: &str) -> String {
    let cleaned_chars: String = raw
        .chars()
        .filter_map(|ch| {
            if ch == '"' || matches!(ch, '\t' | '\n' | '\r') {
                Some(' ')
            } else if ch.is_control() {
                None
            } else {
                Some(ch)
            }
        })
        .collect();
    let collapsed = collapse_whitespace(&cleaned_chars);
    let trimmed = collapsed
        .trim_start_matches(|c: char| c == '!' || c.is_whitespace())
        .to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut escaped = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if is_regex_metachar(ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn is_regex_metachar(ch: char) -> bool {
    matches!(
        ch,
        '\\' | '(' | ')' | '[' | ']' | '{' | '}' | '+' | '*' | '?' | '^' | '$' | '.' | '|'
    )
}

fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() && !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Strips balanced parenthetical tags such as `(Dex Base)`, `(Str/Int Base)`,
/// `(local)`, `(Weapon 2 Swap)` without dropping text on unbalanced `(`.
fn strip_balanced_parentheticals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' {
            // Find matching closing ')'; only strip if cleanly closed.
            let mut depth = 1usize;
            let mut j = i + 1;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 {
                out.push(' ');
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    collapse_whitespace(&out)
}

/// Strips leading annotation tags such as `[Required]`, `[Optional]`,
/// `(Mandatory)`, `(Implicit)`, and leading `Pseudo `.
fn strip_stat_annotations(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let before = s;
        for prefix in [
            "[required]",
            "[optional]",
            "[mandatory]",
            "[implicit]",
            "(required)",
            "(optional)",
            "(mandatory)",
            "(implicit)",
        ] {
            if s.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
            {
                s = s.get(prefix.len()..).unwrap_or("").trim_start();
            }
        }
        if s == before {
            break;
        }
    }

    // Strip trailing balanced parenthetical annotations like (local), (global), (implicit), (mandatory).
    let mut owned = s.trim_end().to_string();
    loop {
        let mut new_len = None;
        for suffix in [
            "(local)",
            "(global)",
            "(implicit)",
            "(mandatory)",
            "(optional)",
            "(required)",
        ] {
            let start = owned.len().saturating_sub(suffix.len());
            if owned.len() >= suffix.len()
                && owned
                    .get(start..)
                    .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
            {
                new_len = Some(start);
                break;
            }
        }
        if let Some(len) = new_len {
            owned.truncate(len);
            owned = owned.trim_end().to_string();
        } else {
            break;
        }
    }

    // Strip leading "Pseudo " trade-filter prefix.
    if owned
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case("pseudo "))
    {
        owned = owned.get(7..).unwrap_or("").trim_start().to_string();
    }

    collapse_whitespace(&owned)
}

fn is_bare_item_class_token(tok: &str) -> bool {
    matches!(
        tok,
        "ring"
            | "amulet"
            | "belt"
            | "boots"
            | "gloves"
            | "helmet"
            | "helm"
            | "body armour"
            | "shield"
            | "buckler"
            | "focus"
            | "quiver"
            | "bow"
            | "crossbow"
            | "dagger"
            | "sceptre"
            | "spear"
            | "wand"
            | "staff"
            | "quarterstaff"
            | "mace"
            | "flail"
            | "sword"
            | "axe"
            | "claw"
            | "weapon"
    )
}

/// Converts a slot's `recommended_base` hint (e.g. `"Drakeskin Boots (Dex Base)"`,
/// `"Prismatic Ring / Amethyst Ring"`, `"Rattling Sceptre (Weapon 2 Swap)"`)
/// into one or more clean PoE 2 tooltip tokens.
pub fn base_hint_to_tokens(base_hint: &str) -> Vec<String> {
    let without_parens = strip_balanced_parentheticals(base_hint);
    let rm_prefix = "runemastered ";
    let mut tokens = Vec::new();
    for part in without_parens.split('/') {
        let mut cleaned = collapse_whitespace(part);
        // Strip Maxroll prefix "Runemastered " so the base matches both normal and Runemastered spears.
        if cleaned.len() > rm_prefix.len()
            && cleaned
                .get(..rm_prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(rm_prefix))
        {
            cleaned = cleaned
                .get(rm_prefix.len()..)
                .unwrap_or("")
                .trim()
                .to_string();
        }
        let tok = sanitize_literal_token(&cleaned);
        if !tok.is_empty() && !tokens.contains(&tok) {
            tokens.push(tok);
        }
    }
    if tokens.iter().any(|t| !is_bare_item_class_token(t)) {
        tokens.retain(|t| !is_bare_item_class_token(t));
    }
    tokens
}

/// Converts a slot's `leveling_unique` callout (e.g. `"Belmund's Bane"`) into a
/// clean PoE 2 tooltip token.
pub fn unique_callout_to_token(unique_name: &str) -> Option<String> {
    let without_parens = strip_balanced_parentheticals(unique_name);
    let tok = sanitize_literal_token(&without_parens);
    if tok.is_empty() { None } else { Some(tok) }
}

/// Maps a gear-priority stat phrase from any bundled or imported build into a
/// compact, accurate PoE 2 item-tooltip regex token.
pub fn stat_phrase_to_token(raw_stat: &str) -> Option<String> {
    let cleaned = strip_stat_annotations(raw_stat);
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();

    // 1. Presence & Ally aura mods (must run before generic damage/speed/crit rules).
    if lower.contains("presence") {
        if lower.contains("area of effect") {
            return Some("presence area".to_string());
        }
        if lower.contains("extra chaos") {
            return Some("presence.*extra chaos".to_string());
        }
        if lower.contains("cold damage") {
            return Some("presence.*cold damage".to_string());
        }
        if lower.contains("fire damage") {
            return Some("presence.*fire damage".to_string());
        }
        if lower.contains("lightning damage") {
            return Some("presence.*lightning damage".to_string());
        }
        if lower.contains("physical damage") {
            return Some("presence.*physical damage".to_string());
        }
        if lower.contains("attack speed") {
            return Some("presence.*attack speed".to_string());
        }
        if lower.contains("critical damage") {
            return Some("presence.*critical damage".to_string());
        }
        if lower.contains("critical hit") || lower.contains("critical strike") {
            return Some("presence.*critical".to_string());
        }
        if lower.contains("increased damage") {
            return Some("presence.*increased damage".to_string());
        }
        return Some("in your presence".to_string());
    }

    // 2. Minion mods (must run before generic life/resist/crit/speed/skill-level rules).
    if lower.contains("minion") {
        if lower.contains("level of") && lower.contains("skill") {
            return Some("minion skills".to_string());
        }
        if lower.contains("melee splash") {
            return Some("melee splash".to_string());
        }
        if lower.contains("maximum life") {
            return Some("minions.*maximum life".to_string());
        }
        if lower.contains("resistance") {
            return Some("minions.*resistance".to_string());
        }
        if lower.contains("attack and cast speed") {
            return Some("minions.*attack and cast speed".to_string());
        }
        if lower.contains("attack speed") {
            return Some("minions.*attack speed".to_string());
        }
        if lower.contains("critical damage") {
            return Some("minions.*critical damage".to_string());
        }
        if lower.contains("critical hit") || lower.contains("critical strike") {
            return Some("minions.*critical hit".to_string());
        }
        if lower.contains("deal") && lower.contains("damage") {
            return Some("minions deal".to_string());
        }
        return Some("minion".to_string());
    }

    // 3. +Level of Skills mods.
    if lower.contains("to level of") && lower.contains("skill") {
        if lower.contains("projectile") {
            return Some("projectile skills".to_string());
        }
        if lower.contains("melee") {
            return Some("melee skills".to_string());
        }
        if lower.contains("spell") {
            return Some("spell skills".to_string());
        }
        if lower.contains("attack") {
            return Some("attack skills".to_string());
        }
        if lower.contains("cold") {
            return Some("cold skills".to_string());
        }
        if lower.contains("fire") {
            return Some("fire skills".to_string());
        }
        if lower.contains("lightning") {
            return Some("lightning skills".to_string());
        }
        if lower.contains("chaos") {
            return Some("chaos skills".to_string());
        }
        if lower.contains("physical") {
            return Some("physical skills".to_string());
        }
        if lower.contains("occult") {
            return Some("occult skills".to_string());
        }
        return Some("all .* skills".to_string());
    }

    // 4. Special unique/mechanic lines present across the 21 bundled brackets.
    if lower.contains("runemastered") {
        return Some("runemastered".to_string());
    }
    if lower.contains("mage's legacy") || lower.contains("mage's legacies") {
        return Some("mage's legacy".to_string());
    }
    if lower.contains("archon of undeath") {
        return Some("archon of undeath".to_string());
    }
    if lower.contains("corrupted blood") {
        return Some("corrupted blood".to_string());
    }
    if lower.contains("culling strike") {
        return Some("culling strike".to_string());
    }
    if lower.contains("impale") {
        return Some("impale".to_string());
    }
    if lower.contains("deflection") {
        return Some("deflection".to_string());
    }
    if lower.contains("recouped as energy shield") {
        return Some("recouped as energy shield".to_string());
    }
    if lower.contains("recouped as life") {
        return Some("recouped as life".to_string());
    }
    if lower.contains("recouped as mana") {
        return Some("recouped as mana".to_string());
    }
    if lower.contains("immune to chill") {
        return Some("immune to chill".to_string());
    }
    if lower.contains("chill duration") {
        return Some("chill duration".to_string());
    }
    if lower.contains("charm effect") {
        return Some("charm effect".to_string());
    }
    if lower.contains("flask life recovery") {
        return Some("flask life recovery".to_string());
    }
    if lower.contains("additional arrow") {
        return Some("additional arrow".to_string());
    }
    if lower.contains("damage with bow skills") {
        return Some("bow skills".to_string());
    }
    if lower.contains("maximum darkness") {
        return Some("maximum darkness".to_string());
    }
    if lower.starts_with("allocates") {
        return Some("allocates".to_string());
    }

    // 5. Movement Speed.
    if lower.contains("movement speed") || lower.contains("movespeed") {
        return Some("movement speed".to_string());
    }

    // 6. Spirit.
    if lower.contains("spirit") {
        return Some("spirit".to_string());
    }

    // 7. Resistances.
    if lower.contains("resistance") {
        if lower.contains("chaos resistance") {
            return Some("chaos resistance".to_string());
        }
        if lower.contains("cold resistance") {
            return Some("cold resistance".to_string());
        }
        if lower.contains("fire resistance") {
            return Some("fire resistance".to_string());
        }
        if lower.contains("lightning resistance") {
            return Some("lightning resistance".to_string());
        }
        if lower.contains("elemental resistance") {
            return Some("(cold|fire|light|elemental).*resist".to_string());
        }
        return Some("resistance".to_string());
    }

    // 8. Defenses: Armour / Evasion / Energy Shield / Block.
    if lower.contains("armour, evasion and energy shield") {
        return Some("armour, evasion and energy shield".to_string());
    }
    if lower.contains("evasion and energy shield") {
        return Some("evasion and energy shield".to_string());
    }
    if lower.contains("armour and energy shield") {
        return Some("armour and energy shield".to_string());
    }
    if lower.contains("armour and evasion") {
        return Some("armour and evasion".to_string());
    }
    if lower.contains("energy shield") {
        return Some("energy shield".to_string());
    }
    if lower.contains("evasion") {
        return Some("evasion".to_string());
    }
    if lower.contains("armour") {
        return Some("armour".to_string());
    }
    if lower.contains("block chance") {
        return Some("block chance".to_string());
    }

    // 9. Life & Mana.
    if lower.contains("maximum life") {
        if lower.contains("increased maximum life") {
            return Some("maximum life".to_string());
        }
        return Some("to maximum life".to_string());
    }
    if lower.contains("life regeneration") {
        return Some("life regeneration".to_string());
    }
    if lower.contains("regenerate") && lower.contains("life") {
        return Some("regenerate.*life".to_string());
    }
    if lower.contains("mana per enemy killed") {
        return Some("mana per enemy killed".to_string());
    }
    if lower.contains("maximum mana") {
        if lower.contains("increased maximum mana") {
            return Some("maximum mana".to_string());
        }
        return Some("to maximum mana".to_string());
    }
    if lower.contains("mana regeneration") {
        return Some("mana regeneration".to_string());
    }

    // 10. Critical Strike & Speed.
    if lower.contains("critical damage bonus") {
        return Some("critical damage bonus".to_string());
    }
    if lower.contains("critical hit chance") || lower.contains("critical strike chance") {
        return Some("critical hit chance".to_string());
    }
    if lower.contains("critical") {
        return Some("critical".to_string());
    }
    if lower.contains("attack speed") {
        return Some("attack speed".to_string());
    }
    if lower.contains("cast speed") {
        return Some("cast speed".to_string());
    }

    // 11. Damage types & Maxroll guidance notes.
    if lower.contains("physical or elemental damage added to attacks")
        || lower.contains("damage added to attacks")
    {
        return Some("damage to attacks".to_string());
    }
    if lower.contains("elemental damage with attacks") {
        return Some("elemental damage with attacks".to_string());
    }
    if lower.contains("physical dps") || lower.contains("physical attack damage") {
        return Some("physical damage".to_string());
    }
    if lower.contains("physical damage") {
        return Some("physical damage".to_string());
    }
    if lower.contains("cold damage") {
        return Some("cold damage".to_string());
    }
    if lower.contains("fire damage") {
        return Some("fire damage".to_string());
    }
    if lower.contains("lightning damage") {
        return Some("lightning damage".to_string());
    }
    if lower.contains("chaos damage") {
        return Some("chaos damage".to_string());
    }
    if lower.contains("spell damage") {
        return Some("spell damage".to_string());
    }

    // 12. Accuracy, Rarity, Attributes.
    if lower.contains("accuracy") {
        return Some("accuracy rating".to_string());
    }
    if lower.contains("rarity of items") || lower.contains("item rarity") {
        return Some("rarity of items".to_string());
    }
    if lower.contains("total attributes") {
        return Some("(strength|dexterity|intelligence|all attributes)".to_string());
    }
    if lower.contains("all attributes") {
        return Some("all attributes".to_string());
    }
    let has_str = lower.contains("strength");
    let has_dex = lower.contains("dexterity");
    let has_int = lower.contains("intelligence");
    if has_str || has_dex || has_int {
        let mut attrs = Vec::new();
        if has_str {
            attrs.push("strength");
        }
        if has_dex {
            attrs.push("dexterity");
        }
        if has_int {
            attrs.push("intelligence");
        }
        return Some(attrs.join("|"));
    }

    // 13. Safe fallback for arbitrary/unknown user-imported `.build` stat text.
    fallback_stat_to_token(&cleaned)
}

fn is_numeric_placeholder_word(word: &str) -> bool {
    let trimmed = word.trim_end_matches('!');
    trimmed.is_empty()
        || trimmed
            .chars()
            .all(|c| matches!(c, '#' | '+' | '-' | '%' | '0'..='9' | '.' | '(' | ')'))
}

/// Converts arbitrary imported stat text into a safe regex token:
/// - Leading and trailing numeric placeholders (`+#%`, `#`, `(10-20)%`) are stripped.
/// - Mid-phrase placeholders (`#`, `# to #`) become `.*` wildcards so patterns like
///   `Gain # Life per Enemy Killed` or `Adds # to # Thorns damage` match real PoE 2 tooltips.
/// - Every literal text segment is sanitized and regex-escaped cleanly.
fn fallback_stat_to_token(s: &str) -> Option<String> {
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut segments: Vec<String> = Vec::new();
    let mut current_words: Vec<&str> = Vec::new();
    let mut saw_mid_placeholder = false;

    let mut i = 0;
    while i < words.len() {
        let trimmed = words[i].trim_end_matches('!');
        if is_numeric_placeholder_word(trimmed) {
            if !current_words.is_empty() {
                let literal = sanitize_literal_token(&current_words.join(" "));
                if !literal.is_empty() {
                    segments.push(literal);
                }
                current_words.clear();
                saw_mid_placeholder = true;
            }
            // Collapse range phrases like `# to #` into a single mid-phrase wildcard.
            if i + 2 < words.len()
                && words[i + 1].eq_ignore_ascii_case("to")
                && is_numeric_placeholder_word(words[i + 2].trim_end_matches('!'))
            {
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        current_words.push(trimmed);
        i += 1;
    }

    if !current_words.is_empty() {
        let literal = sanitize_literal_token(&current_words.join(" "));
        if !literal.is_empty() {
            segments.push(literal);
        }
    }

    if segments.is_empty() {
        return None;
    }
    if segments.len() == 1 || !saw_mid_placeholder {
        return Some(segments.join(" "));
    }
    Some(segments.join(" .* "))
}

/// Wraps a PoE 2 search clause in double quotes if and only if it contains
/// whitespace (so PoE 2 treats multi-word phrases and OR groups containing
/// spaces as one atomic clause rather than space-separated AND clauses).
fn format_poe2_clause(clause: &str) -> String {
    if clause.contains(' ') {
        format!("\"{clause}\"")
    } else {
        clause.to_string()
    }
}

/// Builds a valid, `<= 250`-character PoE 2 stash/vendor search regex for the
/// given [`GearSlotPriority`] and [`SlotRegexSelection`].
///
/// Priority order when enforcing the 250-char limit:
/// 1. `leveling_unique` (when `include_unique` is true)
/// 2. `recommended_base` (when `include_base` is true)
/// 3. `ranked_stats` in selected priority order (`#1`, `#2`, ...)
///
/// Trailing lowest-priority tokens/clauses that would push the string over
/// [`POE2_REGEX_MAX_CHARS`] are dropped cleanly (never mid-token and never
/// leaving unbalanced quotes or trailing escapes).
pub fn build_slot_regex(
    priority: &GearSlotPriority,
    selection: &SlotRegexSelection,
) -> BuiltSlotRegex {
    match selection.mode {
        RegexMatchMode::Any => build_any_mode(priority, selection),
        RegexMatchMode::All => build_all_mode(priority, selection),
    }
}

fn collect_ordered_stat_tokens(
    priority: &GearSlotPriority,
    selection: &SlotRegexSelection,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_indices = Vec::new();
    for &idx in &selection.selected_stat_indices {
        if seen_indices.contains(&idx) {
            continue;
        }
        seen_indices.push(idx);
        if let Some(stat) = priority.ranked_stats.get(idx)
            && let Some(tok) = stat_phrase_to_token(stat)
            && !tok.is_empty()
            && !out.contains(&tok)
        {
            out.push(tok);
        }
    }
    out
}

fn build_any_mode(priority: &GearSlotPriority, selection: &SlotRegexSelection) -> BuiltSlotRegex {
    let mut candidates: Vec<String> = Vec::new();
    let mut push_unique = |tok: String| {
        if !tok.is_empty() && !candidates.contains(&tok) {
            candidates.push(tok);
        }
    };

    if selection.include_unique
        && let Some(uniq) = &priority.leveling_unique
        && let Some(tok) = unique_callout_to_token(uniq)
    {
        push_unique(tok);
    }

    if selection.include_base
        && let Some(base) = &priority.recommended_base
    {
        for tok in base_hint_to_tokens(base) {
            push_unique(tok);
        }
    }

    for tok in collect_ordered_stat_tokens(priority, selection) {
        push_unique(tok);
    }

    let mut included: Vec<String> = Vec::new();
    let mut dropped_count = 0usize;
    let mut regex = String::new();

    for cand in candidates {
        let mut trial = included.clone();
        trial.push(cand);
        let joined = trial.join("|");
        let formatted = format_poe2_clause(&joined);
        if formatted.chars().count() <= POE2_REGEX_MAX_CHARS {
            included = trial;
            regex = formatted;
        } else {
            dropped_count += 1;
        }
    }

    let char_count = regex.chars().count();
    BuiltSlotRegex {
        regex,
        char_count,
        was_truncated: dropped_count > 0,
        included_count: included.len(),
        dropped_count,
        tokens: included,
    }
}

fn build_all_mode(priority: &GearSlotPriority, selection: &SlotRegexSelection) -> BuiltSlotRegex {
    let mut clauses: Vec<String> = Vec::new();
    let mut push_unique = |clause: String| {
        if !clause.is_empty() && !clauses.contains(&clause) {
            clauses.push(clause);
        }
    };

    if selection.include_unique
        && let Some(uniq) = &priority.leveling_unique
        && let Some(tok) = unique_callout_to_token(uniq)
    {
        push_unique(tok);
    }

    // Dual bases like "Prismatic Ring / Amethyst Ring" combine into one OR
    // clause ("prismatic ring|amethyst ring") so AND mode still matches either
    // acceptable base alongside all required stats.
    if selection.include_base
        && let Some(base) = &priority.recommended_base
    {
        let base_tokens = base_hint_to_tokens(base);
        if !base_tokens.is_empty() {
            push_unique(base_tokens.join("|"));
        }
    }

    for tok in collect_ordered_stat_tokens(priority, selection) {
        push_unique(tok);
    }

    let mut included: Vec<String> = Vec::new();
    let mut formatted_clauses: Vec<String> = Vec::new();
    let mut dropped_count = 0usize;
    let mut regex = String::new();

    for clause in clauses {
        let formatted_piece = format_poe2_clause(&clause);
        let mut trial_pieces = formatted_clauses.clone();
        trial_pieces.push(formatted_piece);
        let joined = trial_pieces.join(" ");
        if joined.chars().count() <= POE2_REGEX_MAX_CHARS {
            included.push(clause);
            formatted_clauses = trial_pieces;
            regex = joined;
        } else {
            dropped_count += 1;
        }
    }

    let char_count = regex.chars().count();
    BuiltSlotRegex {
        regex,
        char_count,
        was_truncated: dropped_count > 0,
        included_count: included.len(),
        dropped_count,
        tokens: included,
    }
}
