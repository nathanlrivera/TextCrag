#!/usr/bin/env python3

"""Build and verify a drag-to-Applications macOS `TextCrag.app` bundle (and optional `.dmg`)."""

from __future__ import annotations

import argparse
import json
import os
import plistlib
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import package_release as pr  # noqa: E402

ROOT = pr.ROOT
APP_NAME = "TextCrag"
APP_BUNDLE_NAME = f"{APP_NAME}.app"
EXECUTABLE_NAME = "textcrag"
ICON_NAME = "TextCrag"
DEFAULT_BUNDLE_ID = "io.github.nathanlrivera.textcrag"
COPYRIGHT_TEXT = "Copyright 2026 Nathan Rivera. Licensed under the MIT License."
UNIVERSAL_TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin")

ICONSET_ENTRIES: tuple[tuple[str, int], ...] = (
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
)

ICNS_CHUNK_TYPES: tuple[tuple[bytes, int], ...] = (
    (b"icp4", 16),
    (b"ic11", 32),
    (b"icp5", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
)

MACHO_MAGICS = (
    b"\xfe\xed\xfa\xce",
    b"\xfe\xed\xfa\xcf",
    b"\xce\xfa\xed\xfe",
    b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe",
    b"\xca\xfe\xba\xbf",
)


def is_darwin_target(target: str) -> bool:
    return "apple-darwin" in target


def min_macos_version_for_targets(targets: list[str]) -> str:
    if targets == ["aarch64-apple-darwin"]:
        return "11.0"
    return "10.15"


def arch_label_for_targets(targets: list[str]) -> str:
    if len(targets) > 1:
        return "universal"
    t = targets[0]
    if t.startswith("aarch64-"):
        return "arm64"
    if t.startswith("x86_64-"):
        return "x86_64"
    return t


def _png_chunk(chunk_type: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(chunk_type)
    crc = zlib.crc32(data, crc) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + chunk_type + data + struct.pack(">I", crc)


def encode_rgba_png(width: int, height: int, rgba: bytes) -> bytes:
    """Encode straight RGBA pixel bytes into a valid 8-bit RGBA PNG using Python stdlib only."""
    if width <= 0 or height <= 0:
        raise ValueError(f"Invalid PNG dimensions: {width}x{height}")
    expected_len = width * height * 4
    if len(rgba) != expected_len:
        raise ValueError(f"Expected {expected_len} RGBA bytes for {width}x{height}, got {len(rgba)}")

    stride = width * 4
    raw = bytearray((stride + 1) * height)
    mv = memoryview(rgba)
    dst_off = 0
    for y in range(height):
        raw[dst_off] = 0  # Filter type 0 (None)
        dst_off += 1
        src_off = y * stride
        raw[dst_off : dst_off + stride] = mv[src_off : src_off + stride]
        dst_off += stride

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    compressed = zlib.compress(bytes(raw), level=9)
    return (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"sRGB", b"\x00")
        + _png_chunk(b"IDAT", compressed)
        + _png_chunk(b"IEND", b"")
    )


def encode_icns_from_pngs(png_by_size: dict[int, bytes]) -> bytes:
    """Encode a modern PNG-backed Apple `.icns` container from `{size: png_bytes}`."""
    chunks: list[bytes] = []
    for ostype, size in ICNS_CHUNK_TYPES:
        png = png_by_size.get(size)
        if not png:
            raise ValueError(f"Missing {size}x{size} PNG required for .icns chunk {ostype!r}")
        if not png.startswith(b"\x89PNG\r\n\x1a\n"):
            raise ValueError(f"Invalid PNG payload for size {size}")
        chunks.append(ostype + struct.pack(">I", 8 + len(png)) + png)
    body = b"".join(chunks)
    return b"icns" + struct.pack(">I", 8 + len(body)) + body


def verify_icns_bytes(data: bytes, label: str) -> None:
    if len(data) < 16 or not data.startswith(b"icns"):
        raise RuntimeError(f"Invalid .icns header in {label}")
    declared_len = struct.unpack(">I", data[4:8])[0]
    if declared_len != len(data):
        raise RuntimeError(
            f"Corrupt .icns length in {label}: header says {declared_len}, actual is {len(data)}"
        )


def rasterize_macos_icon_pngs(sizes: list[int]) -> dict[int, bytes]:
    """Rasterize macOS HIG Basalt Monolith PNGs using `crates/textcrag/src/brand/icon_gen.rs`."""
    icon_gen_rs = ROOT / "crates" / "textcrag" / "src" / "brand" / "icon_gen.rs"
    if not icon_gen_rs.is_file():
        raise FileNotFoundError(f"Brand icon generator source not found at {icon_gen_rs}")

    unique_sizes = sorted(set(sizes))
    with tempfile.TemporaryDirectory(prefix="textcrag_icns_") as td:
        tmp = Path(td)
        driver_rs = tmp / "gen_icon.rs"
        driver_bin = tmp / "gen_icon"
        icon_gen_literal = str(icon_gen_rs.resolve()).replace("\\", "\\\\").replace('"', '\\"')
        driver_rs.write_bytes(
            (
                f'include!("{icon_gen_literal}");\n'
                "fn main() {\n"
                "    let mut args = std::env::args().skip(1);\n"
                '    let out_dir = std::path::PathBuf::from(args.next().expect("out_dir"));\n'
                "    for raw in args {\n"
                '        let sz: u32 = raw.parse().expect("size");\n'
                "        let rgba = rasterize_icon_rgba(sz, true);\n"
                '        let out_path = out_dir.join(format!("{sz}.rgba"));\n'
                '        std::fs::write(&out_path, &rgba).expect("write rgba");\n'
                "    }\n"
                "}\n"
            ).encode("utf-8")
        )
        subprocess.run(
            [
                "rustc",
                "--edition=2021",
                "-O",
                "-A",
                "dead_code",
                "-o",
                str(driver_bin),
                str(driver_rs),
            ],
            cwd=ROOT,
            check=True,
        )
        subprocess.run(
            [str(driver_bin), str(tmp), *(str(sz) for sz in unique_sizes)],
            cwd=ROOT,
            check=True,
        )

        png_by_size: dict[int, bytes] = {}
        for sz in unique_sizes:
            rgba = (tmp / f"{sz}.rgba").read_bytes()
            png_by_size[sz] = encode_rgba_png(sz, sz, rgba)
        return png_by_size


def generate_macos_icns(out_icns: Path) -> None:
    """Generate a deterministic multi-resolution Apple `.icns` icon with all 10 Retina entries."""
    sizes = sorted({sz for _, sz in ICONSET_ENTRIES})
    png_by_size = rasterize_macos_icon_pngs(sizes)
    out_icns.parent.mkdir(parents=True, exist_ok=True)
    icns_bytes = encode_icns_from_pngs(png_by_size)
    out_icns.write_bytes(icns_bytes)
    verify_icns_bytes(out_icns.read_bytes(), str(out_icns))


def build_info_plist(
    version: str,
    bundle_id: str = DEFAULT_BUNDLE_ID,
    min_macos_version: str = "11.0",
) -> bytes:
    """Build valid XML `Info.plist` bytes for `TextCrag.app`."""
    plist_data = {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": APP_NAME,
        "CFBundleExecutable": EXECUTABLE_NAME,
        "CFBundleIconFile": ICON_NAME,
        "CFBundleIdentifier": bundle_id,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": APP_NAME,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSApplicationCategoryType": "public.app-category.developer-tools",
        "LSMinimumSystemVersion": min_macos_version,
        "NSHighResolutionCapable": True,
        "NSHumanReadableCopyright": COPYRIGHT_TEXT,
        "NSSupportsAutomaticGraphicsSwitching": True,
    }
    return plistlib.dumps(plist_data, fmt=plistlib.FMT_XML, sort_keys=True)


def verify_macos_binary_bytes(
    data: bytes,
    label: str,
    expected_version: str,
    expected_targets: list[str],
) -> None:
    """Verify Mach-O magic and `TEXTCRAG_BUILD_PROVENANCE` marker(s) for single or universal binaries."""
    if not any(data.startswith(magic) for magic in MACHO_MAGICS):
        raise RuntimeError(f"Binary {label} is not a Mach-O executable.")

    expected_markers = sorted(
        f"version={expected_version};target={target}" for target in expected_targets
    )
    found_markers = sorted(
        {
            m.decode("ascii", errors="replace")
            for m in re.findall(rb"TEXTCRAG_BUILD_PROVENANCE:([^\x00\r\n]{1,256})\x00", data)
        }
    )
    if found_markers != expected_markers:
        raise RuntimeError(
            f"Binary {label} provenance {found_markers or ['<missing>']} does not match "
            f"expected {expected_markers}."
        )


def verify_macos_app_bundle(
    app_path: Path,
    expected_version: str,
    expected_targets: list[str],
    expected_bundle_id: str = DEFAULT_BUNDLE_ID,
    expected_extra_resources: dict[str, bytes] | None = None,
) -> None:
    """Validate structure, permissions, `Info.plist`, `.icns`, legal notices, and Mach-O provenance."""
    contents = app_path / "Contents"
    plist_path = contents / "Info.plist"
    pkginfo_path = contents / "PkgInfo"
    exe_path = contents / "MacOS" / EXECUTABLE_NAME
    icns_path = contents / "Resources" / f"{ICON_NAME}.icns"

    required_files = [
        plist_path,
        pkginfo_path,
        exe_path,
        icns_path,
        contents / "Resources" / "LICENSE",
        contents / "Resources" / "THIRD-PARTY-NOTICES.md",
        contents / "Resources" / "TRADEMARKS.md",
        contents / "Resources" / "licenses" / "OFL-IBMPlex.txt",
        contents / "Resources" / "licenses" / "OFL-Noto.txt",
        contents / "Resources" / "licenses" / "highlight-queries-NOTICES.txt",
    ]
    for path in required_files:
        if not path.is_file() or path.stat().st_size == 0:
            raise RuntimeError(f"macOS app bundle missing or empty required file: {path}")

    if expected_extra_resources:
        resources_dir = contents / "Resources"
        for rel, expected_bytes in expected_extra_resources.items():
            dst = resources_dir / rel
            if not dst.is_file() or dst.stat().st_size == 0:
                raise RuntimeError(f"macOS app bundle missing required release notice: {dst}")
            if dst.read_bytes() != expected_bytes:
                raise RuntimeError(
                    f"macOS app bundle resource {dst} does not match expected upstream/source bytes"
                )

    mode = exe_path.stat().st_mode
    if not (mode & stat.S_IXUSR):
        raise RuntimeError(f"App bundle executable is not marked executable: {exe_path}")

    if pkginfo_path.read_bytes() != b"APPL????":
        raise RuntimeError(f"Unexpected Contents/PkgInfo bytes in {pkginfo_path}")

    parsed = plistlib.loads(plist_path.read_bytes())
    expected_plist_values = {
        "CFBundleName": APP_NAME,
        "CFBundleDisplayName": APP_NAME,
        "CFBundleExecutable": EXECUTABLE_NAME,
        "CFBundleIconFile": ICON_NAME,
        "CFBundleIdentifier": expected_bundle_id,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": expected_version,
        "CFBundleVersion": expected_version,
        "NSHighResolutionCapable": True,
    }
    for key, expected_val in expected_plist_values.items():
        if parsed.get(key) != expected_val:
            raise RuntimeError(
                f"Info.plist key {key!r} is {parsed.get(key)!r}, expected {expected_val!r}"
            )

    verify_icns_bytes(icns_path.read_bytes(), str(icns_path))
    verify_macos_binary_bytes(
        exe_path.read_bytes(),
        str(exe_path),
        expected_version,
        expected_targets,
    )

    plutil = shutil.which("plutil")
    if plutil and sys.platform == "darwin":
        subprocess.run([plutil, "-lint", "-s", str(plist_path)], check=True)


def load_target_directory() -> Path:
    """Resolve Cargo's target directory offline without fetching non-host dependencies."""
    out = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"],
        text=True,
        cwd=ROOT,
    )
    return Path(json.loads(out)["target_directory"])


