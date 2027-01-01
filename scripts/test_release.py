"""Tests for the version, archive and publication checks."""

import gzip
from io import BytesIO
from pathlib import Path
import tarfile
from tempfile import TemporaryDirectory
import unittest
import zipfile

from release import _stage, _version

__all__ = []
VERSION = "1.2.3"
RUN_ID = 1234
LINUX = "x86_64-unknown-linux-gnu"


def _member(
    name: str, data: bytes = b"release fixture", mode: int = 0o644
) -> tuple[tarfile.TarInfo, bytes]:
    entry = tarfile.TarInfo(name)
    entry.size = len(data)
    entry.mode = mode
    return entry, data


def _write_archive(path: Path, members: list[tuple[tarfile.TarInfo, bytes]]) -> None:
    with tarfile.open(path, "w:gz") as archive:
        for entry, data in members:
            archive.addfile(entry, BytesIO(data))


class ReleaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.directory = self.root / "archives"
        self.directory.mkdir()

    def _write_versions(self, widget: str, locked_widget: str) -> None:
        (self.root / "widget").mkdir(exist_ok=True)
        (self.root / "Cargo.toml").write_text(
            f'[package]\nversion = "{VERSION}"\n', encoding="utf-8"
        )
        (self.root / "widget/Cargo.toml").write_text(
            f'[package]\nversion = "{widget}"\n', encoding="utf-8"
        )
        (self.root / "Cargo.lock").write_text(
            f'[[package]]\nname = "purr-top"\nversion = "{VERSION}"\n'
            f'[[package]]\nname = "purr-top-widget"\nversion = "{locked_widget}"\n',
            encoding="utf-8",
        )

    def _write_archives(self) -> None:
        for target in (
            LINUX,
            "aarch64-unknown-linux-gnu",
            "aarch64-apple-darwin",
            "x86_64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ):
            for package in ("purr-top", "purr-top-widget"):
                folder = f"{package}-{VERSION}-{target}"
                windows = target == "x86_64-pc-windows-msvc"
                binary = f"{package}.exe" if windows else package
                files = ["LICENSE"]
                if package == "purr-top":
                    files += [
                        "licenses/Apache-2.0.txt",
                        "licenses/OFL.txt",
                        "licenses/FALLBACK-NOTICES.txt",
                    ]
                elif "linux" in target:
                    files += [
                        "gnome/install.sh",
                        "gnome/extension.js",
                        "gnome/preview.js",
                        "gnome/metadata.json",
                        "gnome/cat.svg",
                        "gnome/stylesheet.css",
                        "examples/polybar/config.ini",
                        "examples/waybar/config.jsonc",
                        "examples/waybar/style.css",
                        "examples/waybar/cat.svg",
                    ]
                members = [_member(f"{folder}/{name}") for name in files]
                members.append(_member(f"{folder}/{binary}", mode=0o644 if windows else 0o755))
                _write_archive(self.directory / f"{folder}.tar.gz", members)
                if windows:
                    with zipfile.ZipFile(self.directory / f"{folder}.zip", "w") as z:
                        for entry, data in members:
                            z.writestr(entry.name, data)
                elif "linux" in target:
                    cpu, _, _ = target.partition("-")
                    deb = "amd64" if cpu == "x86_64" else "arm64"
                    (self.directory / f"{package}_{VERSION}_{deb}.deb").write_bytes(b"!<arch>\nfixture")
                    (self.directory / f"{package}-{VERSION}-1.{cpu}.rpm").write_bytes(b"\xed\xab\xee\xdbfixture")
                    (self.directory / f"{package}-{VERSION}-1-{cpu}.pkg.tar.zst").write_bytes(b"\x28\xb5\x2f\xfdfixture")

    def test_packages_and_windows_content_must_match(self) -> None:
        self._write_archives()
        deb = self.directory / f"purr-top_{VERSION}_arm64.deb"
        deb.write_bytes(b"unexpected package")
        with self.assertRaisesRegex(ValueError, "native package format"):
            _stage(self.directory, VERSION, RUN_ID, verify=False)
        self._write_archives()
        folder = f"purr-top-{VERSION}-x86_64-pc-windows-msvc"
        with zipfile.ZipFile(self.directory / f"{folder}.zip", "w") as archive:
            archive.writestr(f"{folder}/purr-top.exe", b"changed fixture")
        with self.assertRaisesRegex(ValueError, "Different ZIP content"):
            _stage(self.directory, VERSION, RUN_ID, verify=False)

    def test_version_requires_matching_manifests_lockfile_and_tag(self) -> None:
        self._write_versions(VERSION, VERSION)
        self.assertEqual(_version(self.root, f"v{VERSION}"), VERSION)
        with self.assertRaisesRegex(ValueError, "Tag"):
            _version(self.root, "v0.0.1")
        self._write_versions(VERSION, "0.0.1")
        with self.assertRaisesRegex(ValueError, "Cargo.lock"):
            _version(self.root, None)
        self._write_versions("0.0.1", VERSION)
        with self.assertRaisesRegex(ValueError, "Cargo.toml"):
            _version(self.root, None)
        (self.root / "Cargo.toml").write_text('[package]\nversion = "invalid"\n', encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Invalid release version"):
            _version(self.root, None)

    def test_missing_unexpected_and_empty_assets_are_rejected(self) -> None:
        self._write_archives()
        archive = self.directory / f"purr-top-{VERSION}-{LINUX}.tar.gz"
        archive.unlink()
        with self.assertRaisesRegex(ValueError, "Missing"):
            _stage(self.directory, VERSION, RUN_ID, verify=False)
        self._write_archives()
        unexpected = self.directory / "unexpected"
        unexpected.touch()
        with self.assertRaisesRegex(ValueError, "unexpected"):
            _stage(self.directory, VERSION, RUN_ID, verify=False)
        unexpected.unlink()
        archive.write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "empty release file"):
            _stage(self.directory, VERSION, RUN_ID, verify=False)
        self.assertFalse((self.directory / "SHA256SUMS").exists())

    def test_archive_members_must_be_complete_unique_regular_and_executable(self) -> None:
        self._write_archives()
        folder = f"purr-top-{VERSION}-{LINUX}"
        archive = self.directory / f"{folder}.tar.gz"
        files = [
            _member(f"{folder}/{name}")
            for name in ("LICENSE", "licenses/OFL.txt", "licenses/Apache-2.0.txt")
        ]
        notices = _member(f"{folder}/licenses/FALLBACK-NOTICES.txt")
        binary = _member(f"{folder}/purr-top", mode=0o755)
        link = tarfile.TarInfo(notices[0].name)
        link.type = tarfile.SYMTYPE
        link.linkname = "OFL.txt"
        for error, members in (
            ("missing members", files + [binary]),
            ("duplicate member", files + [binary, notices, notices]),
            ("unsafe or empty", files + [binary, _member(notices[0].name, data=b"")]),
            ("unsafe or empty", files + [binary, (link, b"")]),
            ("unsafe or empty", files + [binary, notices, _member(f"{folder}/../escape")]),
            ("non-executable", files + [notices, _member(binary[0].name)]),
        ):
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                _write_archive(archive, members)
                _stage(self.directory, VERSION, RUN_ID, verify=False)

    def test_tar_needs_both_end_blocks_and_zero_padding(self) -> None:
        self._write_archives()
        archive = self.directory / f"purr-top-{VERSION}-{LINUX}.tar.gz"
        with tarfile.open(archive) as stream:
            stream.getmembers()
            prefix = gzip.decompress(archive.read_bytes())[:stream.offset]
        block = bytes(tarfile.BLOCKSIZE)
        for trailer in (block, b"x" * len(block) + block, block * 2 + b"extra"):
            with self.subTest(size=len(trailer)), self.assertRaisesRegex(ValueError, "tar end"):
                archive.write_bytes(gzip.compress(prefix + trailer))
                _stage(self.directory, VERSION, RUN_ID, verify=False)

    def test_verified_payload_requires_exact_checksums_and_notes(self) -> None:
        self._write_archives()
        _stage(self.directory, VERSION, RUN_ID, verify=False)
        _stage(self.directory, VERSION, RUN_ID, verify=True)
        ledger = self.directory / "SHA256SUMS"
        original = ledger.read_bytes()
        rows = original.splitlines(keepends=True)
        self.assertEqual(len(rows), 24)
        for changed in (rows[1:], rows + rows[:1]):
            ledger.write_bytes(b"".join(changed))
            with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
                _stage(self.directory, VERSION, RUN_ID, verify=True)
        ledger.write_bytes(original)
        notes = self.directory / "release.md"
        self.assertIn(f"/actions/runs/{RUN_ID}", notes.read_text(encoding="utf-8"))
        with self.assertRaisesRegex(ValueError, "release.md"):
            _stage(self.directory, VERSION, RUN_ID + 1, verify=True)
        notes.write_text("changed notes", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "release.md"):
            _stage(self.directory, VERSION, RUN_ID, verify=True)


if __name__ == "__main__":
    unittest.main()
