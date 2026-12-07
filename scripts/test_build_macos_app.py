#!/usr/bin/env python3

"""Targeted regression tests for scripts/build_macos_app.py."""

from __future__ import annotations

import argparse
import contextlib
import os
import plistlib
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import build_macos_app as bma  # noqa: E402
import package_release as pr  # noqa: E402


def _make_thin_macho(
    version: str,
    target: str,
    cputype_override: int | None = None,
) -> bytes:
    cputype = (
        cputype_override
        if cputype_override is not None
        else bma.TARGET_TO_CPUTYPE[target]
    )
    # 32-byte 64-bit little-endian Mach-O header (MH_MAGIC_64, cputype, cpusubtype=0, filetype=MH_EXECUTE=2)
    header = b"\xcf\xfa\xed\xfe" + struct.pack("<IIIIIII", cputype, 0, 2, 0, 0, 0, 0)
    marker = f"TEXTCRAG_BUILD_PROVENANCE:version={version};target={target}\x00".encode("ascii")
    return header + b"\x00" * 32 + marker + b"\x00" * 16


def _make_fake_macho(
    version: str,
    targets: list[str],
    fat64: bool = False,
) -> bytes:
    if len(targets) == 1:
        return _make_thin_macho(version, targets[0])

    slices = [(bma.TARGET_TO_CPUTYPE[t], _make_thin_macho(version, t)) for t in targets]
    entry_size = 32 if fat64 else 20
    header_size = 8 + len(slices) * entry_size
    offset = header_size
    entries = bytearray()
    payload = bytearray()
    for cpu, slice_bytes in slices:
        if fat64:
            entries.extend(struct.pack(">IIQQII", cpu, 0, offset, len(slice_bytes), 14, 0))
        else:
            entries.extend(struct.pack(">IIIII", cpu, 0, offset, len(slice_bytes), 14))
        payload.extend(slice_bytes)
        offset += len(slice_bytes)

    magic = b"\xca\xfe\xba\xbf" if fat64 else b"\xca\xfe\xba\xbe"
    return magic + struct.pack(">I", len(slices)) + bytes(entries) + bytes(payload)


def _make_valid_png_by_size(pixel: bytes = b"\x29\x2f\x37\xff") -> dict[int, bytes]:
    png_by_size: dict[int, bytes] = {}
    for _, sz in bma.ICNS_CHUNK_TYPES:
        if sz not in png_by_size:
            png_by_size[sz] = bma.encode_rgba_png(sz, sz, pixel * (sz * sz))
    return png_by_size


def _parse_png_chunks(png: bytes) -> list[tuple[bytes, bytes]]:
    if not png.startswith(b"\x89PNG\r\n\x1a\n"):
        raise AssertionError("Missing PNG signature")
    chunks: list[tuple[bytes, bytes]] = []
    pos = 8
    while pos < len(png):
        length = struct.unpack(">I", png[pos : pos + 4])[0]
        ctype = png[pos + 4 : pos + 8]
        data = png[pos + 8 : pos + 8 + length]
        crc = struct.unpack(">I", png[pos + 8 + length : pos + 12 + length])[0]
        expected_crc = zlib.crc32(ctype + data) & 0xFFFFFFFF
        if crc != expected_crc:
            raise AssertionError(f"CRC mismatch for PNG chunk {ctype!r}")
        chunks.append((ctype, data))
        pos += 12 + length
    if pos != len(png):
        raise AssertionError("Trailing bytes after PNG chunks")
    return chunks


def _decode_rgba_png(png: bytes) -> tuple[int, int, bytes]:
    chunks = _parse_png_chunks(png)
    chunk_map: dict[bytes, list[bytes]] = {}
    for ctype, data in chunks:
        chunk_map.setdefault(ctype, []).append(data)
    ihdr = chunk_map[b"IHDR"][0]
    w, h, depth, color_type, comp, filt, interlace = struct.unpack(">IIBBBBB", ihdr)
    if (depth, color_type, comp, filt, interlace) != (8, 6, 0, 0, 0):
        raise AssertionError("Unexpected IHDR format")
    raw = zlib.decompress(b"".join(chunk_map[b"IDAT"]))
    stride = w * 4
    rgba = bytearray()
    for y in range(h):
        row_start = y * (stride + 1)
        if raw[row_start] != 0:
            raise AssertionError(f"Expected filter byte 0 on row {y}")
        rgba.extend(raw[row_start + 1 : row_start + 1 + stride])
    return w, h, bytes(rgba)


def _parse_icns_chunks(icns: bytes) -> list[tuple[bytes, bytes]]:
    if not icns.startswith(b"icns"):
        raise AssertionError("Missing icns magic")
    total_len = struct.unpack(">I", icns[4:8])[0]
    if total_len != len(icns):
        raise AssertionError("Length mismatch in icns header")
    out: list[tuple[bytes, bytes]] = []
    pos = 8
    while pos < len(icns):
        ostype = icns[pos : pos + 4]
        clen = struct.unpack(">I", icns[pos + 4 : pos + 8])[0]
        out.append((ostype, icns[pos + 8 : pos + clen]))
        pos += clen
    return out


