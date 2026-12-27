#!/usr/bin/env python3
"""Deterministic PoE 2 1.0 gem attribute catalog generator for Nem-PoE2-Companion.

Reads pinned upstream PathOfBuildingCommunity/PathOfBuilding-PoE2
`src/Data/Gems.lua`, verifies its exact SHA-256 digest, extracts display names,
base type names, internal IDs, and `reqStr`/`reqDex`/`reqInt` attribute weights,
and emits a deterministic (`mtime=0`) gzip archive at `app/core/data/gems_1_0.json.gz`.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import re
import urllib.request
from pathlib import Path

UPSTREAM_REPO = "PathOfBuildingCommunity/PathOfBuilding-PoE2"
PINNED_COMMIT = "4565cdc831ca446750b17095cd60c135c72c1a65"
UPSTREAM_REL_PATH = "src/Data/Gems.lua"
EXPECTED_SHA256 = "3ff2330a406b929220429eed72cf7d5e94e566c2724946f39f6bb9087bca5fbd"
UPSTREAM_RAW_URL = (
    f"https://raw.githubusercontent.com/{UPSTREAM_REPO}/{PINNED_COMMIT}/{UPSTREAM_REL_PATH}"
)

BLOCK_RE = re.compile(r'\["([^"]+)"\]\s*=\s*\{(.*?)\n\t\},', re.S)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().lower()


def load_raw_gems_lua(input_path: Path | None, download: bool) -> bytes:
    if input_path is not None:
        raw = input_path.read_bytes()
    elif download:
        with urllib.request.urlopen(UPSTREAM_RAW_URL, timeout=60) as resp:
            raw = resp.read()
    else:
        raise SystemExit(
            "Error: provide --input <path-to-Gems.lua> or pass --download to fetch pinned commit."
        )

    actual = sha256_bytes(raw)
    if actual != EXPECTED_SHA256:
        raise SystemExit(
            f"SHA-256 mismatch for Gems.lua!\n"
            f"  expected: {EXPECTED_SHA256}\n"
            f"  actual:   {actual}"
        )
    return raw


def extract_str(body: str, key: str) -> str:
    m = re.search(rf'\b{key}\s*=\s*"([^"]+)"', body)
    return m.group(1) if m else ""


def extract_int(body: str, key: str) -> int:
    m = re.search(rf"\b{key}\s*=\s*(\d+)", body)
    return int(m.group(1)) if m else 0


def build_payload(raw_lua: bytes) -> dict:
    text = raw_lua.decode("utf-8")
    gems = []
    for lua_key, body in BLOCK_RE.findall(text):
        name = extract_str(body, "name")
        if not name:
            continue
        base_type = extract_str(body, "baseTypeName")
        game_id = extract_str(body, "gameId") or lua_key
        variant_id = extract_str(body, "variantId")
        granted_effect_id = extract_str(body, "grantedEffectId")
        req_str = extract_int(body, "reqStr")
        req_dex = extract_int(body, "reqDex")
        req_int = extract_int(body, "reqInt")
        is_support = 1 if ("support = true" in body) else 0
        gems.append(
            [
                name,
                base_type,
                variant_id,
                granted_effect_id,
                game_id,
                req_str,
                req_dex,
                req_int,
                is_support,
            ]
        )

    gems.sort(key=lambda row: (row[0].lower(), row[4].lower()))
    return {
        "schema": 1,
        "tree_version": "1_0",
        "upstream_commit": PINNED_COMMIT,
        "upstream_sha256": EXPECTED_SHA256,
        "gems": gems,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Build deterministic PoE 2 1.0 gems_1_0.json.gz")
    parser.add_argument("--input", type=Path, default=None, help="Local path to pinned Gems.lua")
    parser.add_argument("--download", action="store_true", help="Fetch pinned Gems.lua from GitHub")
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("app/core/data/gems_1_0.json.gz"),
        help="Output gzip path",
    )
    args = parser.parse_args()

    raw = load_raw_gems_lua(args.input, args.download)
    payload = build_payload(raw)
    json_bytes = json.dumps(payload, separators=(",", ":"), ensure_ascii=True).encode("utf-8")
    gz_bytes = gzip.compress(json_bytes, compresslevel=9, mtime=0)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(gz_bytes)
    print(
        f"Wrote {args.output} ({len(gz_bytes)} bytes gzipped, "
        f"{len(payload['gems'])} gems, sha256={sha256_bytes(gz_bytes)})"
    )


if __name__ == "__main__":
    main()
