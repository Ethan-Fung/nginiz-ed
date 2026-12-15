# Render the logo candidates to PNG at 1024px, then derive the smaller sizes.
[CmdletBinding()]
param(
    [string]$Chrome = $env:CHROME_PATH,
    [string]$Python = $env:PYTHON_BIN
)

$ErrorActionPreference = "Stop"

function Resolve-Executable {
    param(
        [string]$Requested,
        [string]$EnvironmentName,
        [string[]]$DefaultCommands,
        [string[]]$KnownPaths
    )

    $candidate = $Requested
    if ([string]::IsNullOrWhiteSpace($candidate)) {
        $candidate = [Environment]::GetEnvironmentVariable($EnvironmentName)
    }
    if (-not [string]::IsNullOrWhiteSpace($candidate)) {
        $candidate = $candidate.Trim().Trim('"')
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
        $command = Get-Command $candidate -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($null -ne $command) {
            return $command.Source
        }
        throw "Executable not found: $candidate (override it with -Chrome/-Python or environment variable $EnvironmentName)"
    }
    foreach ($name in $DefaultCommands) {
        $command = Get-Command $name -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($null -ne $command) {
            return $command.Source
        }
    }
    foreach ($path in $KnownPaths) {
        if (-not [string]::IsNullOrWhiteSpace($path) -and (Test-Path -LiteralPath $path -PathType Leaf)) {
            return $path
        }
    }
    throw "Required program was not found in PATH or the common installation directories; pass it explicitly or set $EnvironmentName"
}

function Get-PngDimensions {
    param([string]$Path)

    $stream = [System.IO.File]::OpenRead($Path)
    try {
        if ($stream.Length -lt 24) { return $null }
        $header = New-Object byte[] 24
        $bytesRead = $stream.Read($header, 0, $header.Length)
        if ($bytesRead -ne $header.Length) { return $null }
    } finally {
        $stream.Dispose()
    }
    $signature = -join ($header[0..7] | ForEach-Object { $_.ToString("X2") })
    if ($signature -ne "89504E470D0A1A0A") { return $null }
    if ([System.Text.Encoding]::ASCII.GetString($header, 12, 4) -ne "IHDR") { return $null }
    $width = ([int]$header[16] -shl 24) -bor ([int]$header[17] -shl 16) -bor ([int]$header[18] -shl 8) -bor [int]$header[19]
    $height = ([int]$header[20] -shl 24) -bor ([int]$header[21] -shl 16) -bor ([int]$header[22] -shl 8) -bor [int]$header[23]
    [pscustomobject]@{ Width = $width; Height = $height }
}

function Invoke-NativeCapture {
    param(
        [string]$FilePath,
        [string[]]$Arguments
    )

    $previousErrorActionPreference = $ErrorActionPreference
    # Windows PowerShell 5.1 turns redirected native stderr into terminating
    # errors when ErrorActionPreference is Stop, even for a successful process.
    $ErrorActionPreference = "Continue"
    try {
        $output = & $FilePath @Arguments 2>&1
        $exitCode = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previousErrorActionPreference
    }
    [pscustomobject]@{ ExitCode = $exitCode; Output = @($output) }
}

$logoDirectory = $PSScriptRoot
$svgDirectory = Join-Path $logoDirectory "svg"
$pngDirectory = Join-Path $logoDirectory "png"
$chromeDirectory = Join-Path $logoDirectory ".chrome"
$downscaleScript = Join-Path $logoDirectory "downscale.py"

if (-not (Test-Path -LiteralPath $svgDirectory -PathType Container)) {
    throw "SVG directory not found: $svgDirectory"
}
if (-not (Test-Path -LiteralPath $downscaleScript -PathType Leaf)) {
    throw "Downscale script not found: $downscaleScript"
}