def build_cargo_binary(target: str, explicit_target: bool, profile: str) -> Path:
    cmd = ["cargo", "build", "--locked", "-p", "textcrag"]
    if profile == "release":
        cmd.append("--release")
    if explicit_target:
        cmd.extend(["--target", target])
    print(f"Running: {' '.join(cmd)}")
    subprocess.run(cmd, cwd=ROOT, check=True)

    target_dir = load_target_directory()
    profile_dir = "release" if profile == "release" else "debug"
    if explicit_target:
        binary = target_dir / target / profile_dir / EXECUTABLE_NAME
    else:
        binary = target_dir / profile_dir / EXECUTABLE_NAME
        if not binary.is_file():
            binary = target_dir / target / profile_dir / EXECUTABLE_NAME
    if not binary.is_file():
        raise FileNotFoundError(f"Compiled binary not found at {binary}")
    return binary


def resolve_existing_binary(
    target: str,
    explicit_target: str | None,
    explicit_binary: Path | None,
    profile: str,
) -> Path:
    if explicit_binary is not None:
        binary = explicit_binary if explicit_binary.is_absolute() else (ROOT / explicit_binary)
        if not binary.is_file():
            raise FileNotFoundError(f"Binary not found at {binary}")
        return binary

    target_dir = load_target_directory()
    if profile == "release":
        return pr.resolve_release_binary(target_dir, target, explicit_target, None, "")

    target_bin = target_dir / target / "debug" / EXECUTABLE_NAME
    if explicit_target is not None:
        if not target_bin.is_file():
            raise FileNotFoundError(f"Debug binary not found at {target_bin}")
        return target_bin
    host_bin = target_dir / "debug" / EXECUTABLE_NAME
    if host_bin.is_file():
        return host_bin
    if target_bin.is_file():
        return target_bin
    raise FileNotFoundError(f"Debug binary not found at {host_bin} or {target_bin}")


