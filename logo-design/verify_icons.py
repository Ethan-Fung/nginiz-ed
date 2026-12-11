"""Sanity-check the icon assets after applying the Sunset palette.

Exit code 0 = every check passed. Run from the repo root:
    python logo-design/verify_icons.py
"""

import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
RESOURCES = ROOT / "crates" / "zed" / "resources"
ICO_DIR = RESOURCES / "windows"

PNG_TARGETS = {
    "app-icon.png": 512,
    "app-icon@2x.png": 1024,
    "app-icon-dev.png": 512,
    "app-icon-dev@2x.png": 1024,
    "app-icon-preview.png": 512,
    "app-icon-preview@2x.png": 1024,
    "app-icon-nightly.png": 512,
    "app-icon-nightly@2x.png": 1024,
}

ICO_TARGETS = ["app-icon.ico", "app-icon-dev.ico", "app-icon-preview.ico", "app-icon-nightly.ico"]

EXPECTED_ICO_SIZES = [256, 128, 64, 32, 16]

failures: list[str] = []


def check(condition: bool, message: str) -> None:
    if not condition:
        failures.append(message)
        print(f"FAIL  {message}")


def expected_bbox(size: int) -> tuple[int, int, int, int]:
    scale = size / 512
    return (
        round(47 * scale),
        round(50 * scale),
        round(464 * scale),
        round(469 * scale),
    )


def verify_png(name: str, size: int) -> None:
    path = RESOURCES / name
    image = Image.open(path).convert("RGBA")
    pixels = np.array(image)
    check(image.size == (size, size), f"{name}: size {image.size} != {(size, size)}")

    alpha = pixels[:, :, 3]
    ys, xs = np.where(alpha > 8)
    check(len(xs) > 0, f"{name}: fully transparent")
    bbox = (int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max()))
    want = expected_bbox(size)
    check(
        all(abs(actual - expected) <= 2 for actual, expected in zip(bbox, want)),
        f"{name}: tile bbox {bbox} != {want}",
    )

    glyph = (alpha > 200) & (pixels[:, :, 0] > 140)
    share = glyph.sum() / alpha.size
    check(0.03 < share < 0.15, f"{name}: glyph coverage {share:.3f} outside 0.03-0.15")

    red = pixels[glyph][:, 0].mean()
    green = pixels[glyph][:, 1].mean()
    blue = pixels[glyph][:, 2].mean()
    check(
        red > green > blue and red - blue > 60,
        f"{name}: glyph not orange (rgb means {red:.0f}/{green:.0f}/{blue:.0f})",
    )

    dark = pixels[alpha == 255][:, :3].mean()
    check(dark < 90, f"{name}: background not deep black (mean {dark:.0f})")


def verify_ico(name: str) -> None:
    path = ICO_DIR / name
    data = path.read_bytes()
    check(data[:4] == b"\x00\x00\x01\x00", f"{name}: not an ICO container")
    count = struct.unpack("<H", data[4:6])[0]
    check(count == len(EXPECTED_ICO_SIZES), f"{name}: {count} frames != {len(EXPECTED_ICO_SIZES)}")

    sizes = []
    for index in range(count):
        entry = data[6 + index * 16 : 22 + index * 16]
        width, height, _colors, _res, _planes, _bits, length, offset = struct.unpack(
            "<BBBBHHII", entry
        )
        width = width or 256
        height = height or 256
        sizes.append(width)
        blob = data[offset : offset + length]
        is_png = blob[:8] == b"\x89PNG\r\n\x1a\n"
        if width == 256:
            check(is_png, f"{name}: 256px frame should be PNG-compressed")
        else:
            check(not is_png, f"{name}: {width}px frame should be a BMP/DIB payload")

    check(sorted(sizes) == sorted(EXPECTED_ICO_SIZES), f"{name}: frame sizes {sizes}")

    image = Image.open(path)
    check(sorted(image.info.get("sizes", [])) == sorted((s, s) for s in EXPECTED_ICO_SIZES),
          f"{name}: Pillow sees {sorted(image.info.get('sizes', []))}")

    for size in EXPECTED_ICO_SIZES:
        image = Image.open(path)
        image.size = (size, size)
        image.load()
        frame_pixels = np.array(image.convert("RGBA"))
        alpha = frame_pixels[:, :, 3]
        check((alpha > 8).any(), f"{name}: {size}px frame renders empty")

        # Windows draws these edge to edge; a padded frame shows up as an icon
        # that is visibly smaller than every other app in the taskbar.
        ys, xs = np.where(alpha > 8)
        fills_canvas = (
            len(xs) > 0
            and xs.min() <= 1
            and ys.min() <= 1
            and xs.max() >= size - 2
            and ys.max() >= size - 2
        )
        check(fills_canvas, f"{name}: {size}px frame does not fill the canvas")


def verify_channels_identical() -> None:
    ico_blobs = {(ICO_DIR / name).read_bytes() for name in ICO_TARGETS}
    check(len(ico_blobs) == 1, "channel .ico files differ")
    png_blobs = {(RESOURCES / name).read_bytes() for name in PNG_TARGETS if name.endswith(".png")}
    check(len(png_blobs) == 2, "channel .png files differ (expected 2: 512 and 1024)")


def main() -> int:
    for name, size in PNG_TARGETS.items():
        verify_png(name, size)
    for name in ICO_TARGETS:
        verify_ico(name)
    verify_channels_identical()

    if failures:
        print(f"\n{len(failures)} check(s) failed")
        return 1
    print("\nall icon checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