$chrome = Resolve-Executable -Requested $Chrome -EnvironmentName "CHROME_PATH" `
    -DefaultCommands @("chrome", "chrome.exe", "google-chrome", "chromium") `
    -KnownPaths @(
        (Join-Path $env:ProgramFiles "Google\Chrome\Application\chrome.exe"),
        (Join-Path ${env:ProgramFiles(x86)} "Google\Chrome\Application\chrome.exe"),
        (Join-Path $env:LOCALAPPDATA "Google\Chrome\Application\chrome.exe")
    )
$python = Resolve-Executable -Requested $Python -EnvironmentName "PYTHON_BIN" `
    -DefaultCommands @("python", "python3", "py") `
    -KnownPaths @()

$pythonCheck = Invoke-NativeCapture -FilePath $python -Arguments @("-c", "import PIL")
if ($pythonCheck.ExitCode -ne 0) {
    $detail = ($pythonCheck.Output | Out-String).Trim()
    throw "Python could not import Pillow (exit code $($pythonCheck.ExitCode)): $python`n$detail"
}

New-Item -ItemType Directory -Force -Path $pngDirectory, $chromeDirectory | Out-Null
$runDirectory = Join-Path $chromeDirectory ("render-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $runDirectory | Out-Null

$page = @'
<!doctype html><html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;background:transparent;overflow:hidden}
img{display:block;width:512px;height:512px}
</style></head><body><img src="__SVG__" width="512" height="512" alt=""></body></html>
'@

try {
    foreach ($svg in Get-ChildItem -LiteralPath $svgDirectory -Filter "*.svg" -File) {
        $name = $svg.BaseName
        $svgUri = (New-Object System.Uri($svg.FullName)).AbsoluteUri
        $htmlPath = Join-Path $runDirectory "$name.html"
        $page.Replace("__SVG__", [System.Net.WebUtility]::HtmlEncode($svgUri)) |
            Set-Content -LiteralPath $htmlPath -Encoding utf8
        $htmlUri = (New-Object System.Uri($htmlPath)).AbsoluteUri
        $temporaryOutput = Join-Path $runDirectory "$name@1024.png"
        $profileDirectory = Join-Path $runDirectory "profile-$name"
        $outputPath = Join-Path $pngDirectory "$name@1024.png"

        $chromeArguments = @(
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--hide-scrollbars",
            "--user-data-dir=$profileDirectory",
            "--allow-file-access-from-files",
            "--default-background-color=00000000",
            "--force-device-scale-factor=2",
            "--window-size=512,512",
            "--screenshot=$temporaryOutput",
            $htmlUri
        )
        $chromeResult = Invoke-NativeCapture -FilePath $chrome -Arguments $chromeArguments
        if ($chromeResult.ExitCode -ne 0) {
            $detail = ($chromeResult.Output | Out-String).Trim()
            throw "Chrome failed to render $name (exit code $($chromeResult.ExitCode))`n$detail"
        }
        if (-not (Test-Path -LiteralPath $temporaryOutput -PathType Leaf)) {
            throw "Chrome did not produce an output file for $name"
        }
        $dimensions = Get-PngDimensions -Path $temporaryOutput
        if ($null -eq $dimensions -or $dimensions.Width -ne 1024 -or $dimensions.Height -ne 1024) {
            $actual = if ($null -eq $dimensions) { "not a valid PNG" } else { "$($dimensions.Width)x$($dimensions.Height)" }
            throw "Chrome output for $name is not 1024x1024: $actual"
        }
        Move-Item -LiteralPath $temporaryOutput -Destination $outputPath -Force
        Write-Host "rendered $name"
    }
} finally {
    Remove-Item -LiteralPath $runDirectory -Recurse -Force -ErrorAction SilentlyContinue
}

$downscaleResult = Invoke-NativeCapture -FilePath $python -Arguments @($downscaleScript)
if ($downscaleResult.ExitCode -ne 0) {
    $detail = ($downscaleResult.Output | Out-String).Trim()
    [Console]::Error.WriteLine("downscale.py failed (exit code $($downscaleResult.ExitCode))`n$detail")
    exit $downscaleResult.ExitCode
}
if ($downscaleResult.Output.Count -gt 0) {
    $downscaleResult.Output | ForEach-Object { Write-Host $_ }
}