class BuildMacosAppTests(unittest.TestCase):
    def setUp(self) -> None:
        self.version = pr.read_workspace_version(pr.ROOT / "Cargo.toml")

    def test_encode_rgba_png_and_icns_round_trip(self) -> None:
        # Full pixel round-trip verification on a non-uniform 4x4 pattern
        pattern = bytes(
            [
                10, 20, 30, 255, 40, 50, 60, 200, 70, 80, 90, 128, 100, 110, 120, 0,
                1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 11, 12, 13, 255,
                200, 100, 50, 255, 210, 110, 60, 255, 220, 120, 70, 255, 230, 130, 80, 255,
                255, 255, 255, 255, 0, 0, 0, 255, 127, 127, 127, 127, 12, 34, 56, 78,
            ]
        )
        small_png = bma.encode_rgba_png(4, 4, pattern)
        chunks = _parse_png_chunks(small_png)
        self.assertEqual([c[0] for c in chunks], [b"IHDR", b"sRGB", b"IDAT", b"IEND"])
        w, h, decoded = _decode_rgba_png(small_png)
        self.assertEqual((w, h), (4, 4))
        self.assertEqual(decoded, pattern)

        # Full 10-entry Retina .icns round-trip
        pixel = b"\x29\x2f\x37\xff"
        png_by_size = _make_valid_png_by_size(pixel)
        for sz, png in png_by_size.items():
            dw, dh, drgba = _decode_rgba_png(png)
            self.assertEqual((dw, dh), (sz, sz))
            self.assertEqual(len(drgba), sz * sz * 4)
            self.assertEqual(drgba[:4], pixel)
            self.assertEqual(drgba[-4:], pixel)

        icns = bma.encode_icns_from_pngs(png_by_size)
        bma.verify_icns_bytes(icns, "synthetic.icns")

        parsed_chunks = _parse_icns_chunks(icns)
        self.assertEqual(
            [ostype for ostype, _ in parsed_chunks],
            [ostype for ostype, _ in bma.ICNS_CHUNK_TYPES],
        )
        for (ostype, expected_sz), (got_ostype, payload) in zip(
            bma.ICNS_CHUNK_TYPES, parsed_chunks
        ):
            self.assertEqual(got_ostype, ostype)
            self.assertEqual(payload, png_by_size[expected_sz])

        # Reject mismatched PNG dimensions during encoding
        wrong_dim_pngs = dict(png_by_size)
        wrong_dim_pngs[16] = bma.encode_rgba_png(1, 1, pixel)
        with self.assertRaisesRegex(ValueError, "PNG dimensions"):
            bma.encode_icns_from_pngs(wrong_dim_pngs)

        # Reject non-RGBA PNG (bit_depth=8, color_type=2 RGB)
        rgb_ihdr = struct.pack(">IIBBBBB", 16, 16, 8, 2, 0, 0, 0)
        rgb_png = (
            b"\x89PNG\r\n\x1a\n"
            + bma._png_chunk(b"IHDR", rgb_ihdr)
            + bma._png_chunk(b"IEND", b"")
        )
        bad_fmt_pngs = dict(png_by_size)
        bad_fmt_pngs[16] = rgb_png
        with self.assertRaisesRegex(ValueError, "8-bit RGBA"):
            bma.encode_icns_from_pngs(bad_fmt_pngs)

        # Reject corrupt total declared length
        bad_icns = b"icns" + struct.pack(">I", len(icns) + 4) + icns[8:]
        with self.assertRaisesRegex(RuntimeError, "Corrupt .icns length"):
            bma.verify_icns_bytes(bad_icns, "bad.icns")

        # Reject missing required OSType
        fewer_body = b"".join(
            ostype + struct.pack(">I", 8 + len(payload)) + payload
            for ostype, payload in parsed_chunks[:-1]
        )
        missing_icns = b"icns" + struct.pack(">I", 8 + len(fewer_body)) + fewer_body
        with self.assertRaisesRegex(RuntimeError, "Missing required .icns chunk"):
            bma.verify_icns_bytes(missing_icns, "missing.icns")

        # Reject corrupt inner chunk length
        corrupt_chunk_body = b"icp4" + struct.pack(">I", 4) + b"\x00" * 16
        corrupt_chunk_icns = (
            b"icns" + struct.pack(">I", 8 + len(corrupt_chunk_body)) + corrupt_chunk_body
        )
        with self.assertRaisesRegex(RuntimeError, "Corrupt .icns chunk length"):
            bma.verify_icns_bytes(corrupt_chunk_icns, "corrupt_chunk.icns")

        # Reject mismatched PNG dimension embedded inside an otherwise valid .icns container
        bad_payload_body = b"".join(
            ostype
            + struct.pack(
                ">I",
                8 + len(bma.encode_rgba_png(1, 1, pixel) if ostype == b"icp4" else payload),
            )
            + (bma.encode_rgba_png(1, 1, pixel) if ostype == b"icp4" else payload)
            for ostype, payload in parsed_chunks
        )
        bad_dim_icns = b"icns" + struct.pack(">I", 8 + len(bad_payload_body)) + bad_payload_body
        with self.assertRaisesRegex(RuntimeError, "PNG dimensions"):
            bma.verify_icns_bytes(bad_dim_icns, "bad_dim.icns")

    def test_build_info_plist_contains_required_keys_and_sanitizes_prerelease(self) -> None:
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
        self.assertEqual(parsed["CFBundleVersion"], bma.normalize_cf_bundle_version(self.version))
        self.assertEqual(parsed["LSApplicationCategoryType"], "public.app-category.developer-tools")
        self.assertEqual(parsed["LSMinimumSystemVersion"], "11.0")
        self.assertEqual(parsed["NSHumanReadableCopyright"], bma.COPYRIGHT_TEXT)
        self.assertEqual(parsed["NSPrincipalClass"], "NSApplication")
        self.assertIs(parsed["NSHighResolutionCapable"], True)
        self.assertIs(parsed["NSSupportsAutomaticGraphicsSwitching"], True)
        self.assertNotIn("CFBundleDocumentTypes", parsed)
        self.assertFalse(hasattr(bma, "BUNDLE_DOCUMENT_TYPES"))

        # SemVer prerelease & build metadata sanitize CFBundleVersion to numeric X.Y.Z
        pre_raw = bma.build_info_plist(version="1.2.0-rc.1+build.42")
        pre = plistlib.loads(pre_raw)
        self.assertEqual(pre["CFBundleShortVersionString"], "1.2.0-rc.1+build.42")
        self.assertEqual(pre["CFBundleVersion"], "1.2.0")

        with self.assertRaisesRegex(ValueError, "Invalid SemVer"):
            bma.normalize_cf_bundle_version("not-a-version")

    def test_target_allowlist_and_bundle_id_validation(self) -> None:
        self.assertTrue(bma.is_darwin_target("aarch64-apple-darwin"))
        self.assertTrue(bma.is_darwin_target("x86_64-apple-darwin"))
        for bad_target in (
            "x86_64-pc-windows-msvc",
            "../apple-darwin",
            "aarch64-apple-darwin/../../evil",
            "arm64-apple-darwin",
            "foo-apple-darwin",
            "",
        ):
            self.assertFalse(bma.is_darwin_target(bad_target))
            with self.assertRaisesRegex(ValueError, "Unsupported macOS target"):
                bma.validate_darwin_target(bad_target)
            with self.assertRaisesRegex(ValueError, "Unsupported macOS target"):
                bma.arch_label_for_targets([bad_target])

        for good_bid in (
            bma.DEFAULT_BUNDLE_ID,
            "com.example.textcrag",
            "org.my-org.Text-Crag2",
        ):
            self.assertEqual(bma.validate_bundle_id(good_bid), good_bid)

        for bad_bid in (
            "textcrag",
            "../com.evil.app",
            "com..example",
            "com.example.app/evil",
            "com.example.my app",
            ".leading.dot",
            "trailing.dot.",
            "",
        ):
            with self.assertRaisesRegex(ValueError, "Invalid macOS bundle identifier"):
                bma.validate_bundle_id(bad_bid)
            with self.assertRaisesRegex(ValueError, "Invalid macOS bundle identifier"):
                bma.build_info_plist(self.version, bundle_id=bad_bid)

        # CLI rejects path-traversal --target and invalid --bundle-id before invoking cargo
        script = SCRIPTS_DIR / "build_macos_app.py"
        for cli_args, expected_err in (
            (["--target", "../apple-darwin"], "Unsupported macOS target"),
            (["--bundle-id", "not-reverse-dns"], "Invalid macOS bundle identifier"),
        ):
            proc = subprocess.run(
                [sys.executable, "-B", str(script), *cli_args],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            self.assertEqual(proc.returncode, 2)
            self.assertIn(expected_err, proc.stderr)

    def test_verify_macos_binary_validates_cputype_fat_and_rejects_java_class(self) -> None:
        arm64 = ["aarch64-apple-darwin"]
        x64 = ["x86_64-apple-darwin"]
        univ = list(bma.UNIVERSAL_TARGETS)

        good_arm64 = _make_fake_macho(self.version, arm64)
        bma.verify_macos_binary_bytes(good_arm64, "good_arm64", self.version, arm64)

        good_x64 = _make_fake_macho(self.version, x64)
        bma.verify_macos_binary_bytes(good_x64, "good_x64", self.version, x64)

        good_univ = _make_fake_macho(self.version, univ)
        bma.verify_macos_binary_bytes(good_univ, "good_univ", self.version, univ)

        good_univ64 = _make_fake_macho(self.version, univ, fat64=True)
        bma.verify_macos_binary_bytes(good_univ64, "good_univ64", self.version, univ)

        # Reject non-Mach-O (ELF)
        with self.assertRaisesRegex(RuntimeError, "not a Mach-O"):
            bma.verify_macos_binary_bytes(b"\x7fELF" + good_arm64[4:], "elf", self.version, arm64)

        # Reject Java .class 0xCAFEBABE collision (minor=0, major=61 -> nfat_arch=61)
        java_class = (
            b"\xca\xfe\xba\xbe"
            + struct.pack(">HH", 0, 61)
            + b"\x00" * 64
            + f"TEXTCRAG_BUILD_PROVENANCE:version={self.version};target=aarch64-apple-darwin\x00".encode()
            + f"TEXTCRAG_BUILD_PROVENANCE:version={self.version};target=x86_64-apple-darwin\x00".encode()
        )
        with self.assertRaisesRegex(RuntimeError, "Java \\.class|FAT slice count"):
            bma.verify_macos_binary_bytes(java_class, "Main.class", self.version, univ)
        with self.assertRaisesRegex(RuntimeError, "universal/FAT binary"):
            bma.verify_macos_binary_bytes(java_class, "Main.class", self.version, arm64)

        # Reject thin vs universal mismatch
        with self.assertRaisesRegex(RuntimeError, "universal/FAT binary"):
            bma.verify_macos_binary_bytes(good_univ, "univ_for_thin", self.version, arm64)
        with self.assertRaisesRegex(RuntimeError, "thin Mach-O binary"):
            bma.verify_macos_binary_bytes(good_arm64, "thin_for_univ", self.version, univ)

        # Reject wrong cputype (x86_64 binary when expecting arm64)
        with self.assertRaisesRegex(RuntimeError, "Mach-O cputype"):
            bma.verify_macos_binary_bytes(good_x64, "wrong_cpu", self.version, arm64)

        # Reject matching cputype with wrong provenance marker
        wrong_prov = _make_thin_macho(
            self.version, "x86_64-apple-darwin", cputype_override=bma.CPU_TYPE_ARM64
        )
        with self.assertRaisesRegex(RuntimeError, "provenance"):
            bma.verify_macos_binary_bytes(wrong_prov, "wrong_prov", self.version, arm64)

    def test_assemble_and_verify_app_bundle_without_signing(self) -> None:
        arm64 = ["aarch64-apple-darwin"]
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            fake_bin = tmp / "textcrag"
            fake_bin.write_bytes(_make_fake_macho(self.version, arm64))

            # Genuine valid per-size PNGs for all 10 .icns chunks
            fake_icns = tmp / "TextCrag.icns"
            fake_icns.write_bytes(bma.encode_icns_from_pngs(_make_valid_png_by_size()))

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

            # Tampering with base LICENSE is caught
            license_path = app / "Contents" / "Resources" / "LICENSE"
            orig_license = license_path.read_bytes()
            license_path.write_text("TAMPERED LICENSE", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "does not match repository source"):
                bma.verify_macos_app_bundle(app, self.version, arm64)
            license_path.write_bytes(orig_license)

            # Tampering with an extra release notice is caught
            extra_dst = app / "Contents" / "Resources" / "licenses" / "THIRD-PARTY-LICENSES.html"
            extra_dst.write_text("TAMPERED", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "does not match expected upstream/source bytes"):
                bma.verify_macos_app_bundle(
                    app,
                    self.version,
                    arm64,
                    expected_extra_resources={
                        "licenses/THIRD-PARTY-LICENSES.html": extra_notice.read_bytes()
                    },
                )

            # Injecting CFBundleDocumentTypes into Info.plist is rejected until kAEOpenDocuments is wired up
            plist_path = app / "Contents" / "Info.plist"
            orig_plist_bytes = plist_path.read_bytes()
            plist_with_docs = plistlib.loads(orig_plist_bytes)
            plist_with_docs["CFBundleDocumentTypes"] = [{"CFBundleTypeName": "Text"}]
            plist_path.write_bytes(plistlib.dumps(plist_with_docs, fmt=plistlib.FMT_XML))
            with self.assertRaisesRegex(RuntimeError, "CFBundleDocumentTypes"):
                bma.verify_macos_app_bundle(app, self.version, arm64)
            plist_path.write_bytes(orig_plist_bytes)

            # Tampering with Info.plist NSPrincipalClass is caught
            plist_data = plistlib.loads(orig_plist_bytes)
            plist_data.pop("NSPrincipalClass")
            plist_path.write_bytes(plistlib.dumps(plist_data, fmt=plistlib.FMT_XML))
            with self.assertRaisesRegex(RuntimeError, "NSPrincipalClass"):
                bma.verify_macos_app_bundle(app, self.version, arm64)

            # Tampering with PkgInfo is caught
            (app / "Contents" / "PkgInfo").write_bytes(b"BAD!")
            with self.assertRaisesRegex(RuntimeError, "PkgInfo"):
                bma.verify_macos_app_bundle(app, self.version, arm64)

    def test_codesign_flags_and_non_macos_rejection(self) -> None:
        arm64 = ["aarch64-apple-darwin"]
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            fake_bin = tmp / "textcrag"
            fake_bin.write_bytes(_make_fake_macho(self.version, arm64))
            fake_icns = tmp / "TextCrag.icns"
            fake_icns.write_bytes(bma.encode_icns_from_pngs(_make_valid_png_by_size()))

            # Requesting signing on non-macOS must raise instead of silently skipping
            with mock.patch.object(bma.sys, "platform", "linux"):
                with self.assertRaisesRegex(RuntimeError, "Code signing requires macOS"):
                    bma.assemble_macos_app(
                        binary=fake_bin,
                        out_dir=tmp / "out_linux",
                        version=self.version,
                        expected_targets=arm64,
                        icns_path=fake_icns,
                        sign_identity="-",
                    )

            # Signing on macOS uses xattr -cr, no --deep on sign, and --options runtime --timestamp for Dev ID
            recorded_cmds: list[list[str]] = []

            def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
                recorded_cmds.append(list(cmd))
                return subprocess.CompletedProcess(cmd, 0)

            with contextlib.ExitStack() as stack:
                stack.enter_context(mock.patch.object(bma.sys, "platform", "darwin"))
                stack.enter_context(
                    mock.patch.object(
                        bma.shutil,
                        "which",
                        side_effect=lambda name: (
                            f"/usr/bin/{name}" if name in {"codesign", "xattr"} else None
                        ),
                    )
                )
                stack.enter_context(mock.patch.object(bma.subprocess, "run", side_effect=fake_run))
                bma.assemble_macos_app(
                    binary=fake_bin,
                    out_dir=tmp / "out_devid",
                    version=self.version,
                    expected_targets=arm64,
                    icns_path=fake_icns,
                    sign_identity="Developer ID Application: Example (TEAMID)",
                )

            self.assertEqual(len(recorded_cmds), 3)
            self.assertEqual(recorded_cmds[0][:2], ["/usr/bin/xattr", "-cr"])
            sign_cmd = recorded_cmds[1]
            self.assertEqual(sign_cmd[:4], ["/usr/bin/codesign", "--force", "--sign", "Developer ID Application: Example (TEAMID)"])
            self.assertNotIn("--deep", sign_cmd)
            self.assertIn("--options", sign_cmd)
            self.assertIn("runtime", sign_cmd)
            self.assertIn("--timestamp", sign_cmd)
            verify_cmd = recorded_cmds[2]
            self.assertEqual(verify_cmd[:4], ["/usr/bin/codesign", "--verify", "--deep", "--strict"])

    def test_create_macos_dmg_retries_busy_verifies_and_preserves_existing_on_failure(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            app_path = tmp / "TextCrag.app"
            (app_path / "Contents" / "MacOS").mkdir(parents=True)
            (app_path / "Contents" / "MacOS" / "textcrag").write_bytes(b"bin")
            out_dmg = tmp / "TextCrag.dmg"
            out_dmg.write_bytes(b"previous-good-dmg")

            calls: list[list[str]] = []
            create_kwargs: list[dict[str, object]] = []
            create_attempts = 0

            def fake_run_retry(cmd: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                nonlocal create_attempts
                calls.append(list(cmd))
                if cmd[0] == "/usr/bin/ditto":
                    Path(cmd[-1]).mkdir(parents=True, exist_ok=True)
                    return subprocess.CompletedProcess(cmd, 0)
                if cmd[:2] == ["/usr/bin/hdiutil", "create"]:
                    create_kwargs.append(dict(kwargs))
                    create_attempts += 1
                    if create_attempts == 1:
                        return subprocess.CompletedProcess(
                            cmd, 1, stdout="", stderr="hdiutil: create failed - Resource busy"
                        )
                    Path(cmd[-1]).write_bytes(b"new-verified-dmg")
                    return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")
                if cmd[:2] == ["/usr/bin/hdiutil", "verify"]:
                    return subprocess.CompletedProcess(cmd, 0)
                raise AssertionError(f"Unexpected command: {cmd}")

            with contextlib.ExitStack() as stack:
                stack.enter_context(mock.patch.object(bma.sys, "platform", "darwin"))
                stack.enter_context(
                    mock.patch.object(
                        bma.shutil,
                        "which",
                        side_effect=lambda name: (
                            f"/usr/bin/{name}" if name in {"hdiutil", "ditto"} else None
                        ),
                    )
                )
                stack.enter_context(
                    mock.patch.object(bma.subprocess, "run", side_effect=fake_run_retry)
                )
                mock_sleep = stack.enter_context(mock.patch.object(bma.time, "sleep"))
                result = bma.create_macos_dmg(app_path, out_dmg, self.version)

            self.assertEqual(result, out_dmg)
            self.assertEqual(out_dmg.read_bytes(), b"new-verified-dmg")
            self.assertEqual(create_attempts, 2)
            for kw in create_kwargs:
                self.assertEqual(kw.get("encoding"), "utf-8")
                self.assertEqual(kw.get("errors"), "replace")
            mock_sleep.assert_called_once()
            self.assertEqual(calls[0][:2], ["/usr/bin/ditto", "--norsrc"])
            self.assertIn("-fs", calls[1])
            self.assertIn("HFS+", calls[1])
            self.assertEqual(calls[-1][:2], ["/usr/bin/hdiutil", "verify"])

            # Failure during hdiutil create must NOT delete existing out_dmg
            def fake_run_fail(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
                if cmd[0] == "/usr/bin/ditto":
                    Path(cmd[-1]).mkdir(parents=True, exist_ok=True)
                    return subprocess.CompletedProcess(cmd, 0)
                if cmd[:2] == ["/usr/bin/hdiutil", "create"]:
                    return subprocess.CompletedProcess(
                        cmd, 1, stdout="", stderr="hdiutil: create failed - No space left on device"
                    )
                raise AssertionError(f"Unexpected command: {cmd}")

            with contextlib.ExitStack() as stack:
                stack.enter_context(mock.patch.object(bma.sys, "platform", "darwin"))
                stack.enter_context(
                    mock.patch.object(
                        bma.shutil,
                        "which",
                        side_effect=lambda name: (
                            f"/usr/bin/{name}" if name in {"hdiutil", "ditto"} else None
                        ),
                    )
                )
                stack.enter_context(
                    mock.patch.object(bma.subprocess, "run", side_effect=fake_run_fail)
                )
                with self.assertRaisesRegex(RuntimeError, "No space left on device"):
                    bma.create_macos_dmg(app_path, out_dmg, self.version)
            self.assertEqual(out_dmg.read_bytes(), b"new-verified-dmg")

    def test_install_app_bundle_replaces_dir_symlink_and_restores_on_failure(self) -> None:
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

            # Replace a valid symlink without crashing or following the symlink target
            symlink_apps = tmp / "SymlinkApps"
            symlink_apps.mkdir()
            real_other = tmp / "DoNotDelete"
            real_other.mkdir()
            (real_other / "keep.txt").write_text("safe", encoding="utf-8")
            os.symlink(real_other, symlink_apps / "TextCrag.app")

            installed_sym = bma.install_app_bundle(src_app, symlink_apps)
            self.assertFalse(installed_sym.is_symlink())
            self.assertEqual((installed_sym / "Contents" / "MacOS" / "textcrag").read_bytes(), b"v2")
            self.assertTrue((real_other / "keep.txt").is_file())

            # Replace a broken symlink cleanly
            broken_apps = tmp / "BrokenSymlinkApps"
            broken_apps.mkdir()
            os.symlink(tmp / "nonexistent-target", broken_apps / "TextCrag.app")
            installed_broken = bma.install_app_bundle(src_app, broken_apps)
            self.assertFalse(installed_broken.is_symlink())
            self.assertEqual((installed_broken / "Contents" / "MacOS" / "textcrag").read_bytes(), b"v2")

            # Backup is restored if replacing rename fails
            restore_dir = tmp / "RestoreTest"
            restore_dir.mkdir()
            existing = restore_dir / "TextCrag.app"
            (existing / "Contents").mkdir(parents=True)
            (existing / "Contents" / "sentinel.txt").write_text("original", encoding="utf-8")
            backup_stage = tmp / "BackupStage"
            backup_stage.mkdir()
            missing_staged = backup_stage / "Missing.app"
            with self.assertRaises(FileNotFoundError):
                bma._replace_bundle_safely(missing_staged, existing, backup_stage)
            self.assertEqual((existing / "Contents" / "sentinel.txt").read_text(encoding="utf-8"), "original")

    def test_helper_metadata_and_cli_helpers(self) -> None:
        self.assertEqual(bma.min_macos_version_for_targets(["aarch64-apple-darwin"]), "11.0")
        self.assertEqual(bma.min_macos_version_for_targets(["x86_64-apple-darwin"]), "10.15")
        self.assertEqual(bma.min_macos_version_for_targets(list(bma.UNIVERSAL_TARGETS)), "10.15")
        self.assertEqual(bma.arch_label_for_targets(["aarch64-apple-darwin"]), "arm64")
        self.assertEqual(bma.arch_label_for_targets(["x86_64-apple-darwin"]), "x86_64")
        self.assertEqual(bma.arch_label_for_targets(list(bma.UNIVERSAL_TARGETS)), "universal")

        # Relative paths resolve against cwd (not ROOT) and expand ~
        rel = Path("relative_out")
        self.assertEqual(bma.resolve_cli_path(rel), Path.cwd() / rel)
        self.assertEqual(bma.resolve_cli_path(Path("~/custom_out")), Path.home() / "custom_out")

        # Skip-build follow-up command preserves profile/target/universal flags
        ns = argparse.Namespace(
            universal=True,
            target=None,
            binary=None,
            profile="debug",
            bundle_id=bma.DEFAULT_BUNDLE_ID,
            no_sign=False,
            sign="-",
            release_notices=True,
        )
        cmd = bma.format_skip_build_install_command(ns, bma.ROOT / "target" / "macos")
        self.assertIn("--universal", cmd)
        self.assertIn("--skip-build", cmd)
        self.assertIn("--profile debug", cmd)
        self.assertIn("--release-notices", cmd)
        self.assertIn("--install", cmd)
        self.assertNotIn("MACOSX_DEPLOYMENT_TARGET=", cmd)

        cmd_with_deploy = bma.format_skip_build_install_command(
            ns, bma.ROOT / "target" / "macos", deployment_target=" 13.5 "
        )
        self.assertTrue(cmd_with_deploy.startswith("MACOSX_DEPLOYMENT_TARGET=13.5 python3 "))

    def test_build_cargo_binary_sets_macosx_deployment_target_and_respects_override(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            target_dir = Path(td)
            for triple in bma.UNIVERSAL_TARGETS:
                bin_path = target_dir / triple / "release" / bma.EXECUTABLE_NAME
                bin_path.parent.mkdir(parents=True, exist_ok=True)
                bin_path.write_bytes(b"fake-binary")

            recorded: list[tuple[list[str], dict[str, object]]] = []

            def fake_run(cmd: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                recorded.append((list(cmd), dict(kwargs)))
                return subprocess.CompletedProcess(cmd, 0)

            base_env = {k: v for k, v in os.environ.items() if k != "MACOSX_DEPLOYMENT_TARGET"}
            with mock.patch.dict(os.environ, base_env, clear=True):
                with mock.patch.object(bma, "load_target_directory", return_value=target_dir):
                    with mock.patch.object(bma.subprocess, "run", side_effect=fake_run):
                        arm_bin = bma.build_cargo_binary(
                            "aarch64-apple-darwin", explicit_target=True, profile="release"
                        )
                        x64_bin = bma.build_cargo_binary(
                            "x86_64-apple-darwin", explicit_target=True, profile="release"
                        )
                        self.assertNotIn("MACOSX_DEPLOYMENT_TARGET", os.environ)

            self.assertEqual(arm_bin, target_dir / "aarch64-apple-darwin" / "release" / "textcrag")
            self.assertEqual(x64_bin, target_dir / "x86_64-apple-darwin" / "release" / "textcrag")
            self.assertEqual(len(recorded), 2)
            arm_env = recorded[0][1]["env"]
            x64_env = recorded[1][1]["env"]
            self.assertIsInstance(arm_env, dict)
            self.assertIsInstance(x64_env, dict)
            self.assertEqual(arm_env["MACOSX_DEPLOYMENT_TARGET"], "11.0")
            self.assertEqual(x64_env["MACOSX_DEPLOYMENT_TARGET"], "10.15")
            self.assertEqual(recorded[0][1]["cwd"], bma.ROOT)
            self.assertIs(recorded[0][1]["check"], True)

            # Explicit caller override in os.environ must be respected for both architectures
            recorded.clear()
            override_env = dict(base_env)
            override_env["MACOSX_DEPLOYMENT_TARGET"] = "13.5"
            with mock.patch.dict(os.environ, override_env, clear=True):
                with mock.patch.object(bma, "load_target_directory", return_value=target_dir):
                    with mock.patch.object(bma.subprocess, "run", side_effect=fake_run):
                        bma.build_cargo_binary(
                            "aarch64-apple-darwin", explicit_target=True, profile="release"
                        )
                        bma.build_cargo_binary(
                            "x86_64-apple-darwin", explicit_target=True, profile="release"
                        )

            self.assertEqual(len(recorded), 2)
            self.assertEqual(recorded[0][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "13.5")
            self.assertEqual(recorded[1][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "13.5")

            # Whitespace-only override falls back to the target default
            recorded.clear()
            ws_env = dict(base_env)
            ws_env["MACOSX_DEPLOYMENT_TARGET"] = "   \t "
            with mock.patch.dict(os.environ, ws_env, clear=True):
                with mock.patch.object(bma, "load_target_directory", return_value=target_dir):
                    with mock.patch.object(bma.subprocess, "run", side_effect=fake_run):
                        bma.build_cargo_binary(
                            "aarch64-apple-darwin", explicit_target=True, profile="release"
                        )
                        bma.build_cargo_binary(
                            "x86_64-apple-darwin", explicit_target=True, profile="release"
                        )

            self.assertEqual(len(recorded), 2)
            self.assertEqual(recorded[0][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "11.0")
            self.assertEqual(recorded[1][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "10.15")

            # Padded override is trimmed before passing to cargo
            recorded.clear()
            padded_env = dict(base_env)
            padded_env["MACOSX_DEPLOYMENT_TARGET"] = " 13.5 "
            with mock.patch.dict(os.environ, padded_env, clear=True):
                with mock.patch.object(bma, "load_target_directory", return_value=target_dir):
                    with mock.patch.object(bma.subprocess, "run", side_effect=fake_run):
                        bma.build_cargo_binary(
                            "aarch64-apple-darwin", explicit_target=True, profile="release"
                        )
                        bma.build_cargo_binary(
                            "x86_64-apple-darwin", explicit_target=True, profile="release"
                        )

            self.assertEqual(len(recorded), 2)
            self.assertEqual(recorded[0][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "13.5")
            self.assertEqual(recorded[1][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "13.5")

            # Lower override clamps at the target floor (arm64 >= 11.0, x86_64 >= 10.15)
            recorded.clear()
            low_env = dict(base_env)
            low_env["MACOSX_DEPLOYMENT_TARGET"] = "10.15"
            with mock.patch.dict(os.environ, low_env, clear=True):
                with mock.patch.object(bma, "load_target_directory", return_value=target_dir):
                    with mock.patch.object(bma.subprocess, "run", side_effect=fake_run):
                        bma.build_cargo_binary(
                            "aarch64-apple-darwin", explicit_target=True, profile="release"
                        )
                        bma.build_cargo_binary(
                            "x86_64-apple-darwin", explicit_target=True, profile="release"
                        )

            self.assertEqual(len(recorded), 2)
            self.assertEqual(recorded[0][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "11.0")
            self.assertEqual(recorded[1][1]["env"]["MACOSX_DEPLOYMENT_TARGET"], "10.15")

            # Malformed override raises ValueError before invoking cargo
            recorded.clear()
            bad_env = dict(base_env)
            bad_env["MACOSX_DEPLOYMENT_TARGET"] = "not-a-version"
            with mock.patch.dict(os.environ, bad_env, clear=True):
                with mock.patch.object(bma, "load_target_directory", return_value=target_dir):
                    with mock.patch.object(bma.subprocess, "run", side_effect=fake_run):
                        with self.assertRaisesRegex(ValueError, "Invalid macOS deployment target"):
                            bma.build_cargo_binary(
                                "aarch64-apple-darwin", explicit_target=True, profile="release"
                            )
            self.assertEqual(recorded, [])

    def test_effective_min_macos_version_and_info_plist_sync(self) -> None:
        arm64 = ["aarch64-apple-darwin"]
        x64 = ["x86_64-apple-darwin"]
        univ = list(bma.UNIVERSAL_TARGETS)

        # None and whitespace-only fall back to target floor
        for blank in (None, "", "   ", "\t\n"):
            self.assertEqual(bma.effective_min_macos_version(arm64, blank), "11.0")
            self.assertEqual(bma.effective_min_macos_version(x64, blank), "10.15")
            self.assertEqual(bma.effective_min_macos_version(univ, blank), "10.15")

        # Padded higher override normalizes whitespace & canonicalizes X / leading zeros
        self.assertEqual(bma.effective_min_macos_version(arm64, " 13.5 "), "13.5")
        self.assertEqual(bma.effective_min_macos_version(x64, " 13.5 "), "13.5")
        self.assertEqual(bma.effective_min_macos_version(univ, " 13.5.1 "), "13.5.1")
        self.assertEqual(bma.effective_min_macos_version(arm64, "14"), "14.0")
        self.assertEqual(bma.effective_min_macos_version(arm64, "11.01"), "11.1")
        self.assertEqual(bma.effective_min_macos_version(arm64, "014.0"), "14.0")
        self.assertEqual(bma.effective_min_macos_version(arm64, "12.00"), "12.0")
        self.assertEqual(bma.effective_min_macos_version(arm64, "14.0.0"), "14.0")
        self.assertEqual(bma.effective_min_macos_version(x64, "11.0"), "11.0")

        # build_info_plist canonicalizes bare/leading-zero min_macos_version directly
        plist_canon = plistlib.loads(bma.build_info_plist(self.version, min_macos_version="014"))
        self.assertEqual(plist_canon["LSMinimumSystemVersion"], "14.0")

        # Lower or equal overrides clamp to base floor
        self.assertEqual(bma.effective_min_macos_version(arm64, "10.15"), "11.0")
        self.assertEqual(bma.effective_min_macos_version(arm64, "10.15.7"), "11.0")
        self.assertEqual(bma.effective_min_macos_version(arm64, "11.0"), "11.0")
        self.assertEqual(bma.effective_min_macos_version(arm64, "11.0.0"), "11.0")
        self.assertEqual(bma.effective_min_macos_version(x64, "10.14"), "10.15")
        self.assertEqual(bma.effective_min_macos_version(univ, "10.14.6"), "10.15")

        # Malformed or pre-Mac OS X (< 10) overrides raise ValueError
        for bad_ver in (
            "0",
            "0.0",
            "0.0.0",
            "9.0",
            "not-a-version",
            "13.5.1.0",
            "13.",
            ".13",
            "13..5",
            "-13.5",
            "13.5-beta",
            "13.5; rm -rf /",
        ):
            with self.assertRaisesRegex(ValueError, "Invalid macOS deployment target"):
                bma.effective_min_macos_version(arm64, bad_ver)
            with self.assertRaisesRegex(ValueError, "Invalid macOS deployment target"):
                bma.build_info_plist(self.version, min_macos_version=bad_ver)

        # assemble_macos_app and verify_macos_app_bundle reflect min_macos_version in Info.plist
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            fake_bin = tmp / "textcrag"
            fake_bin.write_bytes(_make_fake_macho(self.version, arm64))
            fake_icns = tmp / "TextCrag.icns"
            fake_icns.write_bytes(bma.encode_icns_from_pngs(_make_valid_png_by_size()))

            app = bma.assemble_macos_app(
                binary=fake_bin,
                out_dir=tmp / "out_13_5",
                version=self.version,
                expected_targets=arm64,
                icns_path=fake_icns,
                sign_identity=None,
                min_macos_version=" 13.5 ",
            )
            plist_data = plistlib.loads((app / "Contents" / "Info.plist").read_bytes())
            self.assertEqual(plist_data["LSMinimumSystemVersion"], "13.5")

            bma.verify_macos_app_bundle(
                app,
                self.version,
                arm64,
                min_macos_version="13.5",
            )
            with self.assertRaisesRegex(RuntimeError, "LSMinimumSystemVersion"):
                bma.verify_macos_app_bundle(app, self.version, arm64)

            app_single = bma.assemble_macos_app(
                binary=fake_bin,
                out_dir=tmp / "out_14",
                version=self.version,
                expected_targets=arm64,
                icns_path=fake_icns,
                sign_identity=None,
                min_macos_version="14",
            )
            plist_14 = plistlib.loads((app_single / "Contents" / "Info.plist").read_bytes())
            self.assertEqual(plist_14["LSMinimumSystemVersion"], "14.0")
            bma.verify_macos_app_bundle(
                app_single,
                self.version,
                arm64,
                min_macos_version="14.0",
            )

            # main() propagates padded MACOSX_DEPLOYMENT_TARGET to Info.plist
            main_out = tmp / "main_out"
            env_with_padded = dict(os.environ)
            env_with_padded["MACOSX_DEPLOYMENT_TARGET"] = " 13.5 "
            with contextlib.ExitStack() as stack:
                stack.enter_context(mock.patch.dict(os.environ, env_with_padded, clear=True))
                stack.enter_context(
                    mock.patch.object(
                        bma,
                        "generate_macos_icns",
                        side_effect=lambda dst: dst.write_bytes(fake_icns.read_bytes()),
                    )
                )
                stack.enter_context(
                    mock.patch.object(
                        bma.sys,
                        "argv",
                        [
                            "build_macos_app.py",
                            "--target",
                            "aarch64-apple-darwin",
                            "--binary",
                            str(fake_bin),
                            "--no-sign",
                            "--out-dir",
                            str(main_out),
                        ],
                    )
                )
                rc = bma.main()
            self.assertEqual(rc, 0)
            main_plist = plistlib.loads(
                (main_out / "TextCrag.app" / "Contents" / "Info.plist").read_bytes()
            )
            self.assertEqual(main_plist["LSMinimumSystemVersion"], "13.5")

        # CLI fails fast with exit code 2 when MACOSX_DEPLOYMENT_TARGET is malformed
        script = SCRIPTS_DIR / "build_macos_app.py"
        bad_cli_env = dict(os.environ)
        bad_cli_env["MACOSX_DEPLOYMENT_TARGET"] = "not-a-version"
        proc = subprocess.run(
            [sys.executable, "-B", str(script), "--target", "aarch64-apple-darwin", "--skip-build"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=bad_cli_env,
        )
        self.assertEqual(proc.returncode, 2)
        self.assertIn("Invalid macOS deployment target", proc.stderr)

    def test_load_target_directory_uses_utf8_encoding(self) -> None:
        recorded_kwargs: list[dict[str, object]] = []

        def fake_check_output(cmd: list[str], **kwargs: object) -> str:
            recorded_kwargs.append(dict(kwargs))
            return '{"target_directory": "/tmp/textcrag-target"}'

        with mock.patch.object(bma.subprocess, "check_output", side_effect=fake_check_output):
            result = bma.load_target_directory()

        self.assertEqual(result, Path("/tmp/textcrag-target"))
        self.assertEqual(len(recorded_kwargs), 1)
        self.assertIs(recorded_kwargs[0].get("text"), True)
        self.assertEqual(recorded_kwargs[0].get("encoding"), "utf-8")


if __name__ == "__main__":
    unittest.main()
