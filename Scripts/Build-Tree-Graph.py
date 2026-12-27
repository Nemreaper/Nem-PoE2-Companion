#!/usr/bin/env python3
"""Deterministic PoE 2 1.0 passive tree graph generator for Nem-PoE2-Companion.

Reads pinned upstream PathOfBuildingCommunity/PathOfBuilding-PoE2
`src/TreeData/1_0/tree.json`, verifies its exact SHA-256 digest, filters
image-only/root/dangling/self-loop entries, computes exact integer world
coordinates using 1-based group indexing (`groups[group - 1]`), preserves
`isSwitchable` per-class/ascendancy overrides and PoB2 curved orbit signs, and
emits a deterministic (`mtime=0`) gzip archive at `app/core/data/tree_1_0.json.gz`.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import math
import sys
import urllib.request
from pathlib import Path
from typing import Any

UPSTREAM_REPO = "PathOfBuildingCommunity/PathOfBuilding-PoE2"
PINNED_COMMIT = "4565cdc831ca446750b17095cd60c135c72c1a65"
UPSTREAM_REL_PATH = "src/TreeData/1_0/tree.json"
EXPECTED_SHA256 = "82e948820506c1334fe60ff70646efa47469d547ce5086428bcad1ade91d2e6f"
UPSTREAM_RAW_URL = (
    f"https://raw.githubusercontent.com/{UPSTREAM_REPO}/{PINNED_COMMIT}/{UPSTREAM_REL_PATH}"
)

I32_MAX = 2_147_483_647
MAX_GZIP_BYTES = 280 * 1024

# Exact verified counts for pinned PoE 2 1.0 tree.json (V2-F1, V2-F7, V2-F10)
EXPECTED_NODE_COUNT = 5023
EXPECTED_EDGE_COUNT = 5720
EXPECTED_CROSS_ASCENDANCY_EDGES = 30
EXPECTED_SWITCHABLE_NODES = 175
EXPECTED_ASCENDANCY_INTERNAL_IDS = 27

# Compact node kind codes shared with app/core/src/tree_graph.rs
KIND_START = 0
KIND_SMALL = 1
KIND_NOTABLE = 2
KIND_KEYSTONE = 3
KIND_JEWEL = 4
KIND_ASCENDANCY = 5


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().lower()


def classify_node_kind(node: dict[str, Any]) -> int:
    if node.get("classesStart") or node.get("isAscendancyStart"):
        return KIND_START
    if node.get("isKeystone"):
        return KIND_KEYSTONE
    if node.get("isJewelSocket") or node.get("containJewelSocket"):
        return KIND_JEWEL
    if node.get("isNotable"):
        return KIND_NOTABLE
    if node.get("ascendancyName"):
        return KIND_ASCENDANCY
    return KIND_SMALL


def normalize_stats(node: dict[str, Any]) -> list[str]:
    stats = [str(s) for s in node.get("stats", [])]
    if node.get("isAttribute"):
        return [
            "+5 to any Attribute (Str / Dex / Int)"
            if s.strip() == "+5 to any Attribute"
            else s
            for s in stats
        ]
    return stats


def load_raw_tree(input_path: Path | None, download: bool) -> bytes:
    if input_path is not None:
        raw = input_path.read_bytes()
    elif download:
        with urllib.request.urlopen(UPSTREAM_RAW_URL, timeout=60) as resp:
            raw = resp.read()
    else:
        raise SystemExit(
            "Error: provide --input <path-to-tree.json> or pass --download to fetch pinned commit."
        )

    actual = sha256_bytes(raw)
    if actual != EXPECTED_SHA256:
        raise SystemExit(
            f"SHA-256 mismatch for tree.json!\n"
            f"  expected: {EXPECTED_SHA256}\n"
            f"  actual:   {actual}"
        )
    return raw


def build_compact_graph(raw: dict[str, Any]) -> dict[str, Any]:
    constants = raw["constants"]
    orbit_radii: list[int] = [int(r) for r in constants["orbitRadii"]]
    orbit_angles: list[list[float]] = constants["orbitAnglesByOrbit"]
    raw_groups: list[dict[str, Any]] = raw["groups"]
    raw_nodes: dict[str, Any] = raw["nodes"]

    # 1. Filter out "root" and isOnlyImage nodes.
    kept_nodes: dict[int, dict[str, Any]] = {}
    skipped_image = 0
    for nid, node in raw_nodes.items():
        if nid == "root" or not isinstance(node, dict):
            continue
        if node.get("isOnlyImage"):
            skipped_image += 1
            continue
        skill_id = int(node.get("skill", int(nid)))
        kept_nodes[skill_id] = node

    if len(kept_nodes) != EXPECTED_NODE_COUNT:
        raise SystemExit(
            f"Expected {EXPECTED_NODE_COUNT} kept nodes, got {len(kept_nodes)} "
            f"(skipped {skipped_image} isOnlyImage nodes)"
        )

    sorted_skill_ids = sorted(kept_nodes.keys())
    skill_to_idx: dict[int, int] = {
        sid: idx for idx, sid in enumerate(sorted_skill_ids)
    }

    # 2. Extract canonical 27 ascendancy internal IDs from classes[].ascendancies[].internalId
    ascendancy_internal_ids: list[list[str]] = []
    for cls in raw.get("classes", []):
        base_name = str(cls["name"])
        for asc in cls.get("ascendancies", []):
            internal_id = str(asc["internalId"])
            asc_name = str(asc["name"])
            ascendancy_internal_ids.append([internal_id, base_name, asc_name])

    if len(ascendancy_internal_ids) != EXPECTED_ASCENDANCY_INTERNAL_IDS:
        raise SystemExit(
            f"Expected {EXPECTED_ASCENDANCY_INTERNAL_IDS} ascendancy internal IDs, "
            f"got {len(ascendancy_internal_ids)}"
        )

    # 3. Intern ascendancy names and build groups (0-indexed; node.group is 1-based).
    groups_compact: list[list[int]] = [
        [round(float(g["x"])), round(float(g["y"]))] if isinstance(g, dict) else [0, 0]
        for g in raw_groups
    ]

    asc_name_set: set[str] = set()
    for sid in sorted_skill_ids:
        asc = kept_nodes[sid].get("ascendancyName")
        if asc:
            asc_name_set.add(str(asc))
    ascendancy_names = sorted(asc_name_set)
    asc_to_idx: dict[str, int] = {
        name: idx for idx, name in enumerate(ascendancy_names)
    }

    # 4. Build compact node records, starts, and switchable overrides.
    nodes_compact: list[list[Any]] = []
    coords: dict[int, tuple[int, int]] = {}
    class_starts: dict[str, int] = {}
    ascendancy_starts: dict[str, int] = {}
    switchable_overrides: list[list[Any]] = []
    switchable_node_count = 0

    for idx, sid in enumerate(sorted_skill_ids):
        node = kept_nodes[sid]
        group_id = int(node["group"])
        if group_id < 1 or group_id > len(raw_groups):
            raise SystemExit(f"Invalid 1-based group id {group_id} on node {sid}")
        g = raw_groups[group_id - 1]
        orbit = int(node["orbit"])
        orbit_index = int(node["orbitIndex"])
        r = float(orbit_radii[orbit])
        angle = float(orbit_angles[orbit][orbit_index])
        x = round(float(g["x"]) + r * math.sin(angle))
        y = round(float(g["y"]) - r * math.cos(angle))
        coords[sid] = (x, y)

        string_id = str(node.get("stringId", ""))
        name = str(node.get("name", ""))
        kind = classify_node_kind(node)
        asc_name = node.get("ascendancyName")
        asc_idx = asc_to_idx[str(asc_name)] if asc_name else None
        stats = normalize_stats(node)
        is_attribute = 1 if node.get("isAttribute") else 0

        nodes_compact.append(
            [sid, string_id, name, kind, x, y, group_id, orbit, asc_idx, stats, is_attribute]
        )

        for cls_name in node.get("classesStart", []):
            class_starts[str(cls_name)] = sid
        if node.get("isAscendancyStart") and asc_name:
            ascendancy_starts[str(asc_name)] = sid

        if node.get("isSwitchable"):
            switchable_node_count += 1
            opts = node.get("options") or {}
            if isinstance(opts, dict):
                for opt_key in sorted(opts.keys()):
                    opt_val = opts[opt_key]
                    if not isinstance(opt_val, dict):
                        continue
                    alt_id = int(opt_val["id"]) if "id" in opt_val else None
                    opt_name = str(opt_val["name"]) if "name" in opt_val else None
                    opt_stats = (
                        [str(s) for s in opt_val["stats"]]
                        if "stats" in opt_val
                        else None
                    )
                    switchable_overrides.append(
                        [idx, str(opt_key), alt_id, opt_name, opt_stats]
                    )
                    # Abyssal Lich shares Lich's ascendancy start node (23710).
                    if (
                        node.get("isAscendancyStart")
                        and opt_val.get("ascendancyName")
                    ):
                        ascendancy_starts[str(opt_val["ascendancyName"])] = sid

    if switchable_node_count != EXPECTED_SWITCHABLE_NODES:
        raise SystemExit(
            f"Expected {EXPECTED_SWITCHABLE_NODES} isSwitchable nodes, got {switchable_node_count}"
        )

    # 5. Collect unique undirected edges (dropping dangling & self-loops).
    # Canonical key is (min(a, b), max(a, b)). When the source edge ran from
    # larger skill_id -> smaller skill_id with a signed non-zero chord orbit
    # (not i32::MAX), negate the orbit so PoB2's perpendicular chord center
    # stays geometrically identical under canonical (min, max) endpoint order.
    edge_map: dict[tuple[int, int], int] = {}
    for sid in sorted_skill_ids:
        node = kept_nodes[sid]
        for conn in node.get("connections", []):
            tid = int(conn["id"])
            if tid not in kept_nodes or tid == sid:
                continue
            orbit = int(conn.get("orbit", 0))
            if sid < tid:
                key = (sid, tid)
                canon_orbit = orbit
            else:
                key = (tid, sid)
                canon_orbit = -orbit if (orbit != 0 and orbit != I32_MAX) else orbit

            if key not in edge_map:
                edge_map[key] = canon_orbit
            elif edge_map[key] == 0 and canon_orbit != 0:
                edge_map[key] = canon_orbit

    edges_compact: list[list[int]] = []
    cross_asc_count = 0
    long_same_asc_count = 0

    for (a_sid, b_sid) in sorted(edge_map.keys()):
        orbit = edge_map[(a_sid, b_sid)]
        na = kept_nodes[a_sid]
        nb = kept_nodes[b_sid]
        is_cross = 1 if na.get("ascendancyName") != nb.get("ascendancyName") else 0
        if is_cross:
            cross_asc_count += 1
        else:
            ax, ay = coords[a_sid]
            bx, by = coords[b_sid]
            if math.hypot(bx - ax, by - ay) > 3000.0:
                long_same_asc_count += 1
        edges_compact.append([skill_to_idx[a_sid], skill_to_idx[b_sid], orbit, is_cross])

    if len(edges_compact) != EXPECTED_EDGE_COUNT:
        raise SystemExit(
            f"Expected {EXPECTED_EDGE_COUNT} undirected edges, got {len(edges_compact)}"
        )
    if cross_asc_count != EXPECTED_CROSS_ASCENDANCY_EDGES:
        raise SystemExit(
            f"Expected {EXPECTED_CROSS_ASCENDANCY_EDGES} cross-ascendancy edges, got {cross_asc_count}"
        )
    if long_same_asc_count != 0:
        raise SystemExit(
            f"Found {long_same_asc_count} same-ascendancy edges > 3000 units (check 1-based group indexing)"
        )

    return {
        "schema": 1,
        "tree_version": "1_0",
        "upstream_repo": UPSTREAM_REPO,
        "upstream_commit": PINNED_COMMIT,
        "upstream_sha256": EXPECTED_SHA256,
        "orbit_radii": orbit_radii,
        "groups": groups_compact,
        "class_starts": dict(sorted(class_starts.items())),
        "ascendancy_starts": dict(sorted(ascendancy_starts.items())),
        "ascendancy_internal_ids": ascendancy_internal_ids,
        "ascendancy_names": ascendancy_names,
        "nodes": nodes_compact,
        "edges": edges_compact,
        "switchable_overrides": switchable_overrides,
    }


def write_deterministic_gzip(payload: dict[str, Any], out_path: Path) -> int:
    json_bytes = json.dumps(
        payload, ensure_ascii=False, separators=(",", ":")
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
    default_out = repo_root / "app" / "core" / "data" / "tree_1_0.json.gz"

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--input",
        type=Path,
        default=None,
        help="Path to local pinned PathOfBuilding-PoE2 src/TreeData/1_0/tree.json",
    )
    parser.add_argument(
        "--download",
        action="store_true",
        help="Fetch pinned tree.json directly from GitHub and verify SHA-256",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=default_out,
        help=f"Output gzip path (default: {default_out})",
    )
    args = parser.parse_args(argv)

    raw_bytes = load_raw_tree(args.input, args.download)
    raw_tree = json.loads(raw_bytes.decode("utf-8"))
    compact = build_compact_graph(raw_tree)
    gz_size = write_deterministic_gzip(compact, args.output)

    print(
        f"Generated {args.output}: {gz_size} bytes ({gz_size / 1024:.1f} KiB), "
        f"{len(compact['nodes'])} nodes, {len(compact['edges'])} undirected edges, "
        f"{sum(e[3] for e in compact['edges'])} cross-ascendancy, "
        f"{len(compact['switchable_overrides'])} switchable overrides, "
        f"{len(compact['ascendancy_internal_ids'])} ascendancy IDs."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
