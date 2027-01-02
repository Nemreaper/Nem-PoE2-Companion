#!/usr/bin/env python3
"""Deterministic PoE 2 1.0 affix threshold catalog generator for Nem-PoE2-Companion.

Reads pinned upstream PathOfBuildingCommunity/PathOfBuilding-PoE2 `src/Data/`
(`ModItem.lua`, `TradeSiteStats.lua`, and `Bases/*.lua`), verifies exact SHA-256
digests, evaluates `weightKey` strictly first-match-wins per real item base,
enforces pure-over-hybrid exclusion (excluding multi-hash hybrid mods whenever
single-hash pure mods exist for `(stat_id, category_slug)`), encodes all roll
bounds in fixed-point hundredths (`value_scale = 100`), and emits a
deterministic (`compresslevel=9, mtime=0`) gzip archive at
`app/core/data/affix_thresholds_1_0.json.gz`.
"""

from __future__ import annotations

import argparse
from decimal import Decimal
import gzip
import hashlib
import json
from pathlib import Path
import re
import sys
from typing import Any
import urllib.request

UPSTREAM_REPO = "PathOfBuildingCommunity/PathOfBuilding-PoE2"
PINNED_COMMIT = "4565cdc831ca446750b17095cd60c135c72c1a65"
UPSTREAM_RAW_BASE = (
    f"https://raw.githubusercontent.com/{UPSTREAM_REPO}/{PINNED_COMMIT}/src/Data"
)

SCHEMA_VERSION = 1
VALUE_SCALE = 100
GAME_VERSION = "1.0"
MAX_GZIP_BYTES = 64 * 1024

EXPECTED_CORE_SHA256: dict[str, str] = {
    "ModItem.lua": "6d765e23fd7da3b2731c809bfecb1e0ab9af0eb17d6ed855708580a50b2c31a0",
    "TradeSiteStats.lua": "3e9de496002a982f303deed54c8b81dfff1e8f20e5989a9bf991856e7de1cf94",
}

EXPECTED_BASES_SHA256: dict[str, str] = {
    "amulet.lua": "70697fed93e9b6ac8b030613fc6edf79e4f686062416eb735507f621f2a102ac",
    "axe.lua": "067495c8eb372fefbbe797d25aee63cdb4d39865e8c81e801263be304269d66f",
    "belt.lua": "c2067b175363330c04f9f5685165a54fa3d34ce6665b7c145e66134438a620a6",
    "body.lua": "6410daf8521745908ea79a75cc94a334cc4d1ca2eae14f6f2f2c130dc2fe8cb6",
    "boots.lua": "fbea214bef8b4152a8e8e0127be7d3e2e797b84f2e3a8dc00da866aecf82fec3",
    "bow.lua": "17f0e7357d55515142f371b0f9f1951b17d7f3fbc9dba8d9f49216dc5d477ab9",
    "claw.lua": "17667d1c07f18e1cdfd5b56dc4a1b6d97bcddc30638fd8fb08bd191ebaa62661",
    "coin.lua": "dca9c599976f5bcc4559e798962f0bada82b8403ab25f4170425ebdf56aee02c",
    "crossbow.lua": "5903f1b7400cb467776b94e212819eaa0c4d89e27aa4dd18da172526ad8dece2",
    "dagger.lua": "619a9b9a7db58d49c06c655eec2d957007878e917e0a457c613b8ed2774d7382",
    "fishing.lua": "e4f744e3233b9445f86808060b8450185609be3e3f18cf885f7378c1fc5ceb71",
    "flail.lua": "ec3ed36857b3169ec938ffba69c1cab5ba6b541a32be22ac62cd1489625c59fe",
    "flask.lua": "b518820f7a6023452405db48c948905827634c1483d4d01135da725831079968",
    "focus.lua": "c122792d5d2370d86ea8c043e36af4539f2a238237a7dde1b3d2697ae6954d94",
    "gloves.lua": "478910013a974747018530fd8b19511021806884c07b682448a26ba86ff99606",
    "helmet.lua": "075c3e9496c039707f6c80757f19dc625aa6975e83d9397d41c67d6d58f381fc",
    "incursionlimb.lua": "ffb52f08733463480dbcb9f93a9fdaf4ee3bf91ea7f826c45224ad62312d16bb",
    "jewel.lua": "93fe54ff31a9d4984a88733908e96b23bc81f4c8e8fa44fe792ec20a5edcc097",
    "mace.lua": "018460ccf2786d6db87573916d9a3e5af2c61868808fdd54bc83222b05b09f4f",
    "quiver.lua": "f20e11f03b0e3a48bf9f5a47af830f9cb0599633454432b9c95c11dc73a57daa",
    "ring.lua": "60bcd1683763f5da0d8f7a44ca7176678e7228eb2029638e0095d6646f6a687c",
    "sceptre.lua": "dd16f8ceed5cc0b7eaa164caeef5c2298dee1d6ddecc4da769c0e16b88ed0340",
    "shield.lua": "616c54d2a8d37813ff658cfd28f2e0380f0e444497d7c4b7ec30027d52c0fb3e",
    "spear.lua": "36f5364b813cb0e10f411e99f7577079a3fe9c2e4d9a656e137174e5bbd9b791",
    "staff.lua": "a73f7109d2edac1c1c05554eedf5d2c268458b66dcfcf53fedcc28e77513106b",
    "sword.lua": "e2327d3980cbad238996c8d0ea540a83d04d8e742a1b780cd1b3b6efb9b5271b",
    "talisman.lua": "a51280a9cbae096c5881c7dd84dcd1def8cef62819413128ece193b4818f671b",
    "traptool.lua": "9586c2ca8a073fc3a585db3444c44a37a577d63b6e0679bc1660bc96ec161fa8",
    "wand.lua": "6de0dd9862cfc2b40713f29a62b78902f65b99f4e639a81e4ad1668ae6803e8e",
}

