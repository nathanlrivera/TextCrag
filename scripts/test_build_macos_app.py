#!/usr/bin/env python3

"""Targeted regression tests for scripts/build_macos_app.py."""

from __future__ import annotations

import plistlib
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import build_macos_app as bma  # noqa: E402
import package_release as pr  # noqa: E402


def _make_fake_macho(version: str, targets: list[str]) -> bytes:
    magic = b"\xca\xfe\xba\xbe" if len(targets) > 1 else b"\xcf\xfa\xed\xfe"
    markers = b"".join(
        f"TEXTCRAG_BUILD_PROVENANCE:version={version};target={t}\x00".encode("ascii")
        for t in targets
    )
    return magic + b"\x00" * 64 + markers + b"\x00" * 16


class BuildMacosAppTests(unittest.TestCase):
    def setUp(self) -> None:
        self.version = pr.read_workspace_version(pr.ROOT / "Cargo.toml")

    def test_encode_rgba_png_and_icns_round_trip(self) -> None:
        png_by_size: dict[int, bytes] = {}
        for _, sz in bma.ICNS_CHUNK_TYPES:
            if sz in png_by_size:
                continue
            rgba = bytes([0x29, 0x2F, 0x37, 0xFF]) * (sz * sz)
            png = bma.encode_rgba_png(sz, sz, rgba)
            self.assertTrue(png.startswith(b"\x89PNG\r\n\x1a\n"))
            # Verify IHDR width/height/bitdepth/colortype
            ihdr_len = struct.unpack(">I", png[8:12])[0]
            self.assertEqual(ihdr_len, 13)
            self.assertEqual(png[12:16], b"IHDR")
            w, h, depth, ctype = struct.unpack(">IIBB", png[16:26])
            self.assertEqual((w, h, depth, ctype), (sz, sz, 8, 6))
            png_by_size[sz] = png

        icns = bma.encode_icns_from_pngs(png_by_size)
        bma.verify_icns_bytes(icns, "synthetic.icns")

        # Corrupt declared length is rejected
        bad_icns = b"icns" + struct.pack(">I", len(icns) + 4) + icns[8:]
        with self.assertRaisesRegex(RuntimeError, "Corrupt .icns length"):
            bma.verify_icns_bytes(bad_icns, "bad.icns")

    def test_build_info_plist_contains_required_keys(self) -> None:
        raw = bma.build_info_plist(
            version=self.version,
            bundle_id="com.example.textcrag",
            min_macos_version="11.0",
        )
        parsed = plistlib.loads(raw)
        self.assertEqual(parsed["CFBundleName"], "TextCrag")
        self.assertEqual(parsed["CFBundleDisplayName"], "TextCrag")
        self.assertEqual(parsed["CFBundleExecutable"], "textcrag")
        self.assertEqual(parsed["CFBundleIconFile"], "TextCrag")
        self.assertEqual(parsed["CFBundleIdentifier"], "com.example.textcrag")
        self.assertEqual(parsed["CFBundlePackageType"], "APPL")
        self.assertEqual(parsed["CFBundleShortVersionString"], self.version)
        self.assertEqual(parsed["CFBundleVersion"], self.version)
        self.assertEqual(parsed["LSMinimumSystemVersion"], "11.0")
        self.assertIs(parsed["NSHighResolutionCapable"], True)
        self.assertIs(parsed["NSSupportsAutomaticGraphicsSwitching"], True)

    def test_verify_macos_binary_rejects_wrong_format_or_provenance(self) -> None:
        arm64 = ["aarch64-apple-darwin"]
        good = _make_fake_macho(self.version, arm64)
        bma.verify_macos_binary_bytes(good, "good", self.version, arm64)

        univ = list(bma.UNIVERSAL_TARGETS)
        good_univ = _make_fake_macho(self.version, univ)
        bma.verify_macos_binary_bytes(good_univ, "good_univ", self.version, univ)

        with self.assertRaisesRegex(RuntimeError, "not a Mach-O"):
            bma.verify_macos_binary_bytes(b"\x7fELF" + good[4:], "elf", self.version, arm64)

        with self.assertRaisesRegex(RuntimeError, "provenance"):
            bma.verify_macos_binary_bytes(good, "wrong_target", self.version, ["x86_64-apple-darwin"])

    def test_assemble_and_verify_app_bundle_without_signing(self) -> None:
        arm64 = ["aarch64-apple-darwin"]
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            fake_bin = tmp / "textcrag"
            fake_bin.write_bytes(_make_fake_macho(self.version, arm64))

            # Build a tiny valid synthetic .icns so this test runs instantaneously
            pngs = {
                sz: bma.encode_rgba_png(1, 1, b"\x00\x00\x00\xff")
                for _, sz in bma.ICNS_CHUNK_TYPES
            }
            # Note: use exact matching sizes for encode_icns_from_pngs
            fake_icns = tmp / "TextCrag.icns"
            fake_icns.write_bytes(bma.encode_icns_from_pngs(pngs))

            out_dir = tmp / "out"
            extra_notice = tmp / "THIRD-PARTY-LICENSES.html"
            extra_notice.write_text("<html>notices</html>", encoding="utf-8")
            app = bma.assemble_macos_app(
                binary=fake_bin,
                out_dir=out_dir,
                version=self.version,
                expected_targets=arm64,
                icns_path=fake_icns,
                sign_identity=None,
                extra_resources=[(extra_notice, "licenses/THIRD-PARTY-LICENSES.html")],
            )
            self.assertEqual(app, out_dir / "TextCrag.app")
            bma.verify_macos_app_bundle(
                app,
                self.version,
                arm64,
                expected_extra_resources={
                    "licenses/THIRD-PARTY-LICENSES.html": extra_notice.read_bytes()
                },
            )

            # Tampering with an extra release notice is caught
            (app / "Contents" / "Resources" / "licenses" / "THIRD-PARTY-LICENSES.html").write_text(
                "TAMPERED", encoding="utf-8"
            )
            with self.assertRaisesRegex(RuntimeError, "does not match expected upstream/source bytes"):
                bma.verify_macos_app_bundle(
                    app,
                    self.version,
                    arm64,
                    expected_extra_resources={
                        "licenses/THIRD-PARTY-LICENSES.html": extra_notice.read_bytes()
                    },
                )

            # Tampering with PkgInfo is caught
            (app / "Contents" / "PkgInfo").write_bytes(b"BAD!")
            with self.assertRaisesRegex(RuntimeError, "PkgInfo"):
                bma.verify_macos_app_bundle(app, self.version, arm64)

    def test_install_app_bundle_replaces_existing_cleanly(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            src_app = tmp / "build" / "TextCrag.app"
            (src_app / "Contents" / "MacOS").mkdir(parents=True)
            (src_app / "Contents" / "MacOS" / "textcrag").write_bytes(b"v2")

            apps_dir = tmp / "Applications"
            old_app = apps_dir / "TextCrag.app"
            (old_app / "Contents").mkdir(parents=True)
            (old_app / "Contents" / "stale.txt").write_text("old", encoding="utf-8")

            installed = bma.install_app_bundle(src_app, apps_dir)
            self.assertEqual(installed, old_app)
            self.assertEqual((installed / "Contents" / "MacOS" / "textcrag").read_bytes(), b"v2")
            self.assertFalse((installed / "Contents" / "stale.txt").exists())

    def test_helper_metadata_functions(self) -> None:
        self.assertTrue(bma.is_darwin_target("aarch64-apple-darwin"))
        self.assertTrue(bma.is_darwin_target("x86_64-apple-darwin"))
        self.assertFalse(bma.is_darwin_target("x86_64-pc-windows-msvc"))
        self.assertEqual(bma.min_macos_version_for_targets(["aarch64-apple-darwin"]), "11.0")
        self.assertEqual(bma.min_macos_version_for_targets(["x86_64-apple-darwin"]), "10.15")
        self.assertEqual(bma.min_macos_version_for_targets(list(bma.UNIVERSAL_TARGETS)), "10.15")
        self.assertEqual(bma.arch_label_for_targets(["aarch64-apple-darwin"]), "arm64")
        self.assertEqual(bma.arch_label_for_targets(["x86_64-apple-darwin"]), "x86_64")
        self.assertEqual(bma.arch_label_for_targets(list(bma.UNIVERSAL_TARGETS)), "universal")
        # Ensure zlib is importable and functional
        self.assertEqual(zlib.decompress(zlib.compress(b"crag")), b"crag")


if __name__ == "__main__":
    unittest.main()
