# Render the logo candidates to PNG at 1024px, then derive the smaller sizes.
$ErrorActionPreference = "Continue"
$root = (Get-Location).Path
$chrome = "C:\Program Files\Google\Chrome\Application\chrome.exe"
$py = "C:\Users\Ethan_Fung\.dsh\dsh-runtimes\dsh-primary-runtime\dependencies\python\python.exe"

New-Item -ItemType Directory -Force -Path "$root\logo-design\png", "$root\logo-design\.chrome" | Out-Null

$page = @'
<!doctype html><html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;background:transparent;overflow:hidden}
img{display:block;width:512px;height:512px}
</style></head><body><img src="__SVG__" width="512" height="512" alt=""></body></html>
'@

foreach ($svg in Get-ChildItem "$root\logo-design\svg\*.svg") {
    $name = $svg.BaseName
    $htmlPath = "$root\logo-design\svg\_render-$name.html"
    $page.Replace("__SVG__", "$name.svg") | Set-Content -Path $htmlPath -Encoding utf8
    $url = "file:///" + $htmlPath.Replace("\", "/")
    $out = "$root\logo-design\png\$name@1024.png"
    & $chrome --headless=new --disable-gpu --no-first-run --hide-scrollbars `
        --user-data-dir="$root\logo-design\.chrome" --allow-file-access-from-files `
        --default-background-color=00000000 --force-device-scale-factor=2 `
        --window-size=512,512 --screenshot="$out" $url 2>&1 | Out-Null
    if (-not (Test-Path $out)) { throw "render failed: $name" }
    Write-Host "rendered $name"
}

& $py "$root\logo-design\downscale.py"