def bundle_resource_files() -> list[tuple[Path, str]]:
    return [
        (ROOT / "LICENSE", "LICENSE"),
        (ROOT / "THIRD-PARTY-NOTICES.md", "THIRD-PARTY-NOTICES.md"),
        (ROOT / "TRADEMARKS.md", "TRADEMARKS.md"),
        (
            ROOT / "crates" / "textcrag" / "assets" / "fonts" / "OFL.txt",
            "licenses/OFL-IBMPlex.txt",
        ),
        (
            ROOT / "crates" / "textcrag" / "assets" / "fonts" / "OFL-Noto.txt",
            "licenses/OFL-Noto.txt",
        ),
        (
            ROOT / pr.QUERY_NOTICES_REL,
            "licenses/highlight-queries-NOTICES.txt",
        ),
    ]


def collect_release_notice_files(expected_targets: list[str]) -> list[tuple[Path, str]]:
    """Collect full target-scoped third-party release notices (matching `package_release.py`)."""
    meta = pr.load_cargo_metadata()
    pr.assert_no_libgit2_in_graph(meta)
    target_dir = Path(meta["target_directory"])
    lock_sha256 = pr.sha256_file(ROOT / "Cargo.lock")

    query_notices_path = ROOT / pr.QUERY_NOTICES_REL
    pr.validate_query_notices_text(
        query_notices_path.read_text(encoding="utf-8"),
        str(query_notices_path),
    )

    extra: list[tuple[Path, str]] = []
    single_target = len(expected_targets) == 1
    uses_regex_unicode = False
    for target in expected_targets:
        expected_deps = pr.expected_runtime_deps(target)
        html_path = target_dir / f"THIRD-PARTY-LICENSES-{target}.html"
        pr.generate_third_party_html(target, html_path, lock_sha256)
        pr.validate_third_party_html(html_path, target, lock_sha256, expected_deps)
        rel_html = (
            "licenses/THIRD-PARTY-LICENSES.html"
            if single_target
            else f"licenses/THIRD-PARTY-LICENSES-{target}.html"
        )
        extra.append((html_path, rel_html))
        if pr.regex_syntax_uses_unicode_tables(target):
            uses_regex_unicode = True

    extra.append((pr.find_tree_sitter_icu_license(meta), "licenses/tree-sitter-ICU-LICENSE.txt"))
    if uses_regex_unicode:
        extra.append(
            (
                pr.find_regex_syntax_unicode_license(meta),
                "licenses/regex-syntax-UNICODE-LICENSE.txt",
            )
        )

    rust_prefix = "__resources__"
    for src_path, arc in pr.find_rust_stdlib_notices(rust_prefix):
        rel = arc.removeprefix(f"{rust_prefix}/")
        extra.append((src_path, rel))

    return extra


