#!/usr/bin/env python3

"""Build and verify a drag-to-Applications macOS `TextCrag.app` bundle (and optional `.dmg`)."""

from __future__ import annotations

import argparse
import json
import os
import plistlib
import re
import shlex
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time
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
ALLOWED_DARWIN_TARGETS = frozenset(UNIVERSAL_TARGETS)
BUNDLE_ID_RE = re.compile(r"^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$")
SEMVER_CORE_RE = re.compile(
    r"^([0-9]+\.[0-9]+\.[0-9]+)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$"
)
MACOS_VERSION_RE = re.compile(r"^[0-9]+(?:\.[0-9]+){0,2}$")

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

CPU_TYPE_X86_64 = 0x01000007
CPU_TYPE_ARM64 = 0x0100000C
TARGET_TO_CPUTYPE: dict[str, int] = {
    "aarch64-apple-darwin": CPU_TYPE_ARM64,
    "x86_64-apple-darwin": CPU_TYPE_X86_64,
}
THIN_MACHO64_MAGICS: dict[bytes, str] = {
    b"\xcf\xfa\xed\xfe": "<",
    b"\xfe\xed\xfa\xcf": ">",
}
FAT_MACHO_MAGICS: dict[bytes, tuple[int, str]] = {
    b"\xca\xfe\xba\xbe": (20, ">IIIII"),
    b"\xca\xfe\xba\xbf": (32, ">IIQQII"),
}
MAX_FAT_ARCH_SLICES = 16


def is_darwin_target(target: str) -> bool:
    return target in ALLOWED_DARWIN_TARGETS


def validate_darwin_target(target: str) -> str:
    if target not in ALLOWED_DARWIN_TARGETS:
        allowed = ", ".join(UNIVERSAL_TARGETS)
        raise ValueError(
            f"Unsupported macOS target triple {target!r} (allowed: {allowed})."
        )
    return target


def validate_darwin_targets(targets: list[str]) -> list[str]:
    if not targets:
        raise ValueError("Expected at least one macOS Darwin target triple.")
    validated = [validate_darwin_target(t) for t in targets]
    if len(set(validated)) != len(validated):
        raise ValueError(f"Duplicate macOS target triples are not allowed: {targets!r}")
    return validated


def validate_bundle_id(bundle_id: str) -> str:
    if not BUNDLE_ID_RE.fullmatch(bundle_id):
        raise ValueError(
            f"Invalid macOS bundle identifier {bundle_id!r}; expected reverse-DNS format "
            r"matching ^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$."
        )
    return bundle_id


def normalize_cf_bundle_version(version: str) -> str:
    """Return numeric `X.Y.Z` for Apple `CFBundleVersion` (stripping SemVer prerelease/build)."""
    m = SEMVER_CORE_RE.fullmatch(version)
    if not m:
        raise ValueError(f"Invalid SemVer version string {version!r} for Info.plist.")
    return m.group(1)


def resolve_cli_path(path: Path) -> Path:
    expanded = path.expanduser()
    return expanded if expanded.is_absolute() else (Path.cwd() / expanded)


def min_macos_version_for_targets(targets: list[str]) -> str:
    validated = validate_darwin_targets(targets)
    if validated == ["aarch64-apple-darwin"]:
        return "11.0"
    return "10.15"


def _parse_macos_version(version: str) -> tuple[int, int, int]:
    cleaned = version.strip()
    if not MACOS_VERSION_RE.fullmatch(cleaned):
        raise ValueError(
            f"Invalid macOS deployment target version {version!r}; "
            "expected numeric X, X.Y, or X.Y.Z."
        )
    parts = [int(p) for p in cleaned.split(".")]
    if parts[0] < 10:
        raise ValueError(
            f"Invalid macOS deployment target version {version!r}; "
            "major version must be >= 10."
        )
    while len(parts) < 3:
        parts.append(0)
    return (parts[0], parts[1], parts[2])


def _normalize_macos_version(version: str) -> str:
    """Canonicalize a macOS version string to `X.Y` (when patch == 0) or `X.Y.Z`."""
    major, minor, patch = _parse_macos_version(version)
    if patch == 0:
        return f"{major}.{minor}"
    return f"{major}.{minor}.{patch}"


