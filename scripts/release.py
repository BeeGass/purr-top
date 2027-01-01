"""Validate and stage the complete purr-top release."""

import argparse
import hashlib
from pathlib import Path, PurePosixPath
import re
import tarfile
import tomllib
import zipfile
from zlib import error as CompressionError

__all__ = ["main"]
ROOT = Path(__file__).resolve().parents[1]
REPO = "https://github.com/BeeGass/purr-top"
PACKAGES = {"purr-top": "Cargo.toml", "purr-top-widget": "widget/Cargo.toml"}
TARGETS = (
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
)


def _version(root: Path, tag: str | None) -> str:
    versions = {
        name: tomllib.loads((root / path).read_text(encoding="utf-8"))["package"]["version"]
        for name, path in PACKAGES.items()
    }
    version = versions["purr-top"]
    if not isinstance(version, str) or not re.fullmatch(
        r"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?", version
    ):
        raise ValueError(f"Invalid release version {version!r}")
    if versions["purr-top-widget"] != version:
        raise ValueError("The app and widget Cargo.toml versions must match")
    packages = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    for name in PACKAGES:
        locked = [p["version"] for p in packages if p["name"] == name and "source" not in p]
        if locked != [version]:
            raise ValueError(f"Cargo.lock must contain exactly one local {name} at {version}")
    if tag is not None and tag != f"v{version}":
        raise ValueError(f"Tag {tag!r} must match v{version}")
    return version


def _check_archive(path: Path, package: str, target: str) -> None:
    root = path.name.removesuffix(".tar.gz")
    windows = target.endswith("-windows-msvc")
    binary = f"{package}.exe" if windows else package
    names = {binary, "LICENSE"}
    if package == "purr-top":
        names.update(
            {
                "licenses/OFL.txt",
                "licenses/FALLBACK-NOTICES.txt",
                "licenses/Apache-2.0.txt",
            }
        )
    elif "-linux-" in target:
        names.update(
            {
                "gnome/cat.svg",
                "gnome/extension.js",
                "gnome/install.sh",
                "gnome/metadata.json",
                "gnome/preview.js",
                "gnome/stylesheet.css",
                "examples/polybar/config.ini",
                "examples/waybar/cat.svg",
                "examples/waybar/config.jsonc",
                "examples/waybar/style.css",
            }
        )
    required = {f"{root}/{name}" for name in names}
    directories = {
        str(parent)
        for member in required
        for parent in PurePosixPath(member).parents
        if parent != PurePosixPath(".")
    }
    seen = set()
    with tarfile.open(path, "r:gz") as archive:
        for member in archive:
            name = member.name
            if name in seen:
                raise ValueError(f"{path.name} has duplicate member {name!r}")
            seen.add(name)
            if member.mode & 0o7000:
                raise ValueError(f"{path.name} has special permission bits on {name!r}")
            if member.isdir() and name in directories and member.size == 0:
                continue
            if (
                name not in required
                or member.type not in (tarfile.REGTYPE, tarfile.AREGTYPE)
                or member.issparse()
                or member.size <= 0
            ):
                raise ValueError(f"{path.name} has an unexpected, unsafe or empty member {name!r}")
            if name == f"{root}/{binary}" and not windows and member.mode & 0o111 != 0o111:
                raise ValueError(f"{path.name} has a non-executable binary {name!r}")
            required.remove(name)
        if required:
            raise ValueError(f"{path.name} is missing members {sorted(required)}")
        # tarfile can stop after consuming a malformed header. Check both zero
        # blocks at the end of the last member, then read through the gzip footer.
        archive.fileobj.seek(archive.offset)
        marker = bytes(2 * tarfile.BLOCKSIZE)
        if archive.fileobj.read(len(marker)) != marker:
            raise ValueError(f"{path.name} has an invalid tar end marker")
        while chunk := archive.fileobj.read(65536):
            if chunk.strip(b"\0"):
                raise ValueError(f"{path.name} has data after its tar end marker")


def _check_zip(path: Path) -> None:
    # The Windows archive that passed the executable smoke tests is the reference.
    with tarfile.open(path.with_suffix(".tar.gz"), "r:gz") as source, zipfile.ZipFile(path) as z:
        files = {m.name: m for m in source if m.isfile()}
        folders = {parent.as_posix() + "/" for name in files for parent in PurePosixPath(name).parents
                   if parent != PurePosixPath(".")}
        if len(z.namelist()) != len(set(z.namelist())):
            raise ValueError(f"Duplicate entry in {path.name}")
        for entry in z.infolist():
            if entry.is_dir() and entry.filename in folders:
                continue
            member = files.pop(entry.filename, None)
            if member is None or entry.file_size != member.size or entry.external_attr >> 28 == 10:
                raise ValueError(f"Unexpected ZIP entry {entry.filename!r}")
            with source.extractfile(member) as original, z.open(entry) as actual:
                if hashlib.file_digest(original, "sha256").digest() != hashlib.file_digest(actual, "sha256").digest():
                    raise ValueError(f"Different ZIP content for {entry.filename!r}")
        if files:
            raise ValueError(f"Missing ZIP files in {path.name}")