def assemble_macos_app(
    binary: Path,
    out_dir: Path,
    version: str,
    expected_targets: list[str],
    bundle_id: str = DEFAULT_BUNDLE_ID,
    icns_path: Path | None = None,
    sign_identity: str | None = "-",
    extra_resources: list[tuple[Path, str]] | None = None,
) -> Path:
    """Assemble, validate, and optionally sign `TextCrag.app` inside `out_dir`."""
    out_dir.mkdir(parents=True, exist_ok=True)
    verify_macos_binary_bytes(binary.read_bytes(), str(binary), version, expected_targets)

    stage_root = Path(tempfile.mkdtemp(prefix=".textcrag-app-stage-", dir=out_dir))
    staged_app = stage_root / APP_BUNDLE_NAME
    final_app = out_dir / APP_BUNDLE_NAME
    try:
        contents = staged_app / "Contents"
        macos_dir = contents / "MacOS"
        resources_dir = contents / "Resources"
        macos_dir.mkdir(parents=True)
        resources_dir.mkdir(parents=True)

        min_ver = min_macos_version_for_targets(expected_targets)
        (contents / "Info.plist").write_bytes(
            build_info_plist(version=version, bundle_id=bundle_id, min_macos_version=min_ver)
        )
        (contents / "PkgInfo").write_bytes(b"APPL????")

        dst_exe = macos_dir / EXECUTABLE_NAME
        shutil.copy2(binary, dst_exe)
        dst_exe.chmod(0o755)

        dst_icns = resources_dir / f"{ICON_NAME}.icns"
        if icns_path is not None:
            shutil.copy2(icns_path, dst_icns)
            verify_icns_bytes(dst_icns.read_bytes(), str(dst_icns))
        else:
            generate_macos_icns(dst_icns)

        all_resources = list(bundle_resource_files())
        expected_extra: dict[str, bytes] = {}
        if extra_resources:
            for src, rel in extra_resources:
                all_resources.append((src, rel))
                expected_extra[rel] = src.read_bytes()

        for src, rel in all_resources:
            if not src.is_file() or src.stat().st_size == 0:
                raise FileNotFoundError(f"Required resource file missing or empty: {src}")
            dst = resources_dir / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)

        if sign_identity is not None and sys.platform == "darwin":
            codesign = shutil.which("codesign")
            if not codesign:
                raise RuntimeError("`codesign` not found on PATH; pass --no-sign to skip signing.")
            subprocess.run(
                [codesign, "--force", "--deep", "--sign", sign_identity, str(staged_app)],
                check=True,
            )
            subprocess.run(
                [codesign, "--verify", "--deep", "--strict", str(staged_app)],
                check=True,
            )

        verify_macos_app_bundle(
            staged_app,
            expected_version=version,
            expected_targets=expected_targets,
            expected_bundle_id=bundle_id,
            expected_extra_resources=expected_extra or None,
        )

        if final_app.exists():
            shutil.rmtree(final_app)
        staged_app.rename(final_app)
    finally:
        shutil.rmtree(stage_root, ignore_errors=True)

    return final_app