def effective_min_macos_version(
    targets: list[str],
    deployment_target_override: str | None = None,
) -> str:
    """Return the canonical minimum macOS version, clamping overrides at the target floor."""
    base = min_macos_version_for_targets(targets)
    if deployment_target_override is None:
        return base
    cleaned = deployment_target_override.strip()
    if not cleaned:
        return base
    if _parse_macos_version(cleaned) > _parse_macos_version(base):
        return _normalize_macos_version(cleaned)
    return base


def arch_label_for_targets(targets: list[str]) -> str:
    validated = validate_darwin_targets(targets)
    if len(validated) > 1:
        return "universal"
    t = validated[0]
    if t == "aarch64-apple-darwin":
        return "arm64"
    return "x86_64"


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


def _validate_png_ihdr(png: bytes, expected_size: int, label: str) -> None:
    """Validate PNG signature, IHDR chunk structure/CRC, dimensions, and 8-bit RGBA format."""
    if len(png) < 33 or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError(f"Invalid PNG signature for {label}")
    ihdr_len = struct.unpack(">I", png[8:12])[0]
    if ihdr_len != 13 or png[12:16] != b"IHDR":
        raise ValueError(f"Invalid or missing PNG IHDR chunk for {label}")
    ihdr_crc = struct.unpack(">I", png[29:33])[0]
    expected_crc = zlib.crc32(png[12:29]) & 0xFFFFFFFF
    if ihdr_crc != expected_crc:
        raise ValueError(f"Corrupt PNG IHDR CRC for {label}")
    width, height, bit_depth, color_type, compression, filter_method, _interlace = struct.unpack(
        ">IIBBBBB", png[16:29]
    )
    if (width, height) != (expected_size, expected_size):
        raise ValueError(
            f"PNG dimensions for {label} are {width}x{height}, expected {expected_size}x{expected_size}"
        )
    if bit_depth != 8 or color_type != 6:
        raise ValueError(
            f"PNG format for {label} has bit_depth={bit_depth}, color_type={color_type}; "
            "expected 8-bit RGBA (bit_depth=8, color_type=6)"
        )
    if compression != 0 or filter_method != 0:
        raise ValueError(
            f"Unsupported PNG IHDR compression/filter ({compression}/{filter_method}) for {label}"
        )


def encode_icns_from_pngs(png_by_size: dict[int, bytes]) -> bytes:
    """Encode a modern PNG-backed Apple `.icns` container from `{size: png_bytes}`."""
    chunks: list[bytes] = []
    for ostype, size in ICNS_CHUNK_TYPES:
        png = png_by_size.get(size)
        if not png:
            raise ValueError(f"Missing {size}x{size} PNG required for .icns chunk {ostype!r}")
        _validate_png_ihdr(png, size, f".icns chunk {ostype!r} ({size}x{size})")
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

    expected_sizes = dict(ICNS_CHUNK_TYPES)
    seen_chunks: set[bytes] = set()
    offset = 8
    while offset < len(data):
        if offset + 8 > len(data):
            raise RuntimeError(f"Truncated .icns chunk header at offset {offset} in {label}")
        ostype = data[offset : offset + 4]
        chunk_len = struct.unpack(">I", data[offset + 4 : offset + 8])[0]
        if chunk_len < 8 or offset + chunk_len > len(data):
            raise RuntimeError(
                f"Corrupt .icns chunk length {chunk_len} for {ostype!r} at offset {offset} in {label}"
            )
        if ostype in seen_chunks:
            raise RuntimeError(f"Duplicate .icns chunk {ostype!r} in {label}")
        payload = data[offset + 8 : offset + chunk_len]
        if ostype in expected_sizes:
            try:
                _validate_png_ihdr(payload, expected_sizes[ostype], f"{label} chunk {ostype!r}")
            except ValueError as exc:
                raise RuntimeError(str(exc)) from exc
        seen_chunks.add(ostype)
        offset += chunk_len

    missing = [ostype for ostype, _ in ICNS_CHUNK_TYPES if ostype not in seen_chunks]
    if missing:
        raise RuntimeError(f"Missing required .icns chunk(s) {missing} in {label}")


