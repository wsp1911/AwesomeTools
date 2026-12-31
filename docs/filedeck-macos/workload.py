"""Isolated FileDeck fixtures, shared by the two macOS runners."""

import json
import struct
import zlib
from pathlib import Path

APPS = {
    "GPUI": ("filedeck", "FileDeck", "layout.json"),
    "CPUI": ("filedeck-cpui", "FileDeck CPUI", "layout-cpui.json"),
}
SCENES = {
    "small": ["small-a", "small-b"],
    "medium": ["medium-0", "small-b"],
    "large": ["large", "small-b"],
    "quad": [f"medium-{i}" for i in range(4)],
    "compact": ["medium-0", "small-b"],
    "icons": ["photos", "small-b"],
    "icons60": ["photos", "small-b"],
    "preview": ["preview", "small-b"],
    "search": ["tree", "small-b"],
    "copy": ["batch", "out"],
}
COUNTS = {
    "small": 128,
    "medium": 10000,
    "large": 100000,
    "quad": 10000,
    "compact": 10000,
    "icons": 1500,
    "icons60": 1500,
    "preview": 1,
    "search": 100,
    "copy": 256,
}


def png(w, h):
    def chunk(kind, data):
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data))
        )

    header = struct.pack(">2I5B", w, h, 8, 2, 0, 0, 0)
    row = bytes((i * 13 % 251) for i in range(w * 3))
    data = b"".join(b"\0" + row[i:] + row[:i] for i in (y % len(row) for y in range(h)))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(data, 2))
        + chunk(b"IEND", b"")
    )


def batch(root):
    (root / "batch").mkdir()
    payload = bytes(range(256)) * 1024
    for i in range(256):
        (root / "batch" / f"{i:03}.bin").write_bytes(payload)


def make(root):
    root.mkdir()

    def files(folder, n, search=False):
        folder.mkdir()
        for i in range(n):
            prefix = (
                "needle"
                if search and i == 517
                else ("报告" if i % 3 == 0 else "report")
            )
            ext = ("rs", "md", "txt", "csv", "log")[i % 5]
            with (folder / f"{prefix}-{i:06}.{ext}").open("xb") as f:
                f.truncate((i * 8191) % 32768)

    for name in ("small-a", "small-b"):
        files(root / name, 128)
    for name in SCENES["quad"]:
        files(root / name, 10000)
    files(root / "large", 100000)
    (root / "tree").mkdir()
    for j in range(100):
        files(root / "tree" / f"{j:03}", 1000, True)
    (root / "photos").mkdir()
    data = png(512, 384)
    for i in range(1500):
        (root / "photos" / f"{i:04}.png").write_bytes(data)
    (root / "preview").mkdir()
    (root / "preview" / "test.png").write_bytes(png(3840, 2160))
    batch(root)
    (root.parent / "complete").touch()


def setup(work, version, scene, home):
    folder = home / "Library/Application Support/FileDeck"
    folder.mkdir(parents=True)
    layout = folder / APPS[version][2]
    panes = []
    for i, name in enumerate(SCENES[scene]):
        view = scene if i == 0 and scene in ("compact", "icons") else "list"
        if i == 0 and scene == "icons60":
            view = "icons"
        base = work / "data" / name
        if name == "out":
            base = home / "out"
            base.mkdir()
        tab = dict(path=str(base), view=dict(mode=view, iconSize="medium"))
        pane = dict(tabs=[tab])
        if scene == "preview" and i == 0:
            pane["previewHeight"] = "default"
            tab.update(selected="test.png", preview="test.png")
        panes.append(pane)
    layout.write_text(
        json.dumps(
            dict(
                layout="quad" if scene == "quad" else "side",
                windowSize=dict(width=1400, height=840),
                panes=panes,
            )
        )
    )
    return layout


if __name__ == "__main__":
    make(Path.cwd() / "data")