POE1_ORIGIN_TAGS: frozenset[str] = frozenset(
    {
        "amulet_elder",
        "amulet_shaper",
        "gloves_elder",
        "gloves_shaper",
        "fishing_rod",
    }
)

FLAT_RANGE_RE = re.compile(
    r"(?:\((\d+(?:\.\d+)?)-(\d+(?:\.\d+)?)\)|(\d+(?:\.\d+)?))"
    r"\s+to\s+"
    r"(?:\((\d+(?:\.\d+)?)-(\d+(?:\.\d+)?)\)|(\d+(?:\.\d+)?))"
)
SINGLE_RANGE_RE = re.compile(r"\((-?\d+(?:\.\d+)?)-(-?\d+(?:\.\d+)?)\)")
SINGLE_NUM_RE = re.compile(r"(?<![A-Za-z0-9_.])(-?\d+(?:\.\d+)?)(?![A-Za-z0-9_.])")


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().lower()


def verify_sha256(label: str, data: bytes, expected: str) -> bytes:
    actual = sha256_bytes(data)
    if actual != expected:
        raise SystemExit(
            f"SHA-256 mismatch for {label}!\n"
            f"  expected: {expected}\n"
            f"  actual:   {actual}"
        )
    return data


def resolve_local_data_dir(pob_dir: Path) -> Path:
    for candidate in (pob_dir / "src" / "Data", pob_dir / "Data", pob_dir):
        if (candidate / "ModItem.lua").is_file() and (candidate / "Bases").is_dir():
            return candidate
    raise SystemExit(
        f"Error: could not find ModItem.lua and Bases/ under {pob_dir}"
    )