def rasterize_macos_icon_pngs(sizes: list[int]) -> dict[int, bytes]:
    """Rasterize macOS HIG Basalt Monolith PNGs using `crates/textcrag/src/brand/icon_gen.rs`."""
    icon_gen_rs = ROOT / "crates" / "textcrag" / "src" / "brand" / "icon_gen.rs"
    if not icon_gen_rs.is_file():
        raise FileNotFoundError(f"Brand icon generator source not found at {icon_gen_rs}")

    unique_sizes = sorted(set(sizes))
    with tempfile.TemporaryDirectory(prefix="textcrag_icns_") as td:
        tmp = Path(td)
        shutil.copy2(icon_gen_rs, tmp / "icon_gen.rs")
        driver_rs = tmp / "gen_icon.rs"
        driver_bin = tmp / "gen_icon"
        driver_rs.write_bytes(
            (
                'include!("icon_gen.rs");\n'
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
    sizes = sorted({sz for _, sz in ICNS_CHUNK_TYPES})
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
    validate_bundle_id(bundle_id)
    normalized_min_ver = _normalize_macos_version(min_macos_version)
    cf_bundle_version = normalize_cf_bundle_version(version)
    # `CFBundleDocumentTypes` is intentionally omitted until macOS `kAEOpenDocuments` /
    # `application:openURLs:` handling is wired up (`winit 0.30.13` does not implement it).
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
        "CFBundleVersion": cf_bundle_version,
        "LSApplicationCategoryType": "public.app-category.developer-tools",
        "LSMinimumSystemVersion": normalized_min_ver,
        "NSHighResolutionCapable": True,
        "NSHumanReadableCopyright": COPYRIGHT_TEXT,
        "NSPrincipalClass": "NSApplication",
        "NSSupportsAutomaticGraphicsSwitching": True,
    }
    return plistlib.dumps(plist_data, fmt=plistlib.FMT_XML, sort_keys=True)


def _read_thin_macho64_cputype(data: bytes, offset: int, label: str) -> int:
    if offset + 32 > len(data):
        raise RuntimeError(f"Binary {label} is truncated; not a valid 64-bit Mach-O header.")
    magic = data[offset : offset + 4]
    endian = THIN_MACHO64_MAGICS.get(magic)
    if endian is None:
        raise RuntimeError(f"Binary {label} is not a 64-bit thin Mach-O executable.")
    return struct.unpack(f"{endian}I", data[offset + 4 : offset + 8])[0]


def verify_macos_binary_bytes(
    data: bytes,
    label: str,
    expected_version: str,
    expected_targets: list[str],
) -> None:
    """Verify Mach-O architecture/cputype and `TEXTCRAG_BUILD_PROVENANCE` marker(s)."""
    validated_targets = validate_darwin_targets(expected_targets)
    if len(data) < 8:
        raise RuntimeError(f"Binary {label} is not a Mach-O executable (too short).")

    magic = data[:4]
    expected_cputypes = sorted(TARGET_TO_CPUTYPE[t] for t in validated_targets)

    if len(validated_targets) == 1:
        if magic in FAT_MACHO_MAGICS:
            raise RuntimeError(
                f"Binary {label} is a universal/FAT binary, expected a thin Mach-O executable "
                f"for {validated_targets[0]}."
            )
        if magic not in THIN_MACHO64_MAGICS:
            raise RuntimeError(f"Binary {label} is not a Mach-O executable.")
        cputype = _read_thin_macho64_cputype(data, 0, label)
        if cputype != expected_cputypes[0]:
            raise RuntimeError(
                f"Binary {label} Mach-O cputype 0x{cputype:08x} does not match expected "
                f"0x{expected_cputypes[0]:08x} for {validated_targets[0]}."
            )
    else:
        if magic in THIN_MACHO64_MAGICS:
            raise RuntimeError(
                f"Binary {label} is a thin Mach-O binary, expected a universal FAT Mach-O "
                f"executable for {validated_targets}."
            )
        fat_spec = FAT_MACHO_MAGICS.get(magic)
        if fat_spec is None:
            raise RuntimeError(f"Binary {label} is not a Mach-O executable.")
        entry_size, entry_fmt = fat_spec
        nfat_arch = struct.unpack(">I", data[4:8])[0]
        if nfat_arch == 0 or nfat_arch > MAX_FAT_ARCH_SLICES:
            raise RuntimeError(
                f"Binary {label} has invalid FAT slice count {nfat_arch} "
                "(not a Mach-O universal executable; e.g. Java .class 0xCAFEBABE collision)."
            )
        if nfat_arch != len(validated_targets):
            raise RuntimeError(
                f"Binary {label} has {nfat_arch} FAT slice(s), expected {len(validated_targets)} "
                f"for {validated_targets}."
            )
        header_end = 8 + nfat_arch * entry_size
        if len(data) < header_end:
            raise RuntimeError(f"Binary {label} has a truncated Mach-O FAT header.")

        slice_cputypes: list[int] = []
        for idx in range(nfat_arch):
            off = 8 + idx * entry_size
            fields = struct.unpack(entry_fmt, data[off : off + entry_size])
            slice_cpu, _sub, slice_offset, slice_size = fields[0], fields[1], fields[2], fields[3]
            if slice_offset < header_end or slice_size < 32 or slice_offset + slice_size > len(data):
                raise RuntimeError(
                    f"Binary {label} FAT slice {idx} has out-of-bounds range "
                    f"(offset={slice_offset}, size={slice_size}, file_size={len(data)})."
                )
            inner_cpu = _read_thin_macho64_cputype(data, slice_offset, f"{label} slice {idx}")
            if inner_cpu != slice_cpu:
                raise RuntimeError(
                    f"Binary {label} FAT slice {idx} cputype 0x{slice_cpu:08x} disagrees with "
                    f"Mach-O header cputype 0x{inner_cpu:08x}."
                )
            slice_cputypes.append(slice_cpu)

        if sorted(slice_cputypes) != expected_cputypes:
            got_hex = [f"0x{c:08x}" for c in sorted(slice_cputypes)]
            exp_hex = [f"0x{c:08x}" for c in expected_cputypes]
            raise RuntimeError(
                f"Binary {label} FAT slice cputypes {got_hex} do not match expected {exp_hex}."
            )

    expected_markers = sorted(
        f"version={expected_version};target={target}" for target in validated_targets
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
    min_macos_version: str | None = None,
) -> None:
    """Validate structure, permissions, `Info.plist`, `.icns`, legal notices, and Mach-O provenance."""
    validate_bundle_id(expected_bundle_id)
    validated_targets = validate_darwin_targets(expected_targets)
    expected_min_ver = effective_min_macos_version(validated_targets, min_macos_version)

    contents = app_path / "Contents"
    plist_path = contents / "Info.plist"
    pkginfo_path = contents / "PkgInfo"
    exe_path = contents / "MacOS" / EXECUTABLE_NAME
    resources_dir = contents / "Resources"
    icns_path = resources_dir / f"{ICON_NAME}.icns"

    for path in (plist_path, pkginfo_path, exe_path, icns_path):
        if not path.is_file() or path.stat().st_size == 0:
            raise RuntimeError(f"macOS app bundle missing or empty required file: {path}")

    for src, rel in bundle_resource_files():
        dst = resources_dir / rel
        if not dst.is_file() or dst.stat().st_size == 0:
            raise RuntimeError(f"macOS app bundle missing or empty required file: {dst}")
        if not src.is_file() or src.stat().st_size == 0:
            raise FileNotFoundError(f"Repository legal/resource file missing or empty: {src}")
        if dst.read_bytes() != src.read_bytes():
            raise RuntimeError(
                f"macOS app bundle resource {dst} does not match repository source {src}"
            )

    if expected_extra_resources:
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
    if "CFBundleDocumentTypes" in parsed:
        raise RuntimeError(
            "Info.plist must not declare 'CFBundleDocumentTypes' until macOS "
            "kAEOpenDocuments / application:openURLs: handling is implemented"
        )
    expected_plist_values = {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleName": APP_NAME,
        "CFBundleDisplayName": APP_NAME,
        "CFBundleExecutable": EXECUTABLE_NAME,
        "CFBundleIconFile": ICON_NAME,
        "CFBundleIdentifier": expected_bundle_id,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": expected_version,
        "CFBundleVersion": normalize_cf_bundle_version(expected_version),
        "LSApplicationCategoryType": "public.app-category.developer-tools",
        "LSMinimumSystemVersion": expected_min_ver,
        "NSHighResolutionCapable": True,
        "NSHumanReadableCopyright": COPYRIGHT_TEXT,
        "NSPrincipalClass": "NSApplication",
        "NSSupportsAutomaticGraphicsSwitching": True,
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
        validated_targets,
    )

    plutil = shutil.which("plutil")
    if plutil and sys.platform == "darwin":
        subprocess.run([plutil, "-lint", "-s", str(plist_path)], check=True)


def load_target_directory() -> Path:
    """Resolve Cargo's target directory offline without fetching non-host dependencies."""
    out = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"],
        text=True,
        encoding="utf-8",
        cwd=ROOT,
    )
    return Path(json.loads(out)["target_directory"])


