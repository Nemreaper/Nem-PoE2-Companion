#!/usr/bin/env python3
"""Deterministic, zero-art PoB2 headless runtime builder and auditor.

Stages an exact allowlisted Path of Building 2 (`1.0`) headless runtime from
pinned upstream `PathOfBuildingCommunity/PathOfBuilding-PoE2` commit
`4565cdc831ca446750b17095cd60c135c72c1a65` (via `--download` or offline
`--pob-dir`), bundles `pob2-worker.exe`, `lua51.dll`, `lua-utf8.dll`,
app-local `vcruntime140.dll`, our MIT `HeadlessWrapper.lua` shim, and
`pob2-runtime-manifest.json`, writes a deterministic Deflate-9
`pob2-runtime.zip` (`mtime = 1980-01-01`, sorted entries), and enforces a
fail-closed zero-art allowlist audit (`--audit-only`).
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
from pathlib import Path
import shutil
import sys
import tempfile
import urllib.request
import zipfile

UPSTREAM_REPO = "PathOfBuildingCommunity/PathOfBuilding-PoE2"
PINNED_COMMIT = "4565cdc831ca446750b17095cd60c135c72c1a65"
UPSTREAM_ARCHIVE_URL = (
    f"https://github.com/{UPSTREAM_REPO}/archive/{PINNED_COMMIT}.zip"
)
UPSTREAM_ARCHIVE_PREFIX = f"PathOfBuilding-PoE2-{PINNED_COMMIT}/"

EXPECTED_ARCHIVE_SHA256 = (
    "449db7ab46cd0b586a1f6ecdd9f9e59449e922ffe3992f1c25cef2f5aa3de4a1"
)
EXPECTED_DLL_SHA256: dict[str, str] = {
    "lua51.dll": "b11ad41b03d7aabe379fc38c1a490cfc53d7ab7d4d99c5bfadbbb27c09883e29",
    "lua-utf8.dll": "5f731810915f3ee060ea9de81d128da59130c5b48f2924dbb311ac66607319a3",
}

DETERMINISTIC_ZIP_DATE = (1980, 1, 1, 0, 0, 0)
MANIFEST_SCHEMA_VERSION = 1

REQUIRED_ROOT_FILES: frozenset[str] = frozenset(
    {
        "pob2-worker.exe",
        "lua51.dll",
        "lua-utf8.dll",
        "vcruntime140.dll",
        "HeadlessWrapper.lua",
        "_SimpleGraphic.def.lua",
        "pob2-runtime-manifest.json",
    }
)

MANIFEST_VERIFIED_FILES: tuple[str, ...] = (
    "pob2-worker.exe",
    "lua51.dll",
    "lua-utf8.dll",
    "vcruntime140.dll",
    "HeadlessWrapper.lua",
    "_SimpleGraphic.def.lua",
)

ALLOWED_RUNTIME_LUA_FILES: frozenset[str] = frozenset(
    {
        "lua/dkjson.lua",
        "lua/xml.lua",
        "lua/sha2.lua",
        "lua/sha1/bit32_ops.lua",
        "lua/sha1/bit_ops.lua",
        "lua/sha1/common.lua",
        "lua/sha1/init.lua",
        "lua/sha1/lua53_ops.lua",
        "lua/sha1/pure_lua_ops.lua",
    }
)

REQUIRED_SRC_EXACT_FILES: frozenset[str] = frozenset(
    {
        "src/Launch.lua",
        "src/GameVersions.lua",
        "src/TreeData/1_0/tree.json",
        "src/TreeData/1_0/tree.lua",
        "src/TreeData/legion/tree-legion.lua",
    }
)

ALLOWED_SRC_LUA_TREES: tuple[str, ...] = (
    "src/Modules/",
    "src/Classes/",
    "src/Data/",
)

FORBIDDEN_EXTENSIONS: frozenset[str] = frozenset(
    {
        ".dds",
        ".zst",
        ".png",
        ".jpg",
        ".jpeg",
        ".webp",
        ".ttf",
        ".otf",
        ".ico",
        ".bmp",
        ".gif",
        ".tga",
        ".tgf",
        ".mp3",
        ".wav",
        ".ogg",
    }
)

FORBIDDEN_PATH_SUBSTRINGS: tuple[str, ...] = (
    "assets/",
    "simplegraphic/",
    "treedata/0_",
    "base64.lua",
    "socket.lua",
    "path of building-poe2.exe",
    "path{space}of{space}building-poe2.exe",
    "updatecheck.lua",
    "updateapply.lua",
)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().lower()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest().lower()


def verify_sha256(label: str, actual: str, expected: str) -> None:
    if actual.lower() != expected.lower():
        raise SystemExit(
            f"SHA-256 mismatch for {label}!\n"
            f"  expected: {expected}\n"
            f"  actual:   {actual}"
        )


def is_forbidden_relpath(rel: str) -> str | None:
    if not rel or rel.startswith("/") or rel.startswith("\\"):
        return f"absolute or empty path '{rel}'"
    if "\\" in rel:
        return f"backslash in path '{rel}'"
    parts = rel.split("/")
    if any(p in ("", ".", "..") for p in parts):
        return f"invalid path segment in '{rel}'"

    lower = rel.lower()
    for ext in FORBIDDEN_EXTENSIONS:
        if lower.endswith(ext):
            return f"forbidden extension '{ext}' on '{rel}'"
    for sub in FORBIDDEN_PATH_SUBSTRINGS:
        if sub in lower:
            return f"forbidden path pattern '{sub}' in '{rel}'"
    return None


def is_allowed_staged_relpath(rel: str) -> bool:
    if is_forbidden_relpath(rel) is not None:
        return False
    if rel in REQUIRED_ROOT_FILES:
        return True
    if rel in ALLOWED_RUNTIME_LUA_FILES:
        return True
    if rel in REQUIRED_SRC_EXACT_FILES:
        return True
    if rel.startswith(ALLOWED_SRC_LUA_TREES) and rel.endswith(".lua"):
        return True
    return False


def audit_entries(
    entries: dict[str, bytes | Path],
    source_label: str,
) -> list[str]:
    """Fail-closed allowlist + denylist + manifest audit."""
    errors: list[str] = []

    if not entries:
        return [f"{source_label}: runtime is empty"]

    for rel in sorted(entries):
        forb = is_forbidden_relpath(rel)
        if forb is not None:
            errors.append(f"{source_label}: DENYLIST violation: {forb}")
            continue
        if not is_allowed_staged_relpath(rel):
            errors.append(
                f"{source_label}: ALLOWLIST violation: unexpected file '{rel}'"
            )

    missing_root = sorted(REQUIRED_ROOT_FILES - set(entries))
    if missing_root:
        errors.append(
            f"{source_label}: missing required root files: {', '.join(missing_root)}"
        )

    missing_lua = sorted(ALLOWED_RUNTIME_LUA_FILES - set(entries))
    if missing_lua:
        errors.append(
            f"{source_label}: missing required lua/ files: {', '.join(missing_lua)}"
        )

    missing_src = sorted(REQUIRED_SRC_EXACT_FILES - set(entries))
    if missing_src:
        errors.append(
            f"{source_label}: missing required src/ files: {', '.join(missing_src)}"
        )

    for tree_prefix in ALLOWED_SRC_LUA_TREES:
        if not any(
            rel.startswith(tree_prefix) and rel.endswith(".lua") for rel in entries
        ):
            errors.append(
                f"{source_label}: no .lua files staged under '{tree_prefix}'"
            )

    # Verify manifest JSON and SHA-256 digests.
    if "pob2-runtime-manifest.json" in entries:
        raw_manifest = entries["pob2-runtime-manifest.json"]
        manifest_bytes = (
            raw_manifest.read_bytes()
            if isinstance(raw_manifest, Path)
            else raw_manifest
        )
        try:
            manifest = json.loads(manifest_bytes.decode("utf-8"))
        except Exception as exc:
            errors.append(
                f"{source_label}: invalid pob2-runtime-manifest.json: {exc}"
            )
            manifest = None

        if isinstance(manifest, dict):
            files_map = manifest.get("files")
            if not isinstance(files_map, dict):
                errors.append(
                    f"{source_label}: manifest missing 'files' digest map"
                )
            else:
                for name in MANIFEST_VERIFIED_FILES:
                    expected_hash = files_map.get(name)
                    if not isinstance(expected_hash, str) or len(expected_hash) != 64:
                        errors.append(
                            f"{source_label}: manifest missing valid sha256 for '{name}'"
                        )
                        continue
                    item = entries.get(name)
                    if item is None:
                        continue
                    actual_hash = (
                        sha256_file(item)
                        if isinstance(item, Path)
                        else sha256_bytes(item)
                    )
                    if actual_hash != expected_hash.lower():
                        errors.append(
                            f"{source_label}: manifest sha256 mismatch for '{name}' "
                            f"(expected {expected_hash}, actual {actual_hash})"
                        )

    return errors


def audit_target(target: Path) -> None:
    if not target.exists():
        raise SystemExit(f"Audit target does not exist: {target}")

    entries: dict[str, bytes | Path] = {}
    if target.is_dir():
        for path in sorted(target.rglob("*")):
            if path.is_dir():
                continue
            rel = path.relative_to(target).as_posix()
            entries[rel] = path
    elif target.is_file() and target.suffix.lower() == ".zip":
        with zipfile.ZipFile(target, "r") as zf:
            for info in zf.infolist():
                if info.is_dir():
                    continue
                entries[info.filename] = zf.read(info.filename)
    else:
        raise SystemExit(
            f"Audit target must be a directory or .zip archive: {target}"
        )

    errors = audit_entries(entries, str(target))
    if errors:
        for err in errors:
            print(f"AUDIT FAIL: {err}", file=sys.stderr)
        raise SystemExit(1)

    print(f"AUDIT PASS: {target} ({len(entries)} allowlisted files, zero art)")


def fetch_pinned_archive(cache_dir: Path | None) -> Path:
    if cache_dir is not None:
        cache_dir.mkdir(parents=True, exist_ok=True)
        cached = cache_dir / f"{PINNED_COMMIT}.zip"
        if cached.is_file():
            actual = sha256_file(cached)
            verify_sha256(f"cached {cached.name}", actual, EXPECTED_ARCHIVE_SHA256)
            return cached
        target = cached
    else:
        tmp = tempfile.NamedTemporaryFile(
            prefix="pob2-upstream-", suffix=".zip", delete=False
        )
        tmp.close()
        target = Path(tmp.name)

    print(f"Downloading pinned PoB2 archive: {UPSTREAM_ARCHIVE_URL}")
    req = urllib.request.Request(
        UPSTREAM_ARCHIVE_URL, headers={"User-Agent": "Nem-PoE2-Companion"}
    )
    h = hashlib.sha256()
    tmp_dl = target.with_suffix(".zip.part")
    with urllib.request.urlopen(req, timeout=180) as resp, tmp_dl.open("wb") as out:
        while True:
            chunk = resp.read(256 * 1024)
            if not chunk:
                break
            h.update(chunk)
            out.write(chunk)
    actual = h.hexdigest().lower()
    if actual != EXPECTED_ARCHIVE_SHA256:
        tmp_dl.unlink(missing_ok=True)
        verify_sha256(UPSTREAM_ARCHIVE_URL, actual, EXPECTED_ARCHIVE_SHA256)
    tmp_dl.replace(target)
    return target


def write_staged_file(out_dir: Path, rel: str, data: bytes) -> None:
    if not is_allowed_staged_relpath(rel):
        raise SystemExit(f"Internal error: refusing to stage non-allowlisted '{rel}'")
    dst = out_dir / Path(rel)
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_bytes(data)


def stage_from_archive(
    archive_path: Path, out_dir: Path, verify_dll_hashes: bool
) -> None:
    with zipfile.ZipFile(archive_path, "r") as zf:
        names = set(zf.namelist())

        def read_member(repo_rel: str) -> bytes:
            full = UPSTREAM_ARCHIVE_PREFIX + repo_rel
            if full not in names:
                raise SystemExit(
                    f"Pinned PoB2 archive missing expected member: {repo_rel}"
                )
            return zf.read(full)

        # Native DLLs
        for dll_name, expected_hash in EXPECTED_DLL_SHA256.items():
            raw = read_member(f"runtime/{dll_name}")
            if verify_dll_hashes:
                verify_sha256(f"runtime/{dll_name}", sha256_bytes(raw), expected_hash)
            write_staged_file(out_dir, dll_name, raw)

        # _SimpleGraphic.def.lua
        write_staged_file(
            out_dir,
            "_SimpleGraphic.def.lua",
            read_member("src/_SimpleGraphic.def.lua"),
        )

        # runtime/lua/ allowlist (explicitly omitting LGPL base64.lua and socket.lua)
        for staged_rel in sorted(ALLOWED_RUNTIME_LUA_FILES):
            repo_rel = f"runtime/{staged_rel}"
            write_staged_file(out_dir, staged_rel, read_member(repo_rel))

        # Exact required src/ files
        for staged_rel in sorted(REQUIRED_SRC_EXACT_FILES):
            write_staged_file(out_dir, staged_rel, read_member(staged_rel))

        # src/Modules/**/*.lua, src/Classes/**/*.lua, src/Data/**/*.lua
        for full_name in sorted(names):
            if full_name.endswith("/") or not full_name.startswith(
                UPSTREAM_ARCHIVE_PREFIX
            ):
                continue
            rel = full_name[len(UPSTREAM_ARCHIVE_PREFIX) :]
            if rel.startswith(ALLOWED_SRC_LUA_TREES) and rel.endswith(".lua"):
                write_staged_file(out_dir, rel, zf.read(full_name))


def resolve_local_pob_roots(pob_dir: Path) -> tuple[Path, Path]:
    """Return (runtime_root, src_root) from a local PoB2 checkout or install."""
    if (pob_dir / "runtime").is_dir() and (pob_dir / "src").is_dir():
        return pob_dir / "runtime", pob_dir / "src"
    if (pob_dir / "lua51.dll").is_file() and (pob_dir / "Launch.lua").is_file():
        return pob_dir, pob_dir
    raise SystemExit(
        f"Could not locate PoB2 runtime/src layout under {pob_dir} "
        "(expected either <dir>/runtime + <dir>/src or an installed PoB2 directory)."
    )


def stage_from_pob_dir(
    pob_dir: Path, out_dir: Path, verify_dll_hashes: bool
) -> None:
    runtime_root, src_root = resolve_local_pob_roots(pob_dir)

    for dll_name, expected_hash in EXPECTED_DLL_SHA256.items():
        dll_path = runtime_root / dll_name
        if not dll_path.is_file():
            raise SystemExit(f"Missing required DLL in --pob-dir: {dll_path}")
        raw = dll_path.read_bytes()
        if verify_dll_hashes:
            verify_sha256(str(dll_path), sha256_bytes(raw), expected_hash)
        write_staged_file(out_dir, dll_name, raw)

    sg_def = src_root / "_SimpleGraphic.def.lua"
    if not sg_def.is_file():
        raise SystemExit(f"Missing _SimpleGraphic.def.lua in --pob-dir: {sg_def}")
    write_staged_file(out_dir, "_SimpleGraphic.def.lua", sg_def.read_bytes())

    for staged_rel in sorted(ALLOWED_RUNTIME_LUA_FILES):
        src_path = runtime_root / Path(staged_rel)
        if not src_path.is_file():
            raise SystemExit(f"Missing required runtime lua file: {src_path}")
        write_staged_file(out_dir, staged_rel, src_path.read_bytes())

    for staged_rel in sorted(REQUIRED_SRC_EXACT_FILES):
        rel_inside_src = staged_rel[len("src/") :]
        src_path = src_root / Path(rel_inside_src)
        if not src_path.is_file():
            raise SystemExit(f"Missing required PoB2 src file: {src_path}")
        write_staged_file(out_dir, staged_rel, src_path.read_bytes())

    for tree_prefix in ALLOWED_SRC_LUA_TREES:
        sub_name = tree_prefix[len("src/") :].rstrip("/")
        sub_dir = src_root / sub_name
        if not sub_dir.is_dir():
            raise SystemExit(f"Missing required PoB2 directory: {sub_dir}")
        for file_path in sorted(sub_dir.rglob("*.lua")):
            if not file_path.is_file():
                continue
            rel = f"src/{sub_name}/{file_path.relative_to(sub_dir).as_posix()}"
            write_staged_file(out_dir, rel, file_path.read_bytes())


def build_deterministic_zip(stage_dir: Path, out_zip: Path) -> None:
    out_zip.parent.mkdir(parents=True, exist_ok=True)
    tmp_zip = out_zip.with_suffix(".zip.tmp")

    files = sorted(
        (p.relative_to(stage_dir).as_posix(), p)
        for p in stage_dir.rglob("*")
        if p.is_file()
    )

    with zipfile.ZipFile(
        tmp_zip, mode="w", compression=zipfile.ZIP_DEFLATED, compresslevel=9
    ) as zf:
        for rel, path in files:
            info = zipfile.ZipInfo(filename=rel, date_time=DETERMINISTIC_ZIP_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3  # Unix permissions for cross-host determinism
            info.external_attr = 0o100644 << 16
            zf.writestr(info, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)

    tmp_zip.replace(out_zip)


def write_manifest(out_dir: Path) -> dict[str, object]:
    files_hashes: dict[str, str] = {}
    for name in MANIFEST_VERIFIED_FILES:
        path = out_dir / name
        if not path.is_file():
            raise SystemExit(f"Cannot build manifest: missing staged file '{name}'")
        files_hashes[name] = sha256_file(path)

    total_files = sum(1 for p in out_dir.rglob("*") if p.is_file()) + 1
    manifest = {
        "schema_version": MANIFEST_SCHEMA_VERSION,
        "pob2_repo": UPSTREAM_REPO,
        "pob2_commit": PINNED_COMMIT,
        "game_version": "1.0",
        "total_files": total_files,
        "files": files_hashes,
    }
    manifest_bytes = (
        json.dumps(manifest, indent=2, sort_keys=True) + "\n"
    ).encode("utf-8")
    write_staged_file(out_dir, "pob2-runtime-manifest.json", manifest_bytes)
    return manifest


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Build or audit the zero-art headless PoB2 runtime bundle."
    )
    parser.add_argument(
        "--download",
        action="store_true",
        help=f"Download pinned {UPSTREAM_REPO}@{PINNED_COMMIT} archive and verify SHA-256.",
    )
    parser.add_argument(
        "--pob-dir",
        type=Path,
        default=None,
        help="Offline local PoB2 checkout or installation directory.",
    )
    parser.add_argument(
        "--allow-local-dev-hash",
        action="store_true",
        help="Allow non-pinned lua51.dll/lua-utf8.dll hashes in --pob-dir local dev mode only.",
    )
    parser.add_argument(
        "--cache-dir",
        type=Path,
        default=None,
        help="Optional cache directory for the downloaded pinned PoB2 archive.",
    )
    parser.add_argument(
        "--worker-exe",
        type=Path,
        default=None,
        help="Path to built pob2-worker.exe binary.",
    )
    parser.add_argument(
        "--vcruntime-dll",
        type=Path,
        default=None,
        help="Path to app-local x64 vcruntime140.dll (VS Build Tools Redist).",
    )
    parser.add_argument(
        "--shim-lua",
        type=Path,
        default=Path(__file__).resolve().parent / "PoB2-HeadlessWrapper.lua",
        help="Path to MIT HeadlessWrapper.lua shim source.",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=None,
        help="Output directory for the staged pob2-runtime.",
    )
    parser.add_argument(
        "--out-zip",
        type=Path,
        default=None,
        help="Optional output path for deterministic Deflate-9 pob2-runtime.zip.",
    )
    parser.add_argument(
        "--audit-only",
        type=Path,
        default=None,
        help="Validate an existing staged runtime directory or .zip archive and exit.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)

    if args.audit_only is not None:
        audit_target(args.audit_only)
        return 0

    if args.download and args.pob_dir is not None:
        raise SystemExit("Error: pass either --download or --pob-dir, not both.")
    if not args.download and args.pob_dir is None:
        raise SystemExit(
            "Error: pass --download, --pob-dir <path>, or --audit-only <path>."
        )
    if args.download and args.allow_local_dev_hash:
        raise SystemExit(
            "Error: --allow-local-dev-hash is forbidden with --download."
        )
    if args.out_dir is None:
        raise SystemExit("Error: --out-dir is required when staging a runtime.")
    if args.worker_exe is None or not args.worker_exe.is_file():
        raise SystemExit(f"Error: --worker-exe missing or not a file: {args.worker_exe}")
    if args.vcruntime_dll is None or not args.vcruntime_dll.is_file():
        raise SystemExit(
            f"Error: --vcruntime-dll missing or not a file: {args.vcruntime_dll}"
        )
    if not args.shim_lua.is_file():
        raise SystemExit(f"Error: MIT shim missing: {args.shim_lua}")

    out_dir: Path = args.out_dir
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    temp_archive: Path | None = None
    try:
        if args.download:
            archive_path = fetch_pinned_archive(args.cache_dir)
            if args.cache_dir is None:
                temp_archive = archive_path
            stage_from_archive(archive_path, out_dir, verify_dll_hashes=True)
        else:
            stage_from_pob_dir(
                args.pob_dir,
                out_dir,
                verify_dll_hashes=not args.allow_local_dev_hash,
            )
    finally:
        if temp_archive is not None:
            temp_archive.unlink(missing_ok=True)

    # Copy worker binary, app-local vcruntime140.dll, and MIT HeadlessWrapper.lua shim.
    write_staged_file(out_dir, "pob2-worker.exe", args.worker_exe.read_bytes())
    write_staged_file(out_dir, "vcruntime140.dll", args.vcruntime_dll.read_bytes())
    write_staged_file(out_dir, "HeadlessWrapper.lua", args.shim_lua.read_bytes())

    write_manifest(out_dir)
    audit_target(out_dir)

    if args.out_zip is not None:
        build_deterministic_zip(out_dir, args.out_zip)
        audit_target(args.out_zip)
        zip_size = args.out_zip.stat().st_size
        zip_hash = sha256_file(args.out_zip)
        print(
            f"Built deterministic runtime zip: {args.out_zip} "
            f"({zip_size:,} bytes, sha256={zip_hash})"
        )

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