def load_upstream_sources(
    pob_dir: Path | None, download: bool
) -> tuple[str, str, dict[str, str]]:
    if pob_dir is not None and download:
        raise SystemExit("Error: pass either --pob-dir or --download, not both.")
    if pob_dir is None and not download:
        raise SystemExit(
            "Error: provide --pob-dir <path>, --download, or standalone --self-check."
        )

    if pob_dir is not None:
        data_dir = resolve_local_data_dir(pob_dir)
        mod_bytes = verify_sha256(
            "ModItem.lua",
            (data_dir / "ModItem.lua").read_bytes(),
            EXPECTED_CORE_SHA256["ModItem.lua"],
        )
        tss_bytes = verify_sha256(
            "TradeSiteStats.lua",
            (data_dir / "TradeSiteStats.lua").read_bytes(),
            EXPECTED_CORE_SHA256["TradeSiteStats.lua"],
        )
        bases_texts: dict[str, str] = {}
        for name, expected in sorted(EXPECTED_BASES_SHA256.items()):
            raw = verify_sha256(
                f"Bases/{name}",
                (data_dir / "Bases" / name).read_bytes(),
                expected,
            )
            bases_texts[name] = raw.decode("utf-8")
        return mod_bytes.decode("utf-8"), tss_bytes.decode("utf-8"), bases_texts

    def fetch(rel_path: str, expected: str) -> bytes:
        url = f"{UPSTREAM_RAW_BASE}/{rel_path}"
        req = urllib.request.Request(url, headers={"User-Agent": "Nem-PoE2-Companion"})
        with urllib.request.urlopen(req, timeout=60) as resp:
            raw = resp.read()
        return verify_sha256(rel_path, raw, expected)

    mod_text = fetch("ModItem.lua", EXPECTED_CORE_SHA256["ModItem.lua"]).decode("utf-8")
    tss_text = fetch(
        "TradeSiteStats.lua", EXPECTED_CORE_SHA256["TradeSiteStats.lua"]
    ).decode("utf-8")
    bases_texts = {}
    for name, expected in sorted(EXPECTED_BASES_SHA256.items()):
        bases_texts[name] = fetch(f"Bases/{name}", expected).decode("utf-8")
    return mod_text, tss_text, bases_texts


def to_scaled_x100(num_str: str) -> int:
    return int((Decimal(num_str) * VALUE_SCALE).to_integral_value())