def build_cargo_binary(target: str, explicit_target: bool, profile: str) -> Path:
    validate_darwin_target(target)
    cmd = ["cargo", "build", "--locked", "-p", "textcrag"]
    if profile == "release":
        cmd.append("--release")
    if explicit_target:
        cmd.extend(["--target", target])
    env = os.environ.copy()
    deploy_target = effective_min_macos_version([target], env.get("MACOSX_DEPLOYMENT_TARGET"))
    env["MACOSX_DEPLOYMENT_TARGET"] = deploy_target
    print(f"Running: {' '.join(cmd)}")
    subprocess.run(cmd, cwd=ROOT, env=env, check=True)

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
    validate_darwin_target(target)
    if explicit_binary is not None:
        binary = resolve_cli_path(explicit_binary)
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


def collect_release_notice_files(
    expected_targets: list[str],
    staging_dir: Path | None = None,
) -> list[tuple[Path, str]]:
    """Collect full target-scoped third-party release notices (matching `package_release.py`)."""
    validated_targets = validate_darwin_targets(expected_targets)
    meta = pr.load_cargo_metadata()
    pr.assert_no_libgit2_in_graph(meta)
    html_root = staging_dir if staging_dir is not None else Path(meta["target_directory"])
    lock_sha256 = pr.sha256_file(ROOT / "Cargo.lock")

    query_notices_path = ROOT / pr.QUERY_NOTICES_REL
    pr.validate_query_notices_text(
        query_notices_path.read_text(encoding="utf-8"),
        str(query_notices_path),
    )

    extra: list[tuple[Path, str]] = []
    single_target = len(validated_targets) == 1
    uses_regex_unicode = False
    for target in validated_targets:
        expected_deps = pr.expected_runtime_deps(target)
        html_path = html_root / f"THIRD-PARTY-LICENSES-{target}.html"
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


