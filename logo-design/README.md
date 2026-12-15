# Icon design source

The shipped app icons are generated from `svg/` so the palette can be changed
without digging through twelve binary files.

- `svg/logo-b-sunset.svg` — the icon used for every release channel (deep black
  tile, orange `Z`, warm halo).
- `svg/logo-b-sunset-small.svg` — same mark tuned for the 16/32/64px `.ico`
  frames: no halo and a brighter gradient so the `Z` survives the downscale.
- `svg/logo-b-sunset-windows*.svg` — the same two palettes on a full-bleed tile.
  Windows draws `.ico` frames edge to edge, so the `.ico` masters skip the
  padding that `app-icon.png` keeps for the macOS grid; without this the icon
  renders smaller than every other app in the taskbar.
- `svg/logo-a-ember.svg`, `svg/logo-c-molten.svg` — the two alternative
  palettes that were considered.

The `Z` geometry is copied verbatim from `assets/images/zed_logo.svg`, so only
colours differ from the upstream mark.

## Regenerating

Requirements on Windows:

- PowerShell 5.1 or PowerShell 7.
- Chrome (or a Chromium-compatible browser with `--headless=new`) used as the
  SVG rasteriser.
- Python 3 with Pillow for rendering and `downscale.py`; `apply_icon.py` and
  `verify_icons.py` also require numpy.

`render.ps1` resolves Chrome and Python from `CHROME_PATH` / `PYTHON_BIN`,
from the `-Chrome` / `-Python` parameters, from `PATH`, and finally from the
standard Chrome installation directories. It validates both programs and
Pillow before rendering, renders each SVG into a temporary 1024x1024 PNG,
replaces the published preview only after validation, and returns a non-zero
exit code when Chrome, Pillow, or `downscale.py` fails. The script uses its own
location, so it can be invoked from any working directory.

```
python logo-design/generate_logos.py          # writes logo-design/svg/*.svg
powershell -File logo-design/render.ps1       # rasterises to logo-design/png/
python logo-design/apply_icon.py              # writes crates/zed/resources/app-icon*.png + .ico
python logo-design/verify_icons.py            # asserts sizes, framing and colour
```

Override the auto-detected tools when they are installed elsewhere:

```powershell
$env:CHROME_PATH = "D:\Apps\Chrome\Application\chrome.exe"
$env:PYTHON_BIN = "D:\Envs\icons\Scripts\python.exe"
powershell -ExecutionPolicy Bypass -File logo-design/render.ps1

# Or pass them explicitly:
powershell -ExecutionPolicy Bypass -File logo-design/render.ps1 `
  -Chrome "D:\Apps\Chrome\Application\chrome.exe" `
  -Python "D:\Envs\icons\Scripts\python.exe"
```

`apply_icon.py` writes all four channels, so dev, preview and nightly share the
same artwork. `png/` holds derived previews only and is not tracked.