def parse_trade_categories_from_bases(
    bases_texts: dict[str, str],
) -> dict[str, list[frozenset[str]]]:
    cat_sets: dict[str, set[frozenset[str]]] = {}
    for _filename, text in sorted(bases_texts.items()):
        for match in re.finditer(
            r'itemBases\["([^"]+)"\]\s*=\s*\{(.*?)\n\}', text, re.S
        ):
            body = match.group(2)
            if re.search(r"\bhidden\s*=\s*true\b", body):
                continue
            tm = re.search(r'\btype\s*=\s*"([^"]+)"', body)
            stm = re.search(r'\bsubType\s*=\s*"([^"]+)"', body)
            tgm = re.search(r"\btags\s*=\s*\{([^}]*)\}", body)
            if not tm or not tgm:
                continue
            btype = tm.group(1)
            subtype = stm.group(1) if stm else ""
            raw_tags = set(re.findall(r"([a-zA-Z0-9_]+)\s*=\s*true", tgm.group(1)))
            if "demigods" in raw_tags or "fishing_rod" in raw_tags:
                continue
            # Exclude Grasping Mail (Breach ring-mod special body armour) from normal chests.
            if btype == "Body Armour" and "ring" in raw_tags:
                continue

            clean_tags = frozenset(
                t
                for t in raw_tags
                if t not in POE1_ORIGIN_TAGS and t not in ("not_for_sale", "demigods")
            )
            slugs: list[str] = []
            if btype == "Helmet":
                slugs = ["armour.helmet"]
            elif btype == "Body Armour":
                slugs = ["armour.chest"]
            elif btype == "Gloves":
                slugs = ["armour.gloves"]
            elif btype == "Boots":
                slugs = ["armour.boots"]
            elif btype == "Quiver":
                slugs = ["armour.quiver"]
            elif btype == "Focus":
                slugs = ["armour.focus"]
            elif btype == "Shield":
                slugs = ["armour.shield"]
                if "str_shield" in clean_tags:
                    slugs.append("armour.towershield")
                if "buckler" in clean_tags:
                    slugs.append("armour.buckler")
                if "crest" in clean_tags:
                    slugs.append("armour.crestshield")
                if "targe" in clean_tags:
                    slugs.append("armour.targe")
            elif btype == "Amulet":
                slugs = ["accessory.amulet"]
            elif btype == "Ring":
                slugs = ["accessory.ring"]
            elif btype == "Belt":
                slugs = ["accessory.belt"]
            elif btype == "Bow":
                slugs = ["weapon.bow"]
            elif btype == "Crossbow":
                slugs = ["weapon.crossbow"]
            elif btype == "Claw":
                slugs = ["weapon.claw"]
            elif btype == "Dagger":
                slugs = ["weapon.dagger"]
            elif btype == "One Hand Sword":
                slugs = ["weapon.onesword"]
            elif btype == "Two Hand Sword":
                slugs = ["weapon.twosword"]
            elif btype == "One Hand Axe":
                slugs = ["weapon.oneaxe"]
            elif btype == "Two Hand Axe":
                slugs = ["weapon.twoaxe"]
            elif btype == "One Hand Mace":
                slugs = ["weapon.onemace"]
            elif btype == "Two Hand Mace":
                slugs = ["weapon.twomace"]
            elif btype == "Staff":
                slugs = ["weapon.warstaff"] if subtype == "Warstaff" else ["weapon.staff"]
            elif btype == "Wand":
                slugs = ["weapon.wand"]
            elif btype == "Sceptre":
                slugs = ["weapon.sceptre"]
            elif btype == "Spear":
                slugs = ["weapon.spear"]
            elif btype == "Flail":
                slugs = ["weapon.flail"]
            elif btype == "Talisman":
                slugs = ["weapon.talisman"]
            elif btype == "Trap":
                slugs = ["weapon.trap"]
            elif btype == "Flask":
                if subtype == "Life":
                    slugs = ["flask.life"]
                elif subtype == "Mana":
                    slugs = ["flask.mana"]
            elif btype == "Charm":
                slugs = ["flask.charm"]

            for slug in slugs:
                cat_sets.setdefault(slug, set()).add(clean_tags)

    return {
        slug: sorted(tag_sets, key=lambda ts: sorted(ts))
        for slug, tag_sets in sorted(cat_sets.items())
    }


def parse_mod_roll_bounds(stat_text: str) -> tuple[str, int, int]:
    """Parses PoB2 mod line text into `(kind, min_x100, max_x100)`."""
    fm = FLAT_RANGE_RE.search(stat_text)
    if fm:
        low_s = fm.group(1) or fm.group(3)
        high_s = fm.group(5) or fm.group(6)
        assert low_s is not None and high_s is not None
        low = to_scaled_x100(low_s)
        high = to_scaled_x100(high_s)
        return ("flat_range", min(low, high), max(low, high))

    rm = SINGLE_RANGE_RE.search(stat_text)
    if rm:
        a = to_scaled_x100(rm.group(1))
        b = to_scaled_x100(rm.group(2))
        return ("continuous", min(a, b), max(a, b))

    sm = SINGLE_NUM_RE.search(stat_text)
    if sm:
        v = to_scaled_x100(sm.group(1))
        return ("discrete", v, v)

    # Boolean or singular-count mods (e.g. "Bow Attacks fire an additional Arrow").
    return ("discrete", VALUE_SCALE, VALUE_SCALE)


def mod_rolls_on_base_tags(
    weight_keys: list[str], weight_vals: list[int], base_tags: frozenset[str]
) -> bool:
    """Strict first-match-wins PoE 2 `weightKey` evaluator (ignores PoE 1 origin tags)."""
    for key, val in zip(weight_keys, weight_vals):
        if key in POE1_ORIGIN_TAGS:
            continue
        if key in base_tags:
            return val > 0
    return False