def _replace_bundle_safely(staged: Path, target: Path, backup_dir: Path) -> None:
    """Replace `target` (dir, file, or symlink) with `staged`, restoring backup if rename fails."""
    backup: Path | None = None
    if target.exists() or target.is_symlink():
        backup = backup_dir / f"{target.name}.backup"
        target.rename(backup)
    try:
        staged.rename(target)
    except Exception:
        if (
            backup is not None
            and (backup.exists() or backup.is_symlink())
            and not (target.exists() or target.is_symlink())
        ):
            try:
                backup.rename(target)
            except OSError:
                pass
        raise


def assemble_macos_app(
    binary: Path,
    out_dir: Path,
    version: str,
    expected_targets: list[str],
    bundle_id: str = DEFAULT_BUNDLE_ID,
    icns_path: Path | None = None,
    sign_identity: str | None = "-",
    extra_resources: list[tuple[Path, str]] | None = None,
    min_macos_version: str | None = None,
) -> Path:
    """Assemble, validate, and optionally sign `TextCrag.app` inside `out_dir`."""
    validate_bundle_id(bundle_id)
    validated_targets = validate_darwin_targets(expected_targets)
    min_ver = effective_min_macos_version(validated_targets, min_macos_version)
    out_dir.mkdir(parents=True, exist_ok=True)
    verify_macos_binary_bytes(binary.read_bytes(), str(binary), version, validated_targets)

    stage_root = Path(tempfile.mkdtemp(prefix=".textcrag-app-stage-", dir=out_dir))
    staged_app = stage_root / APP_BUNDLE_NAME
    final_app = out_dir / APP_BUNDLE_NAME
    try:
        contents = staged_app / "Contents"
        macos_dir = contents / "MacOS"
        resources_dir = contents / "Resources"
        macos_dir.mkdir(parents=True)
        resources_dir.mkdir(parents=True)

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

        if sign_identity is not None:
            if sys.platform != "darwin":
                raise RuntimeError(
                    "Code signing requires macOS (`codesign`); pass --no-sign to skip signing on non-macOS hosts."
                )
            codesign = shutil.which("codesign")
            if not codesign:
                raise RuntimeError("`codesign` not found on PATH; pass --no-sign to skip signing.")
            xattr = shutil.which("xattr")
            if xattr:
                subprocess.run([xattr, "-cr", str(staged_app)], check=True)
            sign_cmd = [codesign, "--force", "--sign", sign_identity]
            if sign_identity != "-":
                sign_cmd.extend(["--options", "runtime", "--timestamp"])
            sign_cmd.append(str(staged_app))
            subprocess.run(sign_cmd, check=True)
            subprocess.run(
                [codesign, "--verify", "--deep", "--strict", str(staged_app)],
                check=True,
            )

        verify_macos_app_bundle(
            staged_app,
            expected_version=version,
            expected_targets=validated_targets,
            expected_bundle_id=bundle_id,
            expected_extra_resources=expected_extra or None,
            min_macos_version=min_ver,
        )

        _replace_bundle_safely(staged_app, final_app, stage_root)
    finally:
        shutil.rmtree(stage_root, ignore_errors=True)

    return final_app


