#!/usr/bin/env python3
"""Automated unit tests for Scripts/Build-PoB2-Runtime.py and PoB2-HeadlessWrapper.lua."""

from __future__ import annotations

import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile

SCRIPTS_DIR = Path(__file__).resolve().parent
BUILDER_SCRIPT = SCRIPTS_DIR / "Build-PoB2-Runtime.py"
SHIM_LUA = SCRIPTS_DIR / "PoB2-HeadlessWrapper.lua"


def load_builder():
    spec = importlib.util.spec_from_file_location("build_pob2_runtime", BUILDER_SCRIPT)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def make_valid_staged_dir(root: Path, builder) -> None:
    """Create a minimal syntactically valid staged runtime tree passing the audit."""
    file_contents: dict[str, bytes] = {
        "pob2-worker.exe": b"MZ_FAKE_WORKER",
        "lua51.dll": b"MZ_FAKE_LUA51",
        "lua-utf8.dll": b"MZ_FAKE_UTF8",
        "vcruntime140.dll": b"MZ_FAKE_VCRT",
        "HeadlessWrapper.lua": SHIM_LUA.read_bytes(),
        "_SimpleGraphic.def.lua": b"-- simplegraphic def\n",
        "src/Launch.lua": b"-- launch\n",
        "src/GameVersions.lua": b"return {}\n",
        "src/Modules/Main.lua": b"return {}\n",
        "src/Classes/Item.lua": b"return {}\n",
        "src/Data/Misc.lua": b"return {}\n",
        "src/TreeData/1_0/tree.json": b"{}\n",
        "src/TreeData/1_0/tree.lua": b"return {}\n",
        "src/TreeData/legion/tree-legion.lua": b"return {}\n",
    }
    for rel in builder.ALLOWED_RUNTIME_LUA_FILES:
        file_contents[rel] = f"-- {rel}\n".encode("utf-8")

    for rel, content in file_contents.items():
        dst = root / Path(rel)
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_bytes(content)

    builder.write_manifest(root)


class BuildPoB2RuntimeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.builder = load_builder()

    def run_audit_cli(self, target: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(BUILDER_SCRIPT), "--audit-only", str(target)],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_valid_staged_dir_and_deterministic_zip_pass_audit(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            stage = tmp_path / "runtime"
            make_valid_staged_dir(stage, self.builder)

            res_dir = self.run_audit_cli(stage)
            self.assertEqual(res_dir.returncode, 0, res_dir.stderr)

            zip1 = tmp_path / "rt1.zip"
            zip2 = tmp_path / "rt2.zip"
            self.builder.build_deterministic_zip(stage, zip1)
            self.builder.build_deterministic_zip(stage, zip2)

            self.assertEqual(zip1.read_bytes(), zip2.read_bytes(), "zip must be byte-deterministic")
            res_zip = self.run_audit_cli(zip1)
            self.assertEqual(res_zip.returncode, 0, res_zip.stderr)

    def test_audit_rejects_every_forbidden_file_in_dir_and_zip(self) -> None:
        forbidden_cases = [
            ("src/TreeData/legion/skills-additional-3.jpg", b"JPG"),
            ("src/TreeData/legion/skills-additional-disabled-3.jpg", b"JPG"),
            ("src/TreeData/1_0/node.png", b"PNG"),
            ("src/Data/Skills/gem-icons.dds", b"DDS"),
            ("src/Data/Skills/gem-icons.dds.zst", b"ZST"),
            ("SimpleGraphic/Fonts/Fontin.ttf", b"TTF"),
            ("src/Assets/foo.lua", b"-- art lua"),
            ("lua/base64.lua", b"-- lgpl base64"),
            ("lua/socket.lua", b"-- unused socket"),
            ("src/TreeData/0_5/tree.json", b"{}"),
            ("src/UpdateCheck.lua", b"-- updater"),
            ("unexpected_extra_file.txt", b"unexpected"),
            ("src/UnexpectedRoot.lua", b"-- not allowlisted"),
        ]

        for rel, payload in forbidden_cases:
            with self.subTest(forbidden=rel):
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    stage = tmp_path / "runtime"
                    make_valid_staged_dir(stage, self.builder)

                    bad = stage / Path(rel)
                    bad.parent.mkdir(parents=True, exist_ok=True)
                    bad.write_bytes(payload)

                    res_dir = self.run_audit_cli(stage)
                    self.assertNotEqual(
                        res_dir.returncode,
                        0,
                        f"dir audit MUST reject '{rel}'",
                    )

                    bad_zip = tmp_path / "bad.zip"
                    self.builder.build_deterministic_zip(stage, bad_zip)
                    res_zip = self.run_audit_cli(bad_zip)
                    self.assertNotEqual(
                        res_zip.returncode,
                        0,
                        f"zip audit MUST reject '{rel}'",
                    )

    def test_audit_rejects_tampered_manifest_digest(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "runtime"
            make_valid_staged_dir(stage, self.builder)
            (stage / "lua51.dll").write_bytes(b"TAMPERED_DLL")

            res = self.run_audit_cli(stage)
            self.assertNotEqual(res.returncode, 0, "audit MUST catch manifest digest mismatch")
            self.assertIn("sha256 mismatch", res.stderr.lower())

    def test_headless_wrapper_shim_invariants(self) -> None:
        shim = SHIM_LUA.read_text(encoding="utf-8")
        self.assertIn('package.preload["lcurl.safe"]', shim)
        self.assertIn('package.preload["base64"]', shim)
        self.assertIn('package.cpath = runtime_dir .. "/?.dll"', shim)
        launch_idx = shim.index('dofile(script_dir .. "/Launch.lua")')
        stub_check_idx = shim.index("__mainObject__.CheckForUpdate = function() end")
        stub_apply_idx = shim.index("__mainObject__.ApplyUpdate = function() end")
        on_init_idx = shim.index('runCallback("OnInit")')
        self.assertLess(launch_idx, stub_check_idx)
        self.assertLess(launch_idx, stub_apply_idx)
        self.assertLess(stub_check_idx, on_init_idx)
        self.assertLess(stub_apply_idx, on_init_idx)
        self.assertNotIn('io.read("*l")', shim)


if __name__ == "__main__":
    unittest.main()
