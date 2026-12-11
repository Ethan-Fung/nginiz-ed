"""Generate the three icon candidates: deep-black background, orange "Z".

The "Z" geometry is taken verbatim from assets/images/zed_logo.svg so the
logomark is unchanged; only the palette differs. Run from the repo root:

    python logo-design/generate_logos.py
"""

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "assets" / "images" / "zed_logo.svg"
OUT_DIR = Path(__file__).resolve().parent / "svg"

# Icon canvas matches crates/zed/resources/app-icon.png: a 418x420 rounded
# square at (47, 50) with the 96-unit logomark scaled to 220px at (146, 145.5).
GLYPH_SCALE = 220 / 96
GLYPH_X = 146.0
GLYPH_Y = 145.5

HEADER = """<svg width="512" height="512" viewBox="0 0 512 512" fill="none" xmlns="http://www.w3.org/2000/svg">
"""

BODY_OPEN = """  <defs>
    <rect id="tile" x="47" y="50" width="418" height="420" rx="94"/>
    <clipPath id="tile-clip"><use href="#tile"/></clipPath>
"""

GLYPH_OPEN = """  <g transform="translate({x} {y}) scale({scale})">"""

GLYPH_PATH = """    <path d="{d}" {fill}/>"""


def read_glyph_path() -> str:
    text = SOURCE.read_text(encoding="utf-8")
    match = re.search(r'\sd="([^"]+)"', text)
    if match is None:
        raise SystemExit(f"no path data found in {SOURCE}")
    return match.group(1)


def glyph_attributes(d: str, fill: str) -> str:
    return GLYPH_PATH.format(d=d, fill=f'fill="{fill}"')


def variant_a(d: str) -> str:
    """Ember: flat single-tone orange on an almost-black tile."""
    return (
        HEADER
        + BODY_OPEN
        + """    <linearGradient id="tile-fill" x1="0.5" y1="0" x2="0.5" y2="1">
      <stop offset="0" stop-color="#101012"/>
      <stop offset="0.55" stop-color="#0A0A0B"/>
      <stop offset="1" stop-color="#08080A"/>
    </linearGradient>
  </defs>
  <use href="#tile" fill="url(#tile-fill)"/>
  <g clip-path="url(#tile-clip)">
    <use href="#tile" fill="none" stroke="#FFFFFF" stroke-opacity="0.07" stroke-width="2"/>
  </g>
"""
        + GLYPH_OPEN.format(x=GLYPH_X, y=GLYPH_Y, scale=GLYPH_SCALE)
        + "\n"
        + glyph_attributes(d, "#FF6B1A")
        + "\n  </g>\n</svg>\n"
    )


def variant_b(d: str) -> str:
    """Sunset: amber-to-ember gradient with a warm halo behind the mark."""
    return (
        HEADER
        + BODY_OPEN
        + """    <radialGradient id="halo" cx="0.5" cy="0.48" r="0.62">
      <stop offset="0" stop-color="#FF8A1F" stop-opacity="0.20"/>
      <stop offset="0.55" stop-color="#FF6B1A" stop-opacity="0.07"/>
      <stop offset="1" stop-color="#FF6B1A" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="mark" x1="0.12" y1="0.05" x2="0.88" y2="0.95">
      <stop offset="0" stop-color="#FFD166"/>
      <stop offset="0.45" stop-color="#FF8A1F"/>
      <stop offset="1" stop-color="#EE4A0C"/>
    </linearGradient>
  </defs>
  <use href="#tile" fill="#070708"/>
  <g clip-path="url(#tile-clip)">
    <rect x="47" y="50" width="418" height="420" fill="url(#halo)"/>
    <use href="#tile" fill="none" stroke="#FFA64D" stroke-opacity="0.16" stroke-width="2"/>
  </g>
"""
        + GLYPH_OPEN.format(x=GLYPH_X, y=GLYPH_Y, scale=GLYPH_SCALE)
        + "\n"
        + glyph_attributes(d, "url(#mark)")
        + "\n  </g>\n</svg>\n"
    )


def variant_b_small(d: str) -> str:
    """Sunset, tuned for 16-64px: no halo and a brighter gradient so the Z holds up."""
    return (
        HEADER
        + BODY_OPEN
        + """    <linearGradient id="mark" x1="0.12" y1="0.05" x2="0.88" y2="0.95">
      <stop offset="0" stop-color="#FFC24D"/>
      <stop offset="0.4" stop-color="#FF9631"/>
      <stop offset="1" stop-color="#FF6A14"/>
    </linearGradient>
  </defs>
  <use href="#tile" fill="#070708"/>
  <g clip-path="url(#tile-clip)">
    <use href="#tile" fill="none" stroke="#FFA64D" stroke-opacity="0.16" stroke-width="2"/>
  </g>
"""
        + GLYPH_OPEN.format(x=GLYPH_X, y=GLYPH_Y, scale=GLYPH_SCALE)
        + "\n"
        + glyph_attributes(d, "url(#mark)")
        + "\n  </g>\n</svg>\n"
    )


# Windows draws taskbar icons edge to edge: the upstream .ico frames cover the
# whole canvas, so the .ico masters use a full-bleed tile instead of the padded
# macOS grid (47, 50, 418x420) that app-icon.png keeps.
WINDOWS_BODY_OPEN = """  <defs>
    <rect id="tile" x="0" y="0" width="512" height="512" rx="115"/>
    <clipPath id="tile-clip"><use href="#tile"/></clipPath>
"""

