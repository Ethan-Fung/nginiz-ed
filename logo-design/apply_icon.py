"""Apply the chosen "B · Sunset" logo to every shipped app-icon asset.

Run from the repo root:  python logo-design/apply_icon.py
"""

import struct
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
RESOURCES = ROOT / "crates" / "zed" / "resources"
ICO_DIR = RESOURCES / "windows"
MASTER = HERE / "png" / "logo-b-sunset@1024.png"
SMALL_MASTER = HERE / "png" / "logo-b-sunset-small@1024.png"
# Windows draws taskbar icons edge to edge, so the .ico frames come from the
# full-bleed masters; reusing the padded macOS grid makes the icon look smaller
# than every other app in the taskbar.
ICO_MASTER = HERE / "png" / "logo-b-sunset-windows@1024.png"
ICO_SMALL_MASTER = HERE / "png" / "logo-b-sunset-windows-small@1024.png"

PNG_TARGETS = [
    "app-icon.png",
    "app-icon@2x.png",
    "app-icon-dev.png",
    "app-icon-dev@2x.png",
    "app-icon-preview.png",
    "app-icon-preview@2x.png",
    "app-icon-nightly.png",
    "app-icon-nightly@2x.png",
]

ICO_TARGETS = [
    "app-icon.ico",
    "app-icon-dev.ico",
    "app-icon-preview.ico",
    "app-icon-nightly.ico",
]

ICO_SIZES = [256, 128, 64, 32, 16]


def png_size(name: str) -> int:
    return 1024 if "@2x" in name else 512


def clean_alpha(image: Image.Image) -> Image.Image:
    """Drop near-transparent pixels: resampling leaves stray colour under alpha ~0."""
    pixels = np.array(image.convert("RGBA"))
    pixels[pixels[:, :, 3] < 8] = 0
    return Image.fromarray(pixels, "RGBA")


def downscale(master: Image.Image, size: int) -> Image.Image:
    return clean_alpha(master.resize((size, size), Image.LANCZOS))


def dib_frame(image: Image.Image) -> bytes:
    """32bpp bottom-up DIB with the 1bpp transparency mask, as Windows expects in .ico."""
    rgba = image.convert("RGBA")
    width, height = rgba.size
    pixels = rgba.load()

    xor_rows = []
    for y in range(height - 1, -1, -1):
        row = bytearray()
        for x in range(width):
            red, green, blue, alpha = pixels[x, y]
            row += bytes((blue, green, red, alpha))
        xor_rows.append(bytes(row))
    xor_bitmap = b"".join(xor_rows)

    mask_stride = ((width + 31) // 32) * 4
    mask_rows = []
    for y in range(height - 1, -1, -1):
        row = bytearray(mask_stride)
        for x in range(width):
            if pixels[x, y][3] == 0:
                row[x // 8] |= 0x80 >> (x % 8)
        mask_rows.append(bytes(row))
    and_mask = b"".join(mask_rows)

    header = struct.pack(
        "<IiiHHIIiiII", 40, width, height * 2, 1, 32, 0, width * height * 4, 0, 0, 0, 0
    )
    return header + xor_bitmap + and_mask


def build_ico(master: Image.Image, small_master: Image.Image) -> bytes:
    frames = []
    for size in ICO_SIZES:
        # The halo and the wide gradient wash out below ~64px, so those frames
        # use the tuned small master instead of the large one.
        source = master if size >= 128 else small_master
        scaled = downscale(source, size)
        if size == 256:
            buffer = HERE / ".ico-frame.png"
            scaled.save(buffer, format="PNG")
            frames.append(buffer.read_bytes())
            buffer.unlink()
        else:
            frames.append(dib_frame(scaled))

    header = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    entries = bytearray()
    for size, payload in zip(ICO_SIZES, frames):
        entries += struct.pack(
            "<BBBBHHII",
            size if size < 256 else 0,
            size if size < 256 else 0,
            0,
            0,
            1,
            32,
            len(payload),
            offset,
        )
        offset += len(payload)
    return header + bytes(entries) + b"".join(frames)


def main() -> None:
    master = Image.open(MASTER).convert("RGBA")
    ico_master = Image.open(ICO_MASTER).convert("RGBA")
    ico_small_master = Image.open(ICO_SMALL_MASTER).convert("RGBA")

    for name in PNG_TARGETS:
        size = png_size(name)
        target = RESOURCES / name
        downscale(master, size).save(target, format="PNG", optimize=True)
        print(f"{target.relative_to(ROOT)}  {size}x{size}")

    ico = build_ico(ico_master, ico_small_master)
    for name in ICO_TARGETS:
        target = ICO_DIR / name
        target.write_bytes(ico)
        print(f"{target.relative_to(ROOT)}  {len(ico)} bytes")


if __name__ == "__main__":
    main()
