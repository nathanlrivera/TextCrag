#!/usr/bin/env python3

"""Package and validate TextCrag release artifacts (Git source archive and desktop ZIP bundle)."""

from __future__ import annotations

import argparse
import html as html_mod
import hashlib
import json
import re
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

WORKSPACE_CRATES = {
    "textcrag",
    "crag-core",
    "crag-lang",
    "crag-syntax",
    "crag-search",
    "crag-vcs",
}

FORBIDDEN_DEPS = {"git2", "libgit2-sys", "libz-sys"}

REQUIRED_RUST_STDLIB_LICENSES = [
    "Apache-2.0.txt",
    "MIT.txt",
    "LLVM-exception.txt",
    "BSD-2-Clause.txt",
    "Unicode-3.0.txt",
]

QUERY_NOTICES_REL = "crates/crag-syntax/queries/THIRD-PARTY-NOTICES.txt"
REQUIRED_QUERY_NOTICE_TOKENS = (
    "javascript.scm",
    "c.scm",
    "rust.scm",
    "zig.scm",
    "Copyright (c) 2014 Max Brunsfeld",
    "Copyright (c) 2017 Maxim Sokolov",
    "Copyright (c) 2024 Amaan Qureshi <amaanq12@gmail.com>",
    "Permission is hereby granted, free of charge",
)

TARGET_STAMP_PREFIX = "<!-- textcrag-notice-target:"
LOCK_STAMP_PREFIX = "<!-- textcrag-cargo-lock-sha256:"
ANSI_ESCAPE_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
MIN_LICENSE_TEXT_LEN = 80
# `dispatch 0.2.0` (SSheldon/rust-dispatch, MIT in Cargo.toml, transitive via
# winit 0.30.13 -> objc2-foundation 0.2.2 on macOS) omits a LICENSE file from both
# its crates.io tarball and upstream Git history (SSheldon/rust-dispatch#18).
MACOS_SPDX_FALLBACK_ALLOWLIST = {("dispatch", "0.2.0")}
LICENSE_EVIDENCE_KEYWORDS = (
    "permission",
    "copyright",
    "redistribut",
    "warranty",
    "apache license",
    "mozilla public license",
    "gnu ",
    "bsd",
    "isc license",
    "zero-clause",
    "public domain",
    "unlicense",
    "without fee",
    "as is",
)


def read_workspace_version(cargo_toml: Path) -> str:
    text = cargo_toml.read_text(encoding="utf-8")
    in_ws_pkg = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_ws_pkg = stripped == "[workspace.package]"
            continue
        if in_ws_pkg:
            m = re.match(r'^version\s*=\s*"([^"]+)"', stripped)
            if m:
                return m.group(1)
    raise RuntimeError(f"Could not find [workspace.package] version in {cargo_toml}")


def detect_host_target() -> str:
    out = subprocess.check_output(
        ["rustc", "-vV"],
        text=True,
        encoding="utf-8",
        errors="replace",
        cwd=ROOT,
    )
    for line in out.splitlines():
        if line.startswith("host:"):
            return line.split(":", 1)[1].strip()
    raise RuntimeError("Could not detect host target triple from `rustc -vV`")


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def add_file_to_zip(zf: zipfile.ZipFile, src: Path, arcname: str, executable: bool = False) -> None:
    st = src.stat()
    info = zipfile.ZipInfo(arcname)
    info.compress_type = zipfile.ZIP_DEFLATED
    mode = 0o755 if executable else 0o644
    info.external_attr = (0o100000 | mode) << 16
    info.file_size = st.st_size
    zf.writestr(info, src.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)


def load_cargo_metadata() -> dict:
    out = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        text=True,
        encoding="utf-8",
        cwd=ROOT,
    )
    return json.loads(out)


def assert_no_libgit2_in_graph(meta: dict) -> None:
    found = sorted(
        {
            f"{pkg['name']} {pkg['version']}"
            for pkg in meta.get("packages", [])
            if pkg.get("name") in FORBIDDEN_DEPS
        }
    )
    if found:
        raise RuntimeError(
            f"Forbidden libgit2/zlib dependencies present in locked graph: {', '.join(found)}"
        )