def build_affix_thresholds_payload(
    mod_text: str, tss_text: str, bases_texts: dict[str, str]
) -> dict[str, Any]:
    valid_explicit_ids = set(
        re.findall(r'\["id"\]\s*=\s*"(explicit\.stat_\d+)"', tss_text)
    )
    categories = parse_trade_categories_from_bases(bases_texts)

    # (stat_id, category_slug) -> list of (is_pure, group, gen, kind, min_x100, max_x100, ilvl)
    collected: dict[tuple[str, str], list[tuple[bool, str, str, str, int, int, int]]] = {}

    for line in mod_text.splitlines():
        s = line.strip()
        if not s.startswith('["'):
            continue
        tm = re.search(r'\btype\s*=\s*"([^"]+)"', s)
        if not tm or tm.group(1) not in ("Prefix", "Suffix"):
            continue
        gen = tm.group(1).lower()
        lm = re.search(r"\blevel\s*=\s*(\d+)", s)
        gm = re.search(r'\bgroup\s*=\s*"([^"]+)"', s)
        wkm = re.search(r"\bweightKey\s*=\s*\{([^}]*)\}", s)
        wvm = re.search(r"\bweightVal\s*=\s*\{([^}]*)\}", s)
        thm = re.search(r"\btradeHashes\s*=\s*\{(.+)\}\s*\},?$", s)
        if not (lm and gm and wkm and wvm and thm):
            continue

        ilvl = int(lm.group(1))
        group = gm.group(1)
        weight_keys = re.findall(r'"([^"]+)"', wkm.group(1))
        weight_vals = [int(x) for x in re.findall(r"-?\d+", wvm.group(1))]
        if len(weight_keys) != len(weight_vals):
            continue
        hashes = re.findall(r'\[(\d+)\]\s*=\s*\{\s*"([^"]+)"', thm.group(1))
        if not hashes:
            continue
        is_pure = len(hashes) == 1

        for slug, base_tag_sets in categories.items():
            if not any(
                mod_rolls_on_base_tags(weight_keys, weight_vals, bt)
                for bt in base_tag_sets
            ):
                continue
            for hash_num, stat_text in hashes:
                stat_id = f"explicit.stat_{hash_num}"
                if stat_id not in valid_explicit_ids:
                    continue
                kind, mn, mx = parse_mod_roll_bounds(stat_text)
                collected.setdefault((stat_id, slug), []).append(
                    (is_pure, group, gen, kind, mn, mx, ilvl)
                )

    entries: dict[str, dict[str, Any]] = {}
    for (stat_id, slug), rows in sorted(collected.items()):
        # Pure-over-hybrid exclusion (F8): exclude multi-hash hybrids whenever any pure mod exists.
        pure_rows = [r for r in rows if r[0]]
        if pure_rows:
            chosen = pure_rows
        else:
            by_group: dict[str, list[tuple[bool, str, str, str, int, int, int]]] = {}
            for row in rows:
                by_group.setdefault(row[1], []).append(row)
            best_group = max(
                by_group.items(),
                key=lambda kv: (max(r[5] for r in kv[1]), len(kv[1]), kv[0]),
            )
            chosen = best_group[1]

        tier_map: dict[tuple[int, int], int] = {}
        for _, _, _gen, _kind, mn, mx, ilvl in chosen:
            prev = tier_map.get((mn, mx))
            if prev is None or ilvl < prev:
                tier_map[(mn, mx)] = ilvl

        tiers = sorted(
            [[mn, mx, ilvl] for (mn, mx), ilvl in tier_map.items()],
            key=lambda t: (t[2], t[0], t[1]),
        )
        gen_val = chosen[0][2]
        kinds = {r[3] for r in chosen}
        if "flat_range" in kinds:
            slot_kind = "flat_range"
        elif all(t[0] == t[1] for t in tiers):
            slot_kind = "discrete"
        else:
            slot_kind = "continuous"

        entry = entries.setdefault(stat_id, {"kind": slot_kind, "slots": {}})
        if slot_kind == "flat_range":
            entry["kind"] = "flat_range"
        elif slot_kind == "continuous" and entry["kind"] == "discrete":
            entry["kind"] = "continuous"
        entry["slots"][slug] = {"gen": gen_val, "tiers": tiers}

    return {
        "schema_version": SCHEMA_VERSION,
        "value_scale": VALUE_SCALE,
        "game_version": GAME_VERSION,
        "pob2_commit": PINNED_COMMIT,
        "entries": entries,
    }


