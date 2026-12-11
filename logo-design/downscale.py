"""Derive the downscaled icon sizes and the side-by-side comparison sheet."""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
PNG = HERE / "png"

VARIANTS = [
    {
        "name": "logo-a-ember",
        "title": "A · Ember",
        "stops": ["#FF6B1A"],
        "chips": ["#FF6B1A"],
        "note": "纯色橙 · 平涂，无渐变无光效",
    },
    {
        "name": "logo-b-sunset",
        "title": "B · Sunset",
        "stops": ["#FFD166 → #FF8A1F → #EE4A0C"],
        "chips": ["#FFD166", "#FF8A1F", "#EE4A0C"],
        "note": "琥珀到余烬的对角渐变 + 极淡暖光晕",
    },
    {
        "name": "logo-c-molten",
        "title": "C · Molten",
        "stops": ["#FFCE8A → #FF7A18 → #9E2A03"],
        "chips": ["#FFCE8A", "#FF7A18", "#9E2A03"],
        "note": "金属高光 + 橙色描边光晕，层次最重",
    },
]

SIZES = [512, 320, 256, 128, 64, 32, 16]


def derive_sizes() -> None:
    for variant in VARIANTS:
        name = variant["name"]
        big = Image.open(PNG / f"{name}@1024.png").convert("RGBA")
        for size in SIZES:
            big.resize((size, size), Image.LANCZOS).save(PNG / f"{name}@{size}.png")
        print(f"derived {name}")


def font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont:
    candidates = [
        r"C:\Windows\Fonts\msyhbd.ttc" if bold else r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\segoeuib.ttf" if bold else r"C:\Windows\Fonts\segoeui.ttf",
    ]
    for path in candidates:
        if Path(path).exists():
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


def paste_icon(canvas: Image.Image, name: str, size: int, box: int, left: int, top: int) -> None:
    icon = Image.open(PNG / f"{name}@{size}.png").convert("RGBA")
    x = left + (box - size) // 2
    y = top + (box - size) // 2
    canvas.paste(icon, (x, y), icon)


def build_sheet() -> None:
    width, height = 1600, 840
    sheet = Image.new("RGB", (width, height), "#131315")
    draw = ImageDraw.Draw(sheet)

    draw.text((56, 42), "Logo 配色方案 · 深黑底 + 橙色 Z", font=font(31, True), fill="#F3F3F5")
    draw.text((56, 88), "Z 的形状、比例与位置完全沿用原图标，只替换配色", font=font(17), fill="#8A8A91")

    card_w, card_h, gap = 472, 600, 36
    x0 = (width - (card_w * 3 + gap * 2)) // 2
    y0 = 148

    for index, variant in enumerate(VARIANTS):
        x = x0 + index * (card_w + gap)
        name = variant["name"]

        draw.rounded_rectangle(
            [x, y0, x + card_w, y0 + card_h], radius=24, fill="#1C1C1F", outline="#2B2B31", width=2
        )

        plate = 320
        plate_x, plate_y = x + (card_w - plate) // 2, y0 + 18
        paste_icon(sheet, name, plate, plate, plate_x, plate_y)

        draw.text((x + 34, y0 + 348), variant["title"], font=font(27, True), fill="#F3F3F5")
        draw.text((x + 34, y0 + 388), variant["stops"][0], font=font(16), fill="#FF9A4D")

        chip_x = x + 34
        for color in variant["chips"]:
            draw.rounded_rectangle(
                [chip_x, y0 + 420, chip_x + 22, y0 + 442], radius=6, fill=color
            )
            chip_x += 30

        draw.text((x + 34, y0 + 452), variant["note"], font=font(15), fill="#8A8A91")

        box, slot = 84, 104
        sx = x + 34
        for size in (64, 32, 16):
            draw.rounded_rectangle(
                [sx, y0 + 486, sx + box, y0 + 486 + box], radius=16, fill="#141417", outline="#2B2B31", width=2
            )
            paste_icon(sheet, name, size, box, sx, y0 + 486)
            label = f"{size}px"
            label_width = draw.textlength(label, font=font(13))
            draw.text(
                (sx + (box - label_width) / 2, y0 + 486 + box + 8), label, font=font(13), fill="#75757C"
            )
            sx += slot

    draw.text(
        (x0, y0 + card_h + 34),
        "底：#0A0A0B / #070708 / #000000  ·  Z：橙色  ·  圆角与 220px 图形占比与原图标一致",
        font=font(15),
        fill="#6E6E75",
    )

    sheet.save(PNG / "compare.png")
    print("wrote compare.png")


if __name__ == "__main__":
    derive_sizes()
    build_sheet()