def create_macos_dmg(app_path: Path, out_dmg: Path, version: str) -> Path:
    """Create a compressed drag-to-Applications `.dmg` containing `TextCrag.app`."""
    hdiutil = shutil.which("hdiutil")
    if not hdiutil or sys.platform != "darwin":
        raise RuntimeError("`hdiutil` is required on macOS to create a .dmg disk image.")

    out_dmg.parent.mkdir(parents=True, exist_ok=True)
    if out_dmg.exists():
        out_dmg.unlink()

    with tempfile.TemporaryDirectory(prefix=".textcrag-dmg-stage-", dir=out_dmg.parent) as td:
        stage = Path(td) / f"{APP_NAME}-{version}"
        stage.mkdir()
        ditto = shutil.which("ditto")
        if ditto:
            subprocess.run([ditto, str(app_path), str(stage / APP_BUNDLE_NAME)], check=True)
        else:
            shutil.copytree(app_path, stage / APP_BUNDLE_NAME, symlinks=True)
        os.symlink("/Applications", stage / "Applications")

        subprocess.run(
            [
                hdiutil,
                "create",
                "-volname",
                f"{APP_NAME} {version}",
                "-srcfolder",
                str(stage),
                "-ov",
                "-format",
                "UDZO",
                str(out_dmg),
            ],
            check=True,
        )
    return out_dmg


