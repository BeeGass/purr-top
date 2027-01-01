#!/usr/bin/env python3
"""Publish lossless native captures in self-contained, accessible SVG figures."""

import argparse
import base64
from pathlib import Path
import re
import struct
from xml.etree import ElementTree as ET
from xml.sax.saxutils import escape

__all__ = ["main"]
ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / ".assets"
NAMES = {
    "spacious": "Job queue in Warm Graphite",
    "paper": "Job queue in Warm Paper",
    "compact": "Compact queue with per-card GPU lending and all columns",
    "customize": "Queue layout and column visibility",
    "overview": "Scheduling explanation for a waiting job",
    "lending": "Linked owner and guest jobs on a shared GPU",
    "timeline": "Job placement and scheduling timeline",
    "logs": "Inspector with live log output",
    "advanced": "Submission form with resources, environment and command preview",
    "appearance": "Appearance, accent and motion settings",
    "preferences-paper": "Appearance settings in Warm Paper",
    "preferences-table": "Table preferences and optional measurements",
    "monitoring": "Refresh intervals and monitoring preferences",
    "new-jobs": "Submission defaults and saved templates",
    "keys": "Interactive shortcut reference",
    "widget": "GNOME queue preview with the desktop launcher",
    "widget-bottom": "Queue preview above a bottom panel",
    "widget-paper": "Standalone GNOME widget in Warm Paper",
    "widget-waybar": "Waybar module with its native job tooltip",
}


def _size(data: bytes) -> tuple[int, int]:
    if not data.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"):
        raise ValueError("Expected a native PNG capture")
    return struct.unpack(">II", data[16:24])


def _figure(name: str, data: bytes) -> str:
    width, height = _size(data)
    title = escape(NAMES[name])
    encoded = base64.b64encode(data).decode("ascii")
    return f"""<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
     width="{width}" height="{height}" viewBox="0 0 {width} {height}"
     role="img" aria-labelledby="title description">
  <title id="title">purr-top · {title}</title>
  <desc id="description">Native screenshot with simulated jobs. The embedded capture preserves text and pixel alignment.</desc>
  <image width="{width}" height="{height}" xlink:href="data:image/png;base64,{encoded}"/>
</svg>
"""


def _check() -> None:
    for name in NAMES:
        path = ASSETS / f"{name}.svg"
        text = path.read_text(encoding="utf-8")
        root = ET.fromstring(text)
        href = root.find("{http://www.w3.org/2000/svg}image").attrib["{http://www.w3.org/1999/xlink}href"]
        data = base64.b64decode(href.removeprefix("data:image/png;base64,"), validate=True)
        if text != _figure(name, data):
            raise ValueError(f"Incorrect dimensions or content in {path.name}")
    if (ASSETS / "cat.svg").read_bytes() != (ROOT / "gnome/cat.svg").read_bytes():
        raise ValueError("Panel emblem changed. Regenerate the documentation assets.")
    for path in ASSETS.glob("*.svg"):
        ET.parse(path)
    for doc in [*ROOT.glob("*.md"), *(ROOT / "docs").rglob("*.md")]:
        for ref in re.findall(r"\]\(([^)\s]+)\)", doc.read_text(encoding="utf-8")):
            if ref.startswith(("https://", "http://", "#", "mailto:")):
                continue
            target = (doc.parent / ref.split("#")[0]).resolve()
            if not target.is_relative_to(ROOT) or not target.exists():
                raise ValueError(f"{doc.name} has a broken link to {ref}")
            if target.suffix.lower() in {".svg", ".png", ".jpeg", ".jpg", ".webp", ".gif"}:
                if target.parent != ASSETS or target.suffix != ".svg":
                    raise ValueError(f"Documentation image outside the SVG collection in {doc.name}")
    print(f"Verified {len(NAMES)} native captures and local documentation links.")


def main() -> None:
    """Refresh any supplied captures, then verify the complete public collection."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--from-dir", type=Path, help="Folder with named mock PNG captures")
    options = parser.parse_args()
    if options.from_dir:
        ASSETS.mkdir(exist_ok=True)
        (ASSETS / "cat.svg").write_bytes((ROOT / "gnome/cat.svg").read_bytes())
        for name in NAMES:
            path = options.from_dir / f"{name}.png"
            if path.is_file():
                (ASSETS / f"{name}.svg").write_text(_figure(name, path.read_bytes()), encoding="utf-8")
    _check()


if __name__ == "__main__":
    main()