def find_tree_sitter_icu_license(meta: dict) -> Path:
    """Locate tree-sitter's bundled Unicode/ICU lexer LICENSE file from the locked crate."""
    for pkg in meta.get("packages", []):
        if pkg.get("name") == "tree-sitter":
            manifest = Path(pkg["manifest_path"])
            icu_license = manifest.parent / "src" / "unicode" / "LICENSE"
            if icu_license.is_file() and icu_license.stat().st_size > 0:
                return icu_license
            raise FileNotFoundError(
                f"tree-sitter Unicode/ICU LICENSE file missing or empty at: {icu_license}"
            )
    raise FileNotFoundError(
        "Could not locate `tree-sitter` package in `cargo metadata --format-version 1 --locked`."
    )


def regex_syntax_uses_unicode_tables(target: str) -> bool:
    """Return True if locked runtime dependencies for `target` enable regex-syntax Unicode tables."""
    out = subprocess.check_output(
        [
            "cargo",
            "tree",
            "-p",
            "textcrag",
            "--edges",
            "normal",
            "--target",
            target,
            "--locked",
            "--prefix",
            "none",
            "-f",
            "{p} [{f}]",
        ],
        text=True,
        encoding="utf-8",
        errors="replace",
        cwd=ROOT,
    )
    for line in out.splitlines():
        stripped = line.strip()
        if not stripped.startswith("regex-syntax v"):
            continue
        m = re.search(r"\[([^\]]*)\]", stripped)
        if not m:
            continue
        features = [tok.strip() for tok in m.group(1).split(",") if tok.strip()]
        if any(feat == "unicode" or feat.startswith("unicode-") for feat in features):
            return True
    return False


def find_regex_syntax_unicode_license(meta: dict) -> Path:
    """Locate regex-syntax's bundled Unicode Data Files LICENSE-UNICODE from the locked crate."""
    for pkg in meta.get("packages", []):
        if pkg.get("name") == "regex-syntax":
            manifest = Path(pkg["manifest_path"])
            unicode_license = manifest.parent / "src" / "unicode_tables" / "LICENSE-UNICODE"
            if unicode_license.is_file() and unicode_license.stat().st_size > 0:
                return unicode_license
            raise FileNotFoundError(
                f"regex-syntax LICENSE-UNICODE file missing or empty at: {unicode_license}"
            )
    raise FileNotFoundError(
        "Could not locate `regex-syntax` package in `cargo metadata --format-version 1 --locked`."
    )


def validate_query_notices_text(text: str, label: str) -> None:
    """Ensure the highlight query third-party notices cover all adapted queries and upstream notices."""
    missing = [tok for tok in REQUIRED_QUERY_NOTICE_TOKENS if tok not in text]
    if missing:
        raise RuntimeError(
            f"Highlight query notice file {label} is missing required attribution content: {missing}"
        )


def find_rust_stdlib_notices(prefix: str) -> list[tuple[Path, str]]:
    """Locate COPYRIGHT-library.html and applicable stdlib license texts from the active Rust sysroot."""
    sysroot_str = subprocess.check_output(
        ["rustc", "--print", "sysroot"],
        text=True,
        encoding="utf-8",
        cwd=ROOT,
    ).strip()
    sysroot = Path(sysroot_str)
    doc_dir = sysroot / "share" / "doc" / "rust"
    copyright_html = doc_dir / "COPYRIGHT-library.html"
    if not copyright_html.is_file() or copyright_html.stat().st_size == 0:
        raise FileNotFoundError(
            f"Rust stdlib COPYRIGHT-library.html missing or empty at {copyright_html}. "
            "Ensure the active rustup toolchain includes the `rustc` docs/copyright files."
        )

    licenses_dir = doc_dir / "licenses"
    if not licenses_dir.is_dir():
        raise FileNotFoundError(f"Rust licenses directory not found at {licenses_dir}")

    notices: list[tuple[Path, str]] = [
        (copyright_html, f"{prefix}/licenses/rust/COPYRIGHT-library.html"),
    ]
    for lic_name in REQUIRED_RUST_STDLIB_LICENSES:
        lic_path = licenses_dir / lic_name
        if not lic_path.is_file() or lic_path.stat().st_size == 0:
            raise FileNotFoundError(
                f"Required Rust stdlib license text missing or empty at {lic_path}"
            )
        notices.append((lic_path, f"{prefix}/licenses/rust/licenses/{lic_name}"))

    # Check if COPYRIGHT-library.html references any additional license whose .txt exists in sysroot.
    html_text = copyright_html.read_text(encoding="utf-8", errors="replace")
    referenced_tokens = set()
    for expr in re.findall(r"<b>License:</b>\s*([^<]+)</p>", html_text):
        for tok in re.split(r"[\s()/]+", expr):
            tok = tok.strip()
            if tok and tok not in {"OR", "AND", "WITH"}:
                referenced_tokens.add(tok)

    bundled_names = set(REQUIRED_RUST_STDLIB_LICENSES)
    for txt_file in sorted(licenses_dir.glob("*.txt")):
        if txt_file.name in bundled_names:
            continue
        stem = txt_file.stem
        if stem in referenced_tokens and not stem.startswith(("GPL", "GCC-exception")):
            notices.append((txt_file, f"{prefix}/licenses/rust/licenses/{txt_file.name}"))

    return notices