def install_app_bundle(app_path: Path, install_dir: Path) -> Path:
    """Copy `TextCrag.app` cleanly into `install_dir` (e.g. `~/Applications`)."""
    install_dir.mkdir(parents=True, exist_ok=True)
    stage_root = Path(tempfile.mkdtemp(prefix=".textcrag-install-", dir=install_dir))
    staged = stage_root / APP_BUNDLE_NAME
    target = install_dir / APP_BUNDLE_NAME
    try:
        ditto = shutil.which("ditto")
        if ditto and sys.platform == "darwin":
            subprocess.run([ditto, str(app_path), str(staged)], check=True)
        else:
            shutil.copytree(app_path, staged, symlinks=True)

        if target.exists():
            shutil.rmtree(target)
        staged.rename(target)
    finally:
        shutil.rmtree(stage_root, ignore_errors=True)
    return target


def directory_size_bytes(path: Path) -> int:
    total = 0
    for root_str, _dirs, files in os.walk(path):
        root_p = Path(root_str)
        for name in files:
            fp = root_p / name
            if not fp.is_symlink():
                total += fp.stat().st_size
    return total


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--target",
        help="Apple Darwin target triple (default: host triple from `rustc -vV`).",
    )
    parser.add_argument(
        "--universal",
        action="store_true",
        help="Build both aarch64-apple-darwin and x86_64-apple-darwin and combine via `lipo`.",
    )
    parser.add_argument(
        "--binary",
        type=Path,
        help="Path to a pre-built Mach-O `textcrag` executable (skips `cargo build`).",
    )
    parser.add_argument(
        "--skip-build",
        action="store_true",
        help="Skip `cargo build` and package the existing compiled binary from `target/`.",
    )
    parser.add_argument(
        "--profile",
        choices=("release", "debug"),
        default="release",
        help="Cargo build profile (default: release).",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=ROOT / "target" / "macos",
        help="Output directory for TextCrag.app and optional .dmg (default: target/macos).",
    )
    parser.add_argument(
        "--bundle-id",
        default=DEFAULT_BUNDLE_ID,
        help=f"macOS CFBundleIdentifier (default: {DEFAULT_BUNDLE_ID}).",
    )
    parser.add_argument(
        "--sign",
        default="-",
        help="codesign identity (default: '-' for ad-hoc signing).",
    )
    parser.add_argument(
        "--no-sign",
        action="store_true",
        help="Skip `codesign` signing of the .app bundle.",
    )
    parser.add_argument(
        "--dmg",
        action="store_true",
        help="Also create a compressed drag-to-Applications .dmg disk image.",
    )
    parser.add_argument(
        "--release-notices",
        action="store_true",
        help=(
            "Bundle full target-scoped third-party release notices (cargo-about HTML, "
            "ICU/Unicode notices, and Rust stdlib notices) inside Contents/Resources/licenses/."
        ),
    )
    parser.add_argument(
        "--install",
        action="store_true",
        help="Copy the built TextCrag.app directly into ~/Applications.",
    )
    parser.add_argument(
        "--install-dir",
        type=Path,
        default=Path.home() / "Applications",
        help="Destination folder for --install (default: ~/Applications).",
    )
    args = parser.parse_args()

    if args.universal and (args.target or args.binary):
        parser.error("--universal cannot be combined with --target or --binary.")

    version = pr.read_workspace_version(ROOT / "Cargo.toml")
    out_dir = args.out_dir if args.out_dir.is_absolute() else (ROOT / args.out_dir)

    with tempfile.TemporaryDirectory(prefix="textcrag_lipo_") as lipo_tmp:
        if args.universal:
            lipo = shutil.which("lipo")
            if not lipo:
                raise RuntimeError("`lipo` not found on PATH; required for --universal builds.")
            expected_targets = list(UNIVERSAL_TARGETS)
            slice_paths: list[Path] = []
            for triple in expected_targets:
                if args.skip_build:
                    slice_bin = resolve_existing_binary(triple, triple, None, args.profile)
                else:
                    slice_bin = build_cargo_binary(triple, explicit_target=True, profile=args.profile)
                verify_macos_binary_bytes(slice_bin.read_bytes(), str(slice_bin), version, [triple])
                slice_paths.append(slice_bin)

            binary = Path(lipo_tmp) / EXECUTABLE_NAME
            subprocess.run(
                [lipo, "-create", *(str(p) for p in slice_paths), "-output", str(binary)],
                check=True,
            )
        else:
            target = args.target or pr.detect_host_target()
            if not is_darwin_target(target):
                raise RuntimeError(
                    f"Target {target!r} is not a macOS Apple Darwin triple "
                    "(expected e.g. aarch64-apple-darwin or x86_64-apple-darwin)."
                )
            expected_targets = [target]
            if args.binary is not None or args.skip_build:
                binary = resolve_existing_binary(target, args.target, args.binary, args.profile)
            else:
                binary = build_cargo_binary(
                    target,
                    explicit_target=args.target is not None,
                    profile=args.profile,
                )

        extra_resources = (
            collect_release_notice_files(expected_targets) if args.release_notices else None
        )
        sign_identity = None if args.no_sign else args.sign
        app_path = assemble_macos_app(
            binary=binary,
            out_dir=out_dir,
            version=version,
            expected_targets=expected_targets,
            bundle_id=args.bundle_id,
            sign_identity=sign_identity,
            extra_resources=extra_resources,
        )

    size_mb = directory_size_bytes(app_path) / (1024 * 1024)
    arch_label = arch_label_for_targets(expected_targets)
    print(f"\nBuilt {app_path} ({size_mb:.1f} MiB, {arch_label}, v{version})")
    if sign_identity is not None and sys.platform == "darwin":
        sign_desc = "ad-hoc" if sign_identity == "-" else sign_identity
        print(f"Signed & verified with codesign ({sign_desc}).")

    if args.dmg:
        dmg_path = out_dir / f"{APP_NAME}-{version}-macos-{arch_label}.dmg"
        create_macos_dmg(app_path, dmg_path, version)
        dmg_mb = dmg_path.stat().st_size / (1024 * 1024)
        print(f"Created disk image: {dmg_path} ({dmg_mb:.1f} MiB)")

    if args.install:
        installed = install_app_bundle(app_path, args.install_dir.expanduser())
        print(f"Installed to: {installed}")
        print(
            f"Tip: symlink the CLI with:\n"
            f"  ln -sf \"{installed}/Contents/MacOS/{EXECUTABLE_NAME}\" /usr/local/bin/{EXECUTABLE_NAME}"
        )
    else:
        print(
            f"\nDrag into ~/Applications (or run `open \"{out_dir}\"` in Terminal),\n"
            f"or install directly with: python3 scripts/build_macos_app.py --skip-build --install"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
