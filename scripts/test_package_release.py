#!/usr/bin/env python3

"""Targeted regression tests for scripts/package_release.py."""

from __future__ import annotations

import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import package_release as pr  # noqa: E402


def _make_fake_windows_exe(version: str, target: str) -> bytes:
    marker = f"TEXTCRAG_BUILD_PROVENANCE:version={version};target={target}\x00".encode("ascii")
    return b"MZ" + b"\x00" * 64 + marker + b"\x00" * 16


class PackageReleaseRegressionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.version = pr.read_workspace_version(pr.ROOT / "Cargo.toml")
        self.target = "x86_64-pc-windows-msvc"
        self.prefix = f"textcrag-{self.version}-{self.target}"
        self.src_prefix = f"textcrag-{self.version}"

    def _build_minimal_bin_zip(
        self,
        zip_path: Path,
        extra_files: dict[str, bytes] | None = None,
    ) -> list[str]:
        exe_arc = f"{self.prefix}/textcrag.exe"
        entries: dict[str, bytes] = {
            exe_arc: _make_fake_windows_exe(self.version, self.target),
            f"{self.prefix}/LICENSE": (pr.ROOT / "LICENSE").read_bytes(),
            f"{self.prefix}/THIRD-PARTY-NOTICES.md": (pr.ROOT / "THIRD-PARTY-NOTICES.md").read_bytes(),
            f"{self.prefix}/TRADEMARKS.md": (pr.ROOT / "TRADEMARKS.md").read_bytes(),
        }
        if extra_files:
            entries.update(extra_files)
        with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for arc, data in entries.items():
                zf.writestr(arc, data)
        return list(entries.keys())

    def test_verify_bin_zip_rejects_omitted_regex_syntax_unicode_notice(self) -> None:
        meta = pr.load_cargo_metadata()
        unicode_bytes = pr.find_regex_syntax_unicode_license(meta).read_bytes()
        unicode_arc = f"{self.prefix}/licenses/regex-syntax-UNICODE-LICENSE.txt"

        with tempfile.TemporaryDirectory() as td:
            bin_zip = Path(td) / "bin.zip"
            archived = self._build_minimal_bin_zip(bin_zip)
            with self.assertRaisesRegex(RuntimeError, "missing required"):
                pr.verify_bin_zip(
                    bin_zip,
                    [*archived, unicode_arc],
                    self.version,
                    self.target,
                    f"{self.prefix}/textcrag.exe",
                    expected_exact_files={unicode_arc: unicode_bytes},
                )

    def test_verify_bin_zip_rejects_modified_regex_syntax_unicode_notice(self) -> None:
        meta = pr.load_cargo_metadata()
        unicode_bytes = pr.find_regex_syntax_unicode_license(meta).read_bytes()
        unicode_arc = f"{self.prefix}/licenses/regex-syntax-UNICODE-LICENSE.txt"

        with tempfile.TemporaryDirectory() as td:
            bin_zip = Path(td) / "bin.zip"
            archived = self._build_minimal_bin_zip(
                bin_zip,
                extra_files={unicode_arc: unicode_bytes + b"\nTAMPERED\n"},
            )
            with self.assertRaisesRegex(RuntimeError, "does not match expected upstream/source bytes"):
                pr.verify_bin_zip(
                    bin_zip,
                    archived,
                    self.version,
                    self.target,
                    f"{self.prefix}/textcrag.exe",
                    expected_exact_files={unicode_arc: unicode_bytes},
                )

    def test_verify_bin_zip_accepts_matching_regex_syntax_unicode_notice(self) -> None:
        meta = pr.load_cargo_metadata()
        unicode_bytes = pr.find_regex_syntax_unicode_license(meta).read_bytes()
        unicode_arc = f"{self.prefix}/licenses/regex-syntax-UNICODE-LICENSE.txt"

        with tempfile.TemporaryDirectory() as td:
            bin_zip = Path(td) / "bin.zip"
            archived = self._build_minimal_bin_zip(
                bin_zip,
                extra_files={unicode_arc: unicode_bytes},
            )
            pr.verify_bin_zip(
                bin_zip,
                archived,
                self.version,
                self.target,
                f"{self.prefix}/textcrag.exe",
                expected_exact_files={unicode_arc: unicode_bytes},
            )

    def test_verify_src_zip_rejects_missing_query_notices(self) -> None:
        readme_bytes = (pr.ROOT / "README.md").read_bytes()
        readme_images = pr.extract_local_readme_images(readme_bytes.decode("utf-8"))

        with tempfile.TemporaryDirectory() as td:
            src_zip = Path(td) / "src.zip"
            with zipfile.ZipFile(src_zip, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                zf.writestr(f"{self.src_prefix}/LICENSE", (pr.ROOT / "LICENSE").read_bytes())
                zf.writestr(f"{self.src_prefix}/README.md", readme_bytes)
                zf.writestr(
                    f"{self.src_prefix}/THIRD-PARTY-NOTICES.md",
                    (pr.ROOT / "THIRD-PARTY-NOTICES.md").read_bytes(),
                )
                zf.writestr(f"{self.src_prefix}/TRADEMARKS.md", (pr.ROOT / "TRADEMARKS.md").read_bytes())
                zf.writestr(
                    f"{self.src_prefix}/crates/textcrag/assets/fonts/OFL.txt",
                    (pr.ROOT / "crates/textcrag/assets/fonts/OFL.txt").read_bytes(),
                )
                zf.writestr(
                    f"{self.src_prefix}/crates/textcrag/assets/fonts/OFL-Noto.txt",
                    (pr.ROOT / "crates/textcrag/assets/fonts/OFL-Noto.txt").read_bytes(),
                )
                for rel in readme_images:
                    zf.writestr(f"{self.src_prefix}/{rel}", b"img")

            with self.assertRaisesRegex(RuntimeError, "THIRD-PARTY-NOTICES.txt"):
                pr.verify_src_zip(src_zip, self.src_prefix)

    def test_validate_query_notices_rejects_missing_credit(self) -> None:
        full_text = (pr.ROOT / pr.QUERY_NOTICES_REL).read_text(encoding="utf-8")
        pr.validate_query_notices_text(full_text, "repo")
        for token in pr.REQUIRED_QUERY_NOTICE_TOKENS:
            redacted = full_text.replace(token, "REMOVED")
            with self.assertRaisesRegex(RuntimeError, "missing required attribution content"):
                pr.validate_query_notices_text(redacted, f"missing-{token}")

    def test_validate_third_party_html_rejects_placeholders(self) -> None:
        lock_sha = "a" * 64
        html = (
            "<!DOCTYPE html><html><head>\n"
            f"<!-- textcrag-notice-target: {self.target} -->\n"
            f"<!-- textcrag-cargo-lock-sha256: {lock_sha} -->\n"
            "</head><body><h1>TextCrag Third-Party Licenses</h1>\n"
            '<section class="license-block" id="MIT"><h3>MIT License</h3>'
            '<ul class="used-by"><li>example 1.0.0</li></ul>'
            "<pre>MIT License\n\nCopyright (c) &lt;year&gt; &lt;copyright holders&gt;\n\n"
            "Permission is hereby granted, free of charge, to any person obtaining a copy "
            "of this software.</pre></section></body></html>"
        )
        with tempfile.TemporaryDirectory() as td:
            html_path = Path(td) / "notices.html"
            html_path.write_text(html, encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "Unresolved license placeholder"):
                pr.validate_third_party_html(
                    html_path,
                    self.target,
                    lock_sha,
                    {("example", "1.0.0")},
                )

    def test_macos_dispatch_spdx_fallback_allowlist_is_strictly_scoped(self) -> None:
        lock_sha = "b" * 64
        mac_target = "aarch64-apple-darwin"
        html = (
            "<!DOCTYPE html><html><head>\n"
            f"<!-- textcrag-notice-target: {mac_target} -->\n"
            f"<!-- textcrag-cargo-lock-sha256: {lock_sha} -->\n"
            "</head><body><h1>TextCrag Third-Party Licenses</h1>\n"
            '<section class="license-block" id="MIT"><h3>MIT License</h3>'
            '<ul class="used-by"><li>dispatch 0.2.0</li></ul>'
            "<pre>MIT License\n\nCopyright (c) &lt;year&gt; &lt;copyright holders&gt;\n\n"
            "Permission is hereby granted, free of charge, to any person obtaining a copy "
            "of this software.</pre></section></body></html>"
        )
        with tempfile.TemporaryDirectory() as td:
            html_path = Path(td) / "mac-notices.html"
            html_path.write_text(html, encoding="utf-8")
            # Allowed strictly for dispatch 0.2.0 MIT on Apple Darwin targets
            pr.validate_third_party_html(html_path, mac_target, lock_sha, {("dispatch", "0.2.0")})

            # Rejected on Windows even for dispatch 0.2.0
            win_html = html.replace(mac_target, self.target)
            win_path = Path(td) / "win-notices.html"
            win_path.write_text(win_html, encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "Unresolved license placeholder"):
                pr.validate_third_party_html(win_path, self.target, lock_sha, {("dispatch", "0.2.0")})

            # Rejected on macOS if any other crate shares the placeholder block
            mixed_html = html.replace(
                "<li>dispatch 0.2.0</li>",
                "<li>dispatch 0.2.0</li><li>other-crate 1.0.0</li>",
            )
            mixed_path = Path(td) / "mixed-notices.html"
            mixed_path.write_text(mixed_html, encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "Unresolved license placeholder"):
                pr.validate_third_party_html(
                    mixed_path,
                    mac_target,
                    lock_sha,
                    {("dispatch", "0.2.0"), ("other-crate", "1.0.0")},
                )

        # cargo-about diagnostic allowlist only accepts dispatch 0.2.0 missing-license warning on Darwin
        for allowed_line in (
            "2026-01-01 [WARN] unable to find license text for dispatch 0.2.0",
            "2026-01-01 [WARN] failed to find license file for dispatch@0.2.0",
            "2026-01-01 [WARN] unable to find license text for dispatch v0.2.0",
        ):
            self.assertEqual(
                pr.find_unexpected_cargo_about_diagnostics(allowed_line, mac_target),
                [],
                f"expected allowlisted warning to pass: {allowed_line}",
            )

        for rejected_line, target_triple in (
            ("2026-01-01 [WARN] unable to find license text for dispatch 0.2.0", self.target),
            ("2026-01-01 [WARN] unable to find license text for dispatch2 0.3.1", mac_target),
            ("2026-01-01 [WARN] unable to find license text for dispatch2@0.2.0", mac_target),
            ("2026-01-01 [WARN] unable to find license text for dispatch 0.3.0", mac_target),
            ("2026-01-01 [WARN] unable to find license text for dispatch 0.2.0-rc.1", mac_target),
            ("2026-01-01 [WARN] unable to find license text for my-dispatch 0.2.0", mac_target),
            ("2026-01-01 [WARN] unable to find license text for other-crate 1.0.0", mac_target),
            ("2026-01-01 [ERROR] dispatch 0.2.0 license rejected", mac_target),
        ):
            self.assertNotEqual(
                pr.find_unexpected_cargo_about_diagnostics(rejected_line, target_triple),
                [],
                f"expected diagnostic to be rejected for {target_triple}: {rejected_line}",
            )

    def test_verify_binary_provenance_accepts_fat_magic_64(self) -> None:
        mac_target = "aarch64-apple-darwin"
        marker = f"TEXTCRAG_BUILD_PROVENANCE:version={self.version};target={mac_target}\x00".encode(
            "ascii"
        )
        fat64_bin = b"\xca\xfe\xba\xbf" + b"\x00" * 64 + marker + b"\x00" * 16
        pr.verify_binary_provenance_bytes(fat64_bin, "fat64", self.version, mac_target)

    def test_generate_third_party_html_escapes_target_in_html(self) -> None:
        from unittest import mock
        import subprocess

        raw_html = "<!DOCTYPE html><html><head></head><body><h1>TextCrag Third-Party Licenses</h1></body></html>"
        weird_target = 'weird--"><script>alert(1)</script>'
        lock_sha = "c" * 64

        with tempfile.TemporaryDirectory() as td:
            out_html = Path(td) / "notices.html"

            recorded_kwargs: list[dict[str, object]] = []

            def fake_run(_cmd: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                recorded_kwargs.append(dict(kwargs))
                out_html.write_text(raw_html, encoding="utf-8")
                return subprocess.CompletedProcess([], 0, stdout="", stderr="")

            with mock.patch.object(pr.subprocess, "run", side_effect=fake_run):
                pr.generate_third_party_html(weird_target, out_html, lock_sha)

            self.assertEqual(len(recorded_kwargs), 1)
            self.assertIs(recorded_kwargs[0].get("text"), True)
            self.assertEqual(recorded_kwargs[0].get("encoding"), "utf-8")
            self.assertEqual(recorded_kwargs[0].get("errors"), "replace")

            content = out_html.read_text(encoding="utf-8")
            self.assertNotIn("<script>", content)
            self.assertIn("&lt;script&gt;", content)
            self.assertIn("weird&#45;&#45;&quot;&gt;&lt;script&gt;", content)

    def test_load_cargo_metadata_uses_utf8_encoding(self) -> None:
        from unittest import mock

        recorded: list[tuple[list[str], dict[str, object]]] = []

        def fake_check_output(cmd: list[str], **kwargs: object) -> str:
            recorded.append((list(cmd), dict(kwargs)))
            return '{"packages": [{"name": "caf\\u00e9", "version": "1.0.0"}]}'

        with mock.patch.object(pr.subprocess, "check_output", side_effect=fake_check_output):
            meta = pr.load_cargo_metadata()

        self.assertEqual(meta["packages"][0]["name"], "caf\u00e9")
        self.assertEqual(len(recorded), 1)
        cmd, kwargs = recorded[0]
        self.assertEqual(cmd, ["cargo", "metadata", "--format-version", "1", "--locked"])
        self.assertIs(kwargs.get("text"), True)
        self.assertEqual(kwargs.get("encoding"), "utf-8")
        self.assertEqual(kwargs.get("cwd"), pr.ROOT)

    def test_subprocess_text_helpers_pass_utf8_encoding(self) -> None:
        from unittest import mock

        recorded_kwargs: list[dict[str, object]] = []

        def fake_check_output(cmd: list[str], **kwargs: object) -> str:
            recorded_kwargs.append(dict(kwargs))
            if cmd[:2] == ["rustc", "-vV"]:
                return "rustc 1.85.0\nhost: x86_64-pc-windows-msvc\n"
            if cmd[:2] == ["cargo", "tree"]:
                if "-f" in cmd:
                    return "regex-syntax v0.8.12 [default, unicode]\n"
                return "regex-syntax v0.8.12\n"
            raise AssertionError(f"Unexpected command: {cmd}")

        with mock.patch.object(pr.subprocess, "check_output", side_effect=fake_check_output):
            self.assertEqual(pr.detect_host_target(), "x86_64-pc-windows-msvc")
            self.assertTrue(pr.regex_syntax_uses_unicode_tables(self.target))
            self.assertEqual(pr.expected_runtime_deps(self.target), {("regex-syntax", "0.8.12")})

        self.assertEqual(len(recorded_kwargs), 3)
        for kw in recorded_kwargs:
            self.assertIs(kw.get("text"), True)
            self.assertEqual(kw.get("encoding"), "utf-8")
            self.assertEqual(kw.get("errors"), "replace")

        with tempfile.TemporaryDirectory() as td:
            with mock.patch.object(pr.subprocess, "check_output", return_value=f"{td}\n") as mock_co:
                with self.assertRaises(FileNotFoundError):
                    pr.find_rust_stdlib_notices("prefix")
            _, kw = mock_co.call_args
            self.assertIs(kw.get("text"), True)
            self.assertEqual(kw.get("encoding"), "utf-8")

    def test_live_regex_syntax_unicode_notice_discovery(self) -> None:
        meta = pr.load_cargo_metadata()
        lic_path = pr.find_regex_syntax_unicode_license(meta)
        lic_text = lic_path.read_text(encoding="utf-8")
        self.assertIn("1991-2018 Unicode, Inc.", lic_text)
        for target in (
            "x86_64-pc-windows-msvc",
            "x86_64-unknown-linux-gnu",
            "aarch64-apple-darwin",
        ):
            self.assertTrue(
                pr.regex_syntax_uses_unicode_tables(target),
                f"expected regex-syntax Unicode tables enabled for {target}",
            )


if __name__ == "__main__":
    unittest.main()