def min_req_lvl_for_ilvl(min_ilvl: int) -> int:
    return (min_ilvl * 4) // 5


def compute_continuous_recommended_min_x100(
    tiers: list[list[int]], clvl: int
) -> int | None:
    unlocked = [t for t in tiers if min_req_lvl_for_ilvl(t[2]) <= clvl]
    if len(unlocked) < 2:
        return None
    available_min = min(t[0] for t in unlocked)
    second_highest = sorted(unlocked, key=lambda t: (t[1], t[0], t[2]))[-2]
    rec = second_highest[0]
    if rec % VALUE_SCALE == 0 and rec >= 1000:
        floored = (rec // 500) * 500
        if floored >= available_min:
            rec = floored
    return rec


def run_self_checks(payload: dict[str, Any]) -> None:
    assert payload.get("schema_version") == SCHEMA_VERSION, "schema_version mismatch"
    assert payload.get("value_scale") == VALUE_SCALE, "value_scale mismatch"
    assert payload.get("pob2_commit") == PINNED_COMMIT, "pob2_commit mismatch"
    entries = payload["entries"]

    # Check 1: Bow Attack Speed (first-match-wins weightKey stops at ilvl 37, 17-19%, NOT 28%).
    bow_as = entries["explicit.stat_210067635"]["slots"]["weapon.bow"]["tiers"]
    max_bow_as = max(bow_as, key=lambda t: t[1])
    assert max_bow_as == [1700, 1900, 37], (
        f"Check 1 failed: expected Bow Attack Speed max tier [1700, 1900, 37], got {max_bow_as}"
    )
    assert min_req_lvl_for_ilvl(37) == 29

    # Check 2: Boots % increased Evasion Rating (pure-over-hybrid exclusion -> 55% at Lv 45).
    boots_ev = entries["explicit.stat_124859000"]["slots"]["armour.boots"]["tiers"]
    expected_prefix = [
        [1500, 2600, 2],
        [2700, 4200, 16],
        [4300, 5500, 33],
        [5600, 6700, 46],
        [6800, 7900, 54],
    ]
    assert boots_ev[:5] == expected_prefix, (
        f"Check 2 failed: expected Boots %EV pure tiers {expected_prefix}, got {boots_ev[:5]}"
    )
    rec_ev_lv45 = compute_continuous_recommended_min_x100(boots_ev, 45)
    assert rec_ev_lv45 == 5500, (
        f"Check 2 failed: expected Boots %EV recommended_min=5500 at Lv 45, got {rec_ev_lv45}"
    )

    # Check 3: Boots Movement Speed tiers (10-35% at ilvl 1, 16, 33, 46, 65, 82).
    boots_ms_entry = entries["explicit.stat_2250533757"]
    assert boots_ms_entry["kind"] == "discrete", (
        f"Check 3 failed: expected discrete MS kind, got {boots_ms_entry['kind']}"
    )
    boots_ms = boots_ms_entry["slots"]["armour.boots"]["tiers"]
    expected_ms = [
        [1000, 1000, 1],
        [1500, 1500, 16],
        [2000, 2000, 33],
        [2500, 2500, 46],
        [3000, 3000, 65],
        [3500, 3500, 82],
    ]
    assert boots_ms == expected_ms, (
        f"Check 3 failed: expected Boots MS tiers {expected_ms}, got {boots_ms}"
    )

    # Check 4: Amulet +Projectile Skills (100/200/300 at ilvl 5, 41, 75).
    amulet_proj = entries["explicit.stat_1202301673"]["slots"]["accessory.amulet"]["tiers"]
    expected_proj = [[100, 100, 5], [200, 200, 41], [300, 300, 75]]
    assert amulet_proj == expected_proj, (
        f"Check 4 failed: expected Amulet +Projectile tiers {expected_proj}, got {amulet_proj}"
    )

    # Check 5: Decimal precision (LifeRegeneration 29.1-33, LifeLeech 9-9.9, BeltFlaskChargeGeneration 0.3-0.35 & 0.57-0.62).
    life_regen_chest = entries["explicit.stat_3325883026"]["slots"]["armour.chest"]["tiers"]
    assert [2910, 3300, 75] in life_regen_chest, (
        f"Check 5 failed: LifeRegeneration [2910, 3300, 75] missing from {life_regen_chest}"
    )
    life_leech_gloves = entries["explicit.stat_2557965901"]["slots"]["armour.gloves"]["tiers"]
    assert [900, 990, 65] in life_leech_gloves, (
        f"Check 5 failed: LifeLeech [900, 990, 65] missing from {life_leech_gloves}"
    )
    belt_flask = entries["explicit.stat_731781020"]["slots"]["accessory.belt"]["tiers"]
    assert [30, 35, 1] in belt_flask and [57, 62, 75] in belt_flask, (
        f"Check 5 failed: BeltFlaskChargeGeneration decimals missing from {belt_flask}"
    )

    print(
        "Self-check PASSED (5/5): "
        "Bow Attack Speed [1700..1900 @ ilvl 37], "
        "Boots pure %EV [rec=5500 @ Lv 45], "
        "Boots MS [1000..3500], "
        "Amulet +Projectile [100/200/300 @ ilvl 5/41/75], "
        "Decimals [29.1-33, 9-9.9, 0.3-0.35, 0.57-0.62]."
    )


def write_deterministic_gzip(payload: dict[str, Any], out_path: Path) -> int:
    json_bytes = json.dumps(
        payload, ensure_ascii=True, separators=(",", ":"), sort_keys=True
    ).encode("utf-8")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("wb") as raw_fh:
        with gzip.GzipFile(
            filename="", mode="wb", fileobj=raw_fh, compresslevel=9, mtime=0
        ) as gz:
            gz.write(json_bytes)
    size = out_path.stat().st_size
    if size > MAX_GZIP_BYTES:
        raise SystemExit(
            f"Output {out_path} is {size} bytes, exceeding budget of {MAX_GZIP_BYTES} bytes."
        )
    return size


def main(argv: list[str] | None = None) -> int:
    repo_root = Path(__file__).resolve().parent.parent
    default_out = repo_root / "app" / "core" / "data" / "affix_thresholds_1_0.json.gz"

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--pob-dir",
        type=Path,
        default=None,
        help="Path to local pinned PathOfBuilding-PoE2 directory containing src/Data/",
    )
    parser.add_argument(
        "--download",
        action="store_true",
        help="Fetch pinned src/Data files directly from GitHub and verify SHA-256",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=default_out,
        help=f"Output gzip path (default: {default_out})",
    )
    parser.add_argument(
        "--self-check",
        action="store_true",
        help="Run all 5 built-in self-checks (standalone on --output if no source flag passed)",
    )
    args = parser.parse_args(argv)

    if args.self_check and args.pob_dir is None and not args.download:
        if not args.output.is_file():
            raise SystemExit(
                f"Error: {args.output} does not exist. Run with --download or --pob-dir first."
            )
        with gzip.open(args.output, "rb") as gz:
            payload = json.loads(gz.read().decode("utf-8"))
        run_self_checks(payload)
        return 0

    mod_text, tss_text, bases_texts = load_upstream_sources(args.pob_dir, args.download)
    payload = build_affix_thresholds_payload(mod_text, tss_text, bases_texts)
    run_self_checks(payload)
    gz_size = write_deterministic_gzip(payload, args.output)
    print(
        f"Generated {args.output}: {gz_size} bytes ({gz_size / 1024:.1f} KiB), "
        f"{len(payload['entries'])} explicit stat entries, "
        f"sha256={sha256_bytes(args.output.read_bytes())}."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