def expected_runtime_deps(target: str) -> set[tuple[str, str]]:
    out = subprocess.check_output(
        [
            "cargo",
            "tree",
            "-p",
            "textcrag",
            "--edges",
            "normal",
            "--target",
            target,
            "--locked",
            "--prefix",
            "none",
        ],
        text=True,
        encoding="utf-8",
        errors="replace",
        cwd=ROOT,
    )
    deps: set[tuple[str, str]] = set()
    for line in out.splitlines():
        parts = line.strip().split()
        if len(parts) < 2 or not parts[1].startswith("v"):
            continue
        name = parts[0]
        if name in WORKSPACE_CRATES:
            continue
        deps.add((name, parts[1][1:]))
    if not deps:
        raise RuntimeError(f"Could not resolve runtime dependencies from `cargo tree` for {target}")
    return deps


def verify_binary_provenance_bytes(
    data: bytes,
    label: str,
    expected_version: str,
    expected_target: str,
) -> None:
    if "windows" in expected_target:
        if not data.startswith(b"MZ"):
            raise RuntimeError(
                f"Binary {label} is not a Windows PE executable for target {expected_target}."
            )
    elif "apple" in expected_target or "darwin" in expected_target:
        macho_magics = (
            b"\xfe\xed\xfa\xce",
            b"\xfe\xed\xfa\xcf",
            b"\xce\xfa\xed\xfe",
            b"\xcf\xfa\xed\xfe",
            b"\xca\xfe\xba\xbe",
            b"\xca\xfe\xba\xbf",
        )
        if not any(data.startswith(m) for m in macho_magics):
            raise RuntimeError(
                f"Binary {label} is not a Mach-O executable for target {expected_target}."
            )
    else:
        if not data.startswith(b"\x7fELF"):
            raise RuntimeError(
                f"Binary {label} is not an ELF executable for target {expected_target}."
            )

    expected_marker = f"version={expected_version};target={expected_target}"
    found_markers = sorted(
        {
            m.decode("ascii", errors="replace")
            for m in re.findall(rb"TEXTCRAG_BUILD_PROVENANCE:([^\x00\r\n]{1,256})\x00", data)
        }
    )
    if found_markers != [expected_marker]:
        raise RuntimeError(
            f"Binary {label} provenance {found_markers or ['<missing>']} does not match "
            f"expected {expected_marker!r}. Rebuild with: "
            f"cargo build --release --locked -p textcrag (or pass --target {expected_target})"
        )


def verify_binary_provenance(binary: Path, expected_version: str, expected_target: str) -> None:
    verify_binary_provenance_bytes(
        binary.read_bytes(),
        str(binary),
        expected_version,
        expected_target,
    )


def is_allowed_cargo_about_warning(line: str, target: str) -> bool:
    """Allow only the documented missing-license-file warning for `dispatch 0.2.0` on macOS."""
    if "[ERROR]" in line or "[WARN]" not in line:
        return False
    if "apple" not in target and "darwin" not in target:
        return False
    low = line.lower()
    return bool(
        re.search(r"(?<![\w-])dispatch(?:@|\s+v?)0\.2\.0\b(?!-)", low)
    ) and ("license" in low or "failed to find" in low or "unable to find" in low)