def _native_packages(version: str) -> dict[str, bytes]:
    expected = {}
    for package in PACKAGES:
        for cpu, deb in (("x86_64", "amd64"), ("aarch64", "arm64")):
            expected[f"{package}_{version}_{deb}.deb"] = b"!<arch>\n"
            expected[f"{package}-{version}-1.{cpu}.rpm"] = b"\xed\xab\xee\xdb"
            expected[f"{package}-{version}-1-{cpu}.pkg.tar.zst"] = b"\x28\xb5\x2f\xfd"
    return expected


def _notes(version: str, run_id: int, assets: set[str]) -> str:
    body = (ROOT / "packaging/release-notes.md").read_text(encoding="utf-8")
    download = f"{REPO}/releases/download/v{version}"
    values = {
        "version": version, "source": f"{REPO}/blob/v{version}", "download": download,
        "release": f"{REPO}/releases/tag/v{version}", "run": f"{REPO}/actions/runs/{run_id}",
    }
    for key, value in values.items():
        body = body.replace("{{" + key + "}}", value)
    if "{{" in body or not body.startswith(f"# purr-top v{version} "):
        raise ValueError("Invalid release notes header or template variable")
    linked = set(re.findall(re.escape(download) + r"/([^)]+)\)", body))
    if linked != assets | {"SHA256SUMS"}:
        raise ValueError("Release notes must link exactly the verified downloads")
    return body


def _stage(directory: Path, version: str, run_id: int, *, verify: bool) -> None:
    if run_id < 1:
        raise ValueError("The workflow run ID must be positive")
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError(f"Expected a release directory at {directory}")
    archives = {
        f"{package}-{version}-{target}.tar.gz": (package, target)
        for package in PACKAGES
        for target in TARGETS
    }
    files = {path.name: path for path in directory.iterdir()}
    packages = _native_packages(version)
    zips = {name.removesuffix(".tar.gz") + ".zip" for name in archives if "windows" in name}
    assets = set(archives) | packages.keys() | zips
    expected = assets.copy()
    if verify:
        expected.update({"SHA256SUMS", "release.md"})
    if expected != files.keys():
        raise ValueError(
            f"Release inventory mismatch. Missing {sorted(expected - files.keys())}, "
            f"unexpected {sorted(files.keys() - expected)}"
        )
    for path in files.values():
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Invalid or empty release file {path.name!r}")

    checksums = []
    for name in sorted(assets):
        path = files[name]
        if name in archives:
            _check_archive(path, *archives[name])
        elif name in zips:
            _check_zip(path)
        else:
            magic = packages[name]
            with path.open("rb") as package_file:
                if package_file.read(len(magic)) != magic:
                    raise ValueError(f"Incorrect native package format in {name}")
        with path.open("rb") as archive:
            digest = hashlib.file_digest(archive, "sha256").hexdigest()
        checksums.append(f"{digest}  {name}\n")

    metadata = {
        "SHA256SUMS": "".join(checksums).encode("utf-8"),
        "release.md": _notes(version, run_id, assets).encode("utf-8"),
    }
    for name, content in metadata.items():
        path = directory / name
        if verify:
            if path.read_bytes() != content:
                raise ValueError(f"{name} does not match the verified release")
        else:
            with path.open("xb") as output:
                output.write(content)


def main() -> None:
    """Read a release version, stage verified archives or check an existing payload."""
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("version").add_argument("--tag")
    for command in ("prepare", "verify"):
        stage = commands.add_parser(command)
        stage.add_argument("directory", type=Path)
        stage.add_argument("--run-id", required=True, type=int)
        if command == "verify":
            stage.add_argument("--tag", required=True)
    options = parser.parse_args()
    try:
        version = _version(ROOT, getattr(options, "tag", None))
        if options.command == "version":
            print(version)
        else:
            _stage(
                options.directory, version, options.run_id, verify=options.command == "verify"
            )
    except (
        ValueError, OSError, KeyError, TypeError, EOFError, tarfile.TarError, zipfile.BadZipFile, CompressionError
    ) as error:
        parser.exit(1, f"Release verification failed. {error}\n")


if __name__ == "__main__":
    main()