def create_macos_dmg(app_path: Path, out_dmg: Path, version: str) -> Path:
    """Create and verify a compressed drag-to-Applications `.dmg` containing `TextCrag.app`."""
    hdiutil = shutil.which("hdiutil")
    if not hdiutil or sys.platform != "darwin":
        raise RuntimeError("`hdiutil` is required on macOS to create a .dmg disk image.")

    out_dmg.parent.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix=".textcrag-dmg-stage-", dir=out_dmg.parent) as td:
        td_path = Path(td)
        stage = td_path / f"{APP_NAME}-{version}"
        stage.mkdir()
        ditto = shutil.which("ditto")
        if ditto:
            subprocess.run(
                [ditto, "--norsrc", str(app_path), str(stage / APP_BUNDLE_NAME)],
                check=True,
            )
        else:
            shutil.copytree(app_path, stage / APP_BUNDLE_NAME, symlinks=True)
        os.symlink("/Applications", stage / "Applications")

        staged_dmg = td_path / f"{out_dmg.stem}.tmp.dmg"
        create_cmd = [
            hdiutil,
            "create",
            "-volname",
            f"{APP_NAME} {version}",
            "-fs",
            "HFS+",
            "-srcfolder",
            str(stage),
            "-ov",
            "-format",
            "UDZO",
            str(staged_dmg),
        ]

        max_attempts = 3
        for attempt in range(1, max_attempts + 1):
            staged_dmg.unlink(missing_ok=True)
            proc = subprocess.run(
                create_cmd,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            if proc.returncode == 0:
                break
            combined = f"{proc.stdout}\n{proc.stderr}".strip()
            if "resource busy" in combined.lower() and attempt < max_attempts:
                time.sleep(attempt * 2.0)
                continue
            raise RuntimeError(
                f"`hdiutil create` failed (exit {proc.returncode}) on attempt {attempt}/{max_attempts}:\n"
                f"{combined}"
            )

        subprocess.run([hdiutil, "verify", str(staged_dmg)], check=True)
        os.replace(staged_dmg, out_dmg)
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
            subprocess.run([ditto, "--norsrc", str(app_path), str(staged)], check=True)
        else:
            shutil.copytree(app_path, staged, symlinks=True)

        _replace_bundle_safely(staged, target, stage_root)
    finally:
        shutil.rmtree(stage_root, ignore_errors=True)
    return target


def default_cli_bin_dir() -> Path:
    """Choose the preferred macOS CLI symlink directory (`/opt/homebrew/bin` or `/usr/local/bin`)."""
    homebrew_bin = Path("/opt/homebrew/bin")
    if homebrew_bin.is_dir():
        return homebrew_bin
    return Path("/usr/local/bin")


def format_skip_build_install_command(
    args: argparse.Namespace,
    out_dir: Path,
    deployment_target: str | None = None,
) -> str:
    """Format a `--skip-build --install` follow-up command matching the current invocation."""
    parts: list[str] = []
    if deployment_target is not None and deployment_target.strip():
        parts.append(f"MACOSX_DEPLOYMENT_TARGET={_normalize_macos_version(deployment_target)}")
    parts.extend(["python3", "scripts/build_macos_app.py"])
    if args.universal:
        parts.append("--universal")
    elif args.target:
        parts.extend(["--target", args.target])
    if args.binary is not None:
        parts.extend(["--binary", str(resolve_cli_path(args.binary))])
    else:
        parts.append("--skip-build")
    if args.profile != "release":
        parts.extend(["--profile", args.profile])
    default_out = ROOT / "target" / "macos"
    if out_dir != default_out:
        parts.extend(["--out-dir", str(out_dir)])
    if args.bundle_id != DEFAULT_BUNDLE_ID:
        parts.extend(["--bundle-id", args.bundle_id])
    if args.no_sign:
        parts.append("--no-sign")
    elif args.sign != "-":
        parts.extend(["--sign", args.sign])
    if args.release_notices:
        parts.append("--release-notices")
    parts.append("--install")
    return " ".join(shlex.quote(p) for p in parts)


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

    try:
        validate_bundle_id(args.bundle_id)
        if args.target is not None:
            validate_darwin_target(args.target)
        raw_deploy_target = os.environ.get("MACOSX_DEPLOYMENT_TARGET")
        if raw_deploy_target is not None and raw_deploy_target.strip():
            _parse_macos_version(raw_deploy_target.strip())
    except ValueError as exc:
        parser.error(str(exc))

    version = pr.read_workspace_version(ROOT / "Cargo.toml")
    out_dir = resolve_cli_path(args.out_dir)

    with tempfile.TemporaryDirectory(prefix="textcrag_macos_work_") as work_tmp:
        work_dir = Path(work_tmp)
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

            binary = work_dir / EXECUTABLE_NAME
            subprocess.run(
                [lipo, "-create", *(str(p) for p in slice_paths), "-output", str(binary)],
                check=True,
            )
        else:
            target = args.target or pr.detect_host_target()
            if not is_darwin_target(target):
                allowed = ", ".join(UNIVERSAL_TARGETS)
                raise RuntimeError(
                    f"Target {target!r} is not a supported macOS Apple Darwin triple "
                    f"(allowed: {allowed})."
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

        effective_min_ver = effective_min_macos_version(
            expected_targets, os.environ.get("MACOSX_DEPLOYMENT_TARGET")
        )
        notices_tmp = work_dir / "notices"
        extra_resources = (
            collect_release_notice_files(expected_targets, staging_dir=notices_tmp)
            if args.release_notices
            else None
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
            min_macos_version=effective_min_ver,
        )

    size_mb = directory_size_bytes(app_path) / (1024 * 1024)
    arch_label = arch_label_for_targets(expected_targets)
    print(f"\nBuilt {app_path} ({size_mb:.1f} MiB, {arch_label}, v{version})")
    if sign_identity is not None:
        sign_desc = "ad-hoc" if sign_identity == "-" else sign_identity
        print(f"Signed & verified with codesign ({sign_desc}).")

    dmg_path: Path | None = None
    if args.dmg:
        dmg_path = out_dir / f"{APP_NAME}-{version}-macos-{arch_label}.dmg"
        create_macos_dmg(app_path, dmg_path, version)
        dmg_mb = dmg_path.stat().st_size / (1024 * 1024)
        print(f"Created & verified disk image: {dmg_path} ({dmg_mb:.1f} MiB)")

    if args.install:
        installed = install_app_bundle(app_path, resolve_cli_path(args.install_dir))
        bin_dir = default_cli_bin_dir()
        print(f"Installed to: {installed}")
        print(
            f"Tip: symlink the CLI onto your PATH (e.g. {bin_dir}):\n"
            f'  ln -sf "{installed}/Contents/MacOS/{EXECUTABLE_NAME}" "{bin_dir}/{EXECUTABLE_NAME}"'
        )
    else:
        custom_deploy = (
            effective_min_ver
            if effective_min_ver != min_macos_version_for_targets(expected_targets)
            else None
        )
        skip_cmd = format_skip_build_install_command(args, out_dir, deployment_target=custom_deploy)
        if dmg_path is not None:
            print(
                f'\nOpen "{dmg_path}" and drag {APP_BUNDLE_NAME} into /Applications (or ~/Applications),\n'
                f"or install directly into ~/Applications with: {skip_cmd}"
            )
        else:
            print(
                f'\nDrag "{app_path}" into /Applications or ~/Applications (or run `open "{out_dir}"` in Terminal),\n'
                f"or install directly into ~/Applications with: {skip_cmd}"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