def find_unexpected_cargo_about_diagnostics(combined_log: str, target: str) -> list[str]:
    unexpected: list[str] = []
    for line in combined_log.splitlines():
        if "[ERROR]" in line:
            unexpected.append(line)
        elif "[WARN]" in line and not is_allowed_cargo_about_warning(line, target):
            unexpected.append(line)
    return unexpected


def generate_third_party_html(target: str, out_html: Path, lock_sha256: str) -> None:
    out_html.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        "cargo",
        "about",
        "--color",
        "never",
        "generate",
        "--locked",
        "--fail",
        "-c",
        str(ROOT / "about.toml"),
        "--target",
        target,
        "-o",
        str(out_html),
        str(ROOT / "about.hbs"),
    ]
    proc = subprocess.run(
        cmd,
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    combined_log = ANSI_ESCAPE_RE.sub("", f"{proc.stdout}\n{proc.stderr}")
    if proc.returncode != 0:
        out_html.unlink(missing_ok=True)
        raise RuntimeError(
            f"`cargo about generate` failed (exit {proc.returncode}) for target {target}:\n"
            f"{combined_log.strip()}"
        )
    unexpected_diags = find_unexpected_cargo_about_diagnostics(combined_log, target)
    if unexpected_diags:
        out_html.unlink(missing_ok=True)
        hint = ""
        if "from remote git host" in combined_log:
            hint = (
                "\nHint: `about.toml` uses checksum-pinned `clarify.git` entries for crates whose "
                "crates.io tarballs omit LICENSE files; outbound HTTPS access is required to fetch "
                "those verified upstream license texts without falling back to generic SPDX templates."
            )
        raise RuntimeError(
            f"`cargo about generate` emitted warnings/errors for target {target}:\n"
            f"{combined_log.strip()}{hint}"
        )

    raw = out_html.read_text(encoding="utf-8")
    if "<head>" not in raw or "<h1>TextCrag Third-Party Licenses</h1>" not in raw:
        raise RuntimeError(f"Unexpected HTML structure generated at {out_html}")
    escaped_target = html_mod.escape(target, quote=True)
    comment_target = escaped_target.replace("--", "&#45;&#45;")
    escaped_lock = html_mod.escape(lock_sha256, quote=True)
    stamped = raw.replace(
        "<head>",
        (
            "<head>\n"
            f"    {TARGET_STAMP_PREFIX} {comment_target} -->\n"
            f"    {LOCK_STAMP_PREFIX} {escaped_lock} -->\n"
            f'    <meta name="textcrag-notice-target" content="{escaped_target}">\n'
            f'    <meta name="textcrag-cargo-lock-sha256" content="{escaped_lock}">'
        ),
        1,
    ).replace(
        "<h1>TextCrag Third-Party Licenses</h1>",
        f"<h1>TextCrag Third-Party Licenses</h1>\n    <p><strong>Target triple:</strong> <code>{escaped_target}</code></p>",
        1,
    )
    out_html.write_bytes(stamped.encode("utf-8"))


def extract_crate_refs(used_html: str) -> list[tuple[str, str]]:
    refs: list[tuple[str, str]] = []
    for li_body in re.findall(r"<li\b[^>]*>(.*?)</li>", used_html, re.S):
        text = html_mod.unescape(re.sub(r"<[^>]+>", " ", li_body)).strip()
        parts = text.split()
        if len(parts) < 2:
            raise RuntimeError(
                f"Malformed dependency entry {text!r} in notice bundle (expected '<name> <version>')."
            )
        refs.append((parts[0], parts[1]))
    return refs


def validate_third_party_html(
    html_path: Path,
    expected_target: str,
    expected_lock_sha256: str,
    expected_deps: set[tuple[str, str]],
) -> None:
    content = html_path.read_text(encoding="utf-8")

    # 1. Verify target triple and Cargo.lock digest match the build graph being packaged.
    stamps = re.findall(r"<!--\s*textcrag-notice-target:\s*([^\s>]+)\s*-->", content)
    if not stamps:
        raise RuntimeError(
            f"Notice bundle {html_path} is missing `{TARGET_STAMP_PREFIX} {expected_target} -->` metadata. "
            "Regenerate notices for the target being packaged."
        )
    if stamps != [expected_target]:
        raise RuntimeError(
            f"Notice bundle {html_path} targets {stamps}, expected {expected_target}."
        )

    lock_stamps = re.findall(r"<!--\s*textcrag-cargo-lock-sha256:\s*([0-9a-fA-F]{64})\s*-->", content)
    if not lock_stamps:
        raise RuntimeError(
            f"Notice bundle {html_path} is missing `{LOCK_STAMP_PREFIX} {expected_lock_sha256} -->` metadata."
        )
    if lock_stamps != [expected_lock_sha256]:
        raise RuntimeError(
            f"Notice bundle {html_path} Cargo.lock SHA-256 {lock_stamps} does not match current lockfile {expected_lock_sha256}."
        )

    # 2. Inspect every license block for non-empty license text, unresolved placeholders, workspace leaks, or forbidden crates.
    sections = list(
        re.finditer(
            r'<section class="license-block" id="([^"]+)">.*?<h3>([^<]+)</h3>.*?<ul class="used-by">(.*?)</ul>.*?<pre>(.*?)</pre>',
            content,
            re.S,
        )
    )
    if not sections:
        raise RuntimeError(f"Notice bundle {html_path} contains no license blocks.")

    seen_deps: set[tuple[str, str]] = set()
    for m in sections:
        lid, _name, used_html, pre_html = m.groups()
        crate_refs = extract_crate_refs(used_html)
        if not crate_refs:
            raise RuntimeError(
                f"License block {lid!r} in {html_path} lists no dependencies."
            )
        crate_names = [name for name, _ver in crate_refs]
        seen_deps.update(crate_refs)

        leaked_ws = sorted(WORKSPACE_CRATES.intersection(crate_names))
        if leaked_ws:
            raise RuntimeError(
                f"Workspace crate(s) {leaked_ws} leaked into third-party notice bundle {html_path}."
            )
        forbidden = sorted(FORBIDDEN_DEPS.intersection(crate_names))
        if forbidden:
            raise RuntimeError(
                f"Forbidden dependency {forbidden} appeared in notice bundle {html_path}."
            )

        text = html_mod.unescape(pre_html)
        stripped = text.strip()
        if len(stripped) < MIN_LICENSE_TEXT_LEN or not any(
            kw in stripped.lower() for kw in LICENSE_EVIDENCE_KEYWORDS
        ):
            raise RuntimeError(
                f"License block {lid!r} for crates {crate_names} in {html_path} lacks substantive license text."
            )

        if lid == "Apache-2.0" and "APPENDIX: How to apply the Apache License" in text:
            check_text = text.split("APPENDIX: How to apply the Apache License", 1)[0]
        else:
            check_text = text
        allow_spdx_fallback = (
            ("apple" in expected_target or "darwin" in expected_target)
            and lid == "MIT"
            and set(crate_refs) == MACOS_SPDX_FALLBACK_ALLOWLIST
        )
        low = check_text.lower()
        for placeholder in (
            "<year>",
            "<copyright holders>",
            "<owner>",
            "<organization>",
            "[year]",
            "[fullname]",
            "[yyyy]",
            "[name of copyright owner]",
            "[organization]",
        ):
            if placeholder in low and not allow_spdx_fallback:
                raise RuntimeError(
                    f"Unresolved license placeholder {placeholder!r} in {lid} block for crates {crate_names} "
                    f"in {html_path}."
                )

    missing_deps = sorted(expected_deps - seen_deps)
    if missing_deps:
        preview = ", ".join(f"{n} {v}" for n, v in missing_deps[:10])
        suffix = f" (+{len(missing_deps) - 10} more)" if len(missing_deps) > 10 else ""
        raise RuntimeError(
            f"Expected runtime dependency notice(s) missing or version-mismatched in {html_path}: "
            f"{preview}{suffix}"
        )
    extra_deps = sorted(seen_deps - expected_deps)
    if extra_deps:
        preview = ", ".join(f"{n} {v}" for n, v in extra_deps[:10])
        suffix = f" (+{len(extra_deps) - 10} more)" if len(extra_deps) > 10 else ""
        raise RuntimeError(
            f"Unexpected dependency notice(s) for target {expected_target} in {html_path}: "
            f"{preview}{suffix}"
        )


def extract_local_readme_images(readme_text: str) -> list[str]:
    """Return sorted unique repository-relative image paths referenced by README.md."""
    candidates: list[str] = []
    for attr_val in re.findall(r'\bsrc\s*=\s*"([^"]+)"', readme_text):
        candidates.append(attr_val.strip())
    for srcset_val in re.findall(r'\bsrcset\s*=\s*"([^"]+)"', readme_text):
        for entry in srcset_val.split(","):
            tokens = entry.strip().split()
            if tokens:
                candidates.append(tokens[0])
    for md_target in re.findall(r"!\[[^\]]*\]\(([^)]+)\)", readme_text):
        tokens = md_target.strip().split()
        if tokens:
            candidates.append(tokens[0].strip("<>"))

    local_paths: set[str] = set()
    for raw in candidates:
        lower = raw.lower()
        if lower.startswith(("http://", "https://", "data:", "mailto:", "#")):
            continue
        cleaned = raw.split("#", 1)[0].split("?", 1)[0].replace("\\", "/")
        while cleaned.startswith("./"):
            cleaned = cleaned[2:]
        cleaned = cleaned.lstrip("/")
        if cleaned:
            local_paths.add(cleaned)
    return sorted(local_paths)


def resolve_release_binary(
    target_dir: Path,
    target: str,
    explicit_target: str | None,
    explicit_binary: Path | None,
    exe_ext: str,
) -> Path:
    """Resolve the compiled release executable, supporting cargo's no-target host layout."""
    if explicit_binary is not None:
        binary = explicit_binary if explicit_binary.is_absolute() else (ROOT / explicit_binary)
        if not binary.is_file():
            raise FileNotFoundError(f"Release binary not found at {binary}.")
        return binary

    target_binary = target_dir / target / "release" / f"textcrag{exe_ext}"
    if explicit_target is not None:
        if not target_binary.is_file():
            raise FileNotFoundError(
                f"Release binary not found at {target_binary}. Build it first with: "
                f"cargo build --release --locked --target {target} -p textcrag"
            )
        return target_binary

    host_binary = target_dir / "release" / f"textcrag{exe_ext}"
    if host_binary.is_file():
        return host_binary
    if target_binary.is_file():
        return target_binary
    raise FileNotFoundError(
        f"Release binary not found at {host_binary} or {target_binary}. Build it first with: "
        f"cargo build --release --locked -p textcrag"
    )


def verify_src_zip(src_zip: Path, prefix: str) -> None:
    expected_license = (ROOT / "LICENSE").read_bytes()
    query_notices_path = ROOT / QUERY_NOTICES_REL
    if not query_notices_path.is_file() or query_notices_path.stat().st_size == 0:
        raise FileNotFoundError(
            f"Required highlight query notice file missing or empty at {query_notices_path}"
        )
    expected_query_notices = query_notices_path.read_bytes()
    query_notices_arc = f"{prefix}/{QUERY_NOTICES_REL}"
    required_entries = {
        f"{prefix}/LICENSE",
        f"{prefix}/README.md",
        f"{prefix}/THIRD-PARTY-NOTICES.md",
        f"{prefix}/TRADEMARKS.md",
        f"{prefix}/crates/textcrag/assets/fonts/OFL.txt",
        f"{prefix}/crates/textcrag/assets/fonts/OFL-Noto.txt",
        query_notices_arc,
    }
    with zipfile.ZipFile(src_zip, "r") as zf:
        names = set(zf.namelist())
        missing = sorted(required_entries.difference(names))
        if missing:
            raise RuntimeError(f"Source ZIP {src_zip} missing required entries: {missing}")
        if zf.read(f"{prefix}/LICENSE") != expected_license:
            raise RuntimeError(f"Source ZIP {src_zip} LICENSE does not match repository LICENSE")
        archived_query_notices = zf.read(query_notices_arc)
        if archived_query_notices != expected_query_notices:
            raise RuntimeError(
                f"Source ZIP {src_zip} {query_notices_arc} does not match repository {QUERY_NOTICES_REL}"
            )
        validate_query_notices_text(
            archived_query_notices.decode("utf-8"),
            f"{src_zip}!/{query_notices_arc}",
        )

        readme_text = zf.read(f"{prefix}/README.md").decode("utf-8")
        local_images = extract_local_readme_images(readme_text)
        if not local_images:
            raise RuntimeError(
                f"Source ZIP {src_zip} README.md check unexpectedly found no local image references."
            )
        for rel in local_images:
            arcname = f"{prefix}/{rel}"
            if arcname not in names:
                raise RuntimeError(
                    f"Source ZIP {src_zip} is missing README image asset: {arcname}"
                )
            if zf.getinfo(arcname).file_size == 0:
                raise RuntimeError(
                    f"Source ZIP {src_zip} README image asset is empty: {arcname}"
                )


def verify_bin_zip(
    bin_zip: Path,
    required_arcnames: list[str],
    expected_version: str,
    expected_target: str,
    exe_arcname: str,
    expected_exact_files: dict[str, bytes] | None = None,
) -> None:
    expected_license = (ROOT / "LICENSE").read_bytes()
    with zipfile.ZipFile(bin_zip, "r") as zf:
        names = set(zf.namelist())
        for arcname in required_arcnames:
            if arcname not in names:
                raise RuntimeError(f"Binary ZIP {bin_zip} missing required entry: {arcname}")
            info = zf.getinfo(arcname)
            if info.file_size == 0:
                raise RuntimeError(f"Binary ZIP {bin_zip} entry is empty: {arcname}")
        license_entries = [n for n in names if n.endswith("/LICENSE")]
        if not license_entries or zf.read(license_entries[0]) != expected_license:
            raise RuntimeError(f"Binary ZIP {bin_zip} LICENSE does not match repository LICENSE")
        if expected_exact_files:
            for arcname, expected_bytes in expected_exact_files.items():
                if arcname not in names:
                    raise RuntimeError(
                        f"Binary ZIP {bin_zip} missing required verified entry: {arcname}"
                    )
                if zf.read(arcname) != expected_bytes:
                    raise RuntimeError(
                        f"Binary ZIP {bin_zip} entry {arcname} does not match expected upstream/source bytes"
                    )
        verify_binary_provenance_bytes(
            zf.read(exe_arcname),
            f"{bin_zip}!/{exe_arcname}",
            expected_version,
            expected_target,
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--target",
        help="Target triple for binary artifacts (default: host triple from `rustc -vV`).",
    )
    parser.add_argument(
        "--binary",
        type=Path,
        help=(
            "Path to compiled release textcrag executable (default: <target_dir>/release/textcrag[.exe], "
            "or <target_dir>/<target>/release/textcrag[.exe])."
        ),
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=ROOT / "target" / "release-dist",
        help="Output directory for generated artifacts (default: target/release-dist).",
    )
    parser.add_argument(
        "--rev",
        default="HEAD",
        help="Git revision to archive for the source ZIP (default: HEAD).",
    )
    parser.add_argument("--skip-src", action="store_true", help="Skip generating the Git source ZIP.")
    parser.add_argument("--skip-bin", action="store_true", help="Skip packaging the desktop binary.")
    args = parser.parse_args()

    version = read_workspace_version(ROOT / "Cargo.toml")
    target = args.target or detect_host_target()
    is_windows = "windows" in target
    exe_ext = ".exe" if is_windows else ""

    meta = load_cargo_metadata()
    assert_no_libgit2_in_graph(meta)

    out_dir: Path = args.out_dir if args.out_dir.is_absolute() else (ROOT / args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    generated: list[Path] = []

    if not args.skip_src:
        src_prefix = f"textcrag-{version}"
        src_zip = out_dir / f"{src_prefix}-src.zip"
        if src_zip.exists():
            src_zip.unlink()
        subprocess.run(
            [
                "git",
                "archive",
                "--format=zip",
                f"--prefix={src_prefix}/",
                "-o",
                str(src_zip),
                args.rev,
            ],
            cwd=ROOT,
            check=True,
        )
        verify_src_zip(src_zip, src_prefix)
        generated.append(src_zip)

    if not args.skip_bin:
        target_dir = Path(meta["target_directory"])
        binary = resolve_release_binary(target_dir, target, args.target, args.binary, exe_ext)
        verify_binary_provenance(binary, version, target)

        lock_sha256 = sha256_file(ROOT / "Cargo.lock")
        expected_deps = expected_runtime_deps(target)
        third_party_html = target_dir / f"THIRD-PARTY-LICENSES-{target}.html"
        generate_third_party_html(target, third_party_html, lock_sha256)
        validate_third_party_html(third_party_html, target, lock_sha256, expected_deps)

        tree_sitter_icu = find_tree_sitter_icu_license(meta)
        query_notices_path = ROOT / QUERY_NOTICES_REL
        if not query_notices_path.is_file() or query_notices_path.stat().st_size == 0:
            raise FileNotFoundError(
                f"Required highlight query notice file missing or empty at {query_notices_path}"
            )
        validate_query_notices_text(
            query_notices_path.read_text(encoding="utf-8"),
            str(query_notices_path),
        )
        prefix = f"textcrag-{version}-{target}"
        rust_notices = find_rust_stdlib_notices(prefix)

        legal_files: list[tuple[Path, str]] = [
            (ROOT / "LICENSE", f"{prefix}/LICENSE"),
            (ROOT / "THIRD-PARTY-NOTICES.md", f"{prefix}/THIRD-PARTY-NOTICES.md"),
            (ROOT / "TRADEMARKS.md", f"{prefix}/TRADEMARKS.md"),
            (
                ROOT / "crates" / "textcrag" / "assets" / "fonts" / "OFL.txt",
                f"{prefix}/licenses/OFL-IBMPlex.txt",
            ),
            (
                ROOT / "crates" / "textcrag" / "assets" / "fonts" / "OFL-Noto.txt",
                f"{prefix}/licenses/OFL-Noto.txt",
            ),
            (query_notices_path, f"{prefix}/licenses/highlight-queries-NOTICES.txt"),
            (third_party_html, f"{prefix}/licenses/THIRD-PARTY-LICENSES.html"),
            (tree_sitter_icu, f"{prefix}/licenses/tree-sitter-ICU-LICENSE.txt"),
            *rust_notices,
        ]
        if regex_syntax_uses_unicode_tables(target):
            regex_syntax_unicode = find_regex_syntax_unicode_license(meta)
            legal_files.append(
                (
                    regex_syntax_unicode,
                    f"{prefix}/licenses/regex-syntax-UNICODE-LICENSE.txt",
                )
            )
        for src_path, _ in legal_files:
            if not src_path.is_file() or src_path.stat().st_size == 0:
                raise FileNotFoundError(
                    f"Required legal/attribution file missing or empty at {src_path}"
                )

        bin_zip = out_dir / f"{prefix}.zip"
        if bin_zip.exists():
            bin_zip.unlink()
        with zipfile.ZipFile(bin_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
            add_file_to_zip(zf, binary, f"{prefix}/textcrag{exe_ext}", executable=True)
            for src_path, arcname in legal_files:
                add_file_to_zip(zf, src_path, arcname, executable=False)
        expected_bin_entries = [f"{prefix}/textcrag{exe_ext}", *(arc for _, arc in legal_files)]
        expected_exact_files = {arc: src_path.read_bytes() for src_path, arc in legal_files}
        verify_bin_zip(
            bin_zip,
            expected_bin_entries,
            version,
            target,
            f"{prefix}/textcrag{exe_ext}",
            expected_exact_files=expected_exact_files,
        )
        generated.append(bin_zip)

    if not generated:
        print("No artifacts requested.", file=sys.stderr)
        return 1

    checksums_path = out_dir / "SHA256SUMS.txt"
    lines: list[str] = []
    for artifact in sorted(generated, key=lambda p: p.name):
        digest = sha256_file(artifact)
        lines.append(f"{digest}  {artifact.name}")
        print(f"{artifact.name:48s}  {artifact.stat().st_size:>10,d} bytes  {digest}")
    checksums_path.write_bytes(("\n".join(lines) + "\n").encode("utf-8"))
    print(f"Wrote checksums to {checksums_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