WINDOWS_GLYPH_SCALE = 220 * (512 / 418) / 96
WINDOWS_GLYPH_X = (512 - 220 * (512 / 418)) / 2


def variant_b_windows(d: str) -> str:
    """Sunset on a full-bleed tile, used for the 128/256px .ico frames."""
    return (
        HEADER
        + WINDOWS_BODY_OPEN
        + """    <radialGradient id="halo" cx="0.5" cy="0.48" r="0.62">
      <stop offset="0" stop-color="#FF8A1F" stop-opacity="0.20"/>
      <stop offset="0.55" stop-color="#FF6B1A" stop-opacity="0.07"/>
      <stop offset="1" stop-color="#FF6B1A" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="mark" x1="0.12" y1="0.05" x2="0.88" y2="0.95">
      <stop offset="0" stop-color="#FFD166"/>
      <stop offset="0.45" stop-color="#FF8A1F"/>
      <stop offset="1" stop-color="#EE4A0C"/>
    </linearGradient>
  </defs>
  <use href="#tile" fill="#070708"/>
  <g clip-path="url(#tile-clip)">
    <rect x="0" y="0" width="512" height="512" fill="url(#halo)"/>
    <use href="#tile" fill="none" stroke="#FFA64D" stroke-opacity="0.16" stroke-width="2.5"/>
  </g>
"""
        + GLYPH_OPEN.format(x=WINDOWS_GLYPH_X, y=WINDOWS_GLYPH_X, scale=WINDOWS_GLYPH_SCALE)
        + "\n"
        + glyph_attributes(d, "url(#mark)")
        + "\n  </g>\n</svg>\n"
    )


def variant_b_windows_small(d: str) -> str:
    """Sunset on a full-bleed tile, tuned for the 16-64px .ico frames."""
    return (
        HEADER
        + WINDOWS_BODY_OPEN
        + """    <linearGradient id="mark" x1="0.12" y1="0.05" x2="0.88" y2="0.95">
      <stop offset="0" stop-color="#FFC24D"/>
      <stop offset="0.4" stop-color="#FF9631"/>
      <stop offset="1" stop-color="#FF6A14"/>
    </linearGradient>
  </defs>
  <use href="#tile" fill="#070708"/>
  <g clip-path="url(#tile-clip)">
    <use href="#tile" fill="none" stroke="#FFA64D" stroke-opacity="0.16" stroke-width="2.5"/>
  </g>
"""
        + GLYPH_OPEN.format(x=WINDOWS_GLYPH_X, y=WINDOWS_GLYPH_X, scale=WINDOWS_GLYPH_SCALE)
        + "\n"
        + glyph_attributes(d, "url(#mark)")
        + "\n  </g>\n</svg>\n"
    )


def variant_c(d: str) -> str:
    """Molten: pure black tile, rim light, hot highlight and a soft glow."""
    return (
        HEADER
        + BODY_OPEN
        + """    <linearGradient id="mark-c" x1="0.5" y1="0" x2="0.5" y2="1">
      <stop offset="0" stop-color="#FFCE8A"/>
      <stop offset="0.4" stop-color="#FF7A18"/>
      <stop offset="1" stop-color="#9E2A03"/>
    </linearGradient>
    <linearGradient id="sheen" x1="0.1" y1="0" x2="0.9" y2="1">
      <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.18"/>
      <stop offset="0.4" stop-color="#FFFFFF" stop-opacity="0"/>
    </linearGradient>
    <linearGradient id="rim" x1="0" y1="0" x2="0.85" y2="1">
      <stop offset="0" stop-color="#FF7A18" stop-opacity="0.85"/>
      <stop offset="0.55" stop-color="#FF7A18" stop-opacity="0.22"/>
      <stop offset="1" stop-color="#FF7A18" stop-opacity="0"/>
    </linearGradient>
    <filter id="glow" x="-30%" y="-30%" width="160%" height="160%">
      <feGaussianBlur stdDeviation="4.5"/>
    </filter>
    <mask id="mark-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="512" height="512">
      <path d="{d}" fill="#FFFFFF"/>
    </mask>
  </defs>
  <use href="#tile" fill="#000000"/>
  <g clip-path="url(#tile-clip)">
    {glow}
    <use href="#tile" fill="none" stroke="url(#rim)" stroke-width="2.5"/>
  </g>
"""
        + GLYPH_OPEN.format(x=GLYPH_X, y=GLYPH_Y, scale=GLYPH_SCALE)
        + "\n"
        + glyph_attributes(d, "url(#mark-c)")
        + "\n  </g>\n"
        + """  <g mask="url(#mark-mask)">
    <rect x="146" y="145.5" width="220" height="220" fill="url(#sheen)"/>
  </g>
</svg>
"""
    ).replace(
        "{d}", d
    ).replace(
        "{glow}",
        '    <g filter="url(#glow)" opacity="0.38">'
        '<path d="'
        + d
        + '" fill="#FF6A00" transform="translate(146 145.5) scale(2.291667)"/>'
        "</g>",
    )


def main() -> None:
    d = read_glyph_path()
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    variants = {
        "logo-a-ember": variant_a,
        "logo-b-sunset": variant_b,
        "logo-b-sunset-small": variant_b_small,
        "logo-b-sunset-windows": variant_b_windows,
        "logo-b-sunset-windows-small": variant_b_windows_small,
        "logo-c-molten": variant_c,
    }
    for name, build in variants.items():
        path = OUT_DIR / f"{name}.svg"
        path.write_text(build(d), encoding="utf-8")
        print(f"wrote {path.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
