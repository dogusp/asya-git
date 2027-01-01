#!/usr/bin/env python3
"""Makes the icons of Windows and macOS from the drawing in share/. Run it after the drawing changed and commit what it writes.

Needs ImageMagick with librsvg. The files it makes are in the repository, so no build needs either.
"""

import struct
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
DRAWING = HERE / "share/io.github.dogusp.asya-for-git.svg"
ICO = (16, 20, 24, 32, 40, 48, 64, 256)
# The type of each picture in an .icns file, and its size in pixels.
ICNS = (
    (b"icp4", 16), (b"ic11", 32), (b"icp5", 32), (b"ic12", 64), (b"ic07", 128),
    (b"ic13", 256), (b"ic08", 256), (b"ic14", 512), (b"ic09", 512), (b"ic10", 1024),
)
# Up to this size the lines are drawn thicker and the tile fills the picture: the big drawing would blur there.
SMALL = 24
SMALL_BODY = (
    '<rect width="128" height="128" rx="28" fill="#005db9"/>'
    '<path d="M42 30V98" fill="none" stroke="#ffffff" stroke-width="14"/>'
    '<path d="M42 80C42 58 90 70 90 44" fill="none" stroke="#7db9f3" stroke-width="14" stroke-linecap="round"/>'
    '<circle cx="42" cy="30" r="16" fill="#ffffff"/><circle cx="42" cy="98" r="16" fill="#ffffff"/>'
    '<circle cx="90" cy="38" r="16" fill="#7db9f3"/>'
)


def body() -> str:
    text = DRAWING.read_text(encoding="utf-8")
    return text[text.index("<rect"):text.rindex("</svg>")]


def picture(size: int, scale: float = 1.0) -> bytes:
    """A PNG of this size. `scale` makes the drawing smaller about its middle."""
    inner = SMALL_BODY if size <= SMALL else body()
    move = 64 * (1 - scale)
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 128 128">'
        f'<g transform="translate({move} {move}) scale({scale})">{inner}</g></svg>'
    )
    command = ["magick", "-background", "none", "svg:-", "-strip", "-define", "png:exclude-chunks=date,time", "png32:-"]
    return subprocess.run(command, input=svg.encode(), stdout=subprocess.PIPE, check=True).stdout


def bitmap(size: int, png: bytes) -> bytes:
    """The same picture as Windows wants the small ones in an .ico file: BGRA rows from the bottom, then a mask that says nothing."""
    command = ["magick", "png:-", "-depth", "8", "-flip", "bgra:-"]
    pixels = subprocess.run(command, input=png, stdout=subprocess.PIPE, check=True).stdout
    mask = bytes((size + 31) // 32 * 4 * size)
    return struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, len(pixels) + len(mask), 0, 0, 0, 0) + pixels + mask


def ico(pictures: list[tuple[int, bytes]]) -> bytes:
    offset = 6 + 16 * len(pictures)
    head, data = struct.pack("<HHH", 0, 1, len(pictures)), b""
    for size, png in pictures:
        # Not every program reads a small one that is a PNG. 256 is written as 0.
        image = png if size == 256 else bitmap(size, png)
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset + len(data))
        data += image
    return head + data


def icns(pictures: list[tuple[bytes, bytes]]) -> bytes:
    data = b"".join(kind + struct.pack(">I", 8 + len(png)) + png for kind, png in pictures)
    return b"icns" + struct.pack(">I", 8 + len(data)) + data


def main() -> None:
    windows = [(size, picture(size)) for size in ICO]
    (HERE / "windows/asya-for-git.ico").write_bytes(ico(windows))
    (HERE / "windows/asya-for-git.png").write_bytes(dict(windows)[256])
    # Apple's grid: the tile is 824 of 1024 wide, ours 112 of 128. At the smallest size every pixel is needed.
    mac = [(kind, picture(size, 1.0 if size <= SMALL else 824 / 1024 / (112 / 128))) for kind, size in ICNS]
    (HERE / "macos/asya-for-git.icns").write_bytes(icns(mac))


if __name__ == "__main__":
    main()
