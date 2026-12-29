param(
    [Parameter(Mandatory = $true)]
    [string]$Tag,
    [string]$IsccPath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($Tag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
    throw "Invalid release tag: $Tag (expected vMAJOR.MINOR.PATCH)"
}

$repo = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot ".."))
$packageDir = Join-Path $repo "dist\Pipit-$Tag-windows-x64"
if (-not (Test-Path -LiteralPath $packageDir -PathType Container)) {
    throw "Missing staged package directory: $packageDir (stage dist\Pipit-$Tag-windows-x64 first)"
}

$requiredFiles = @(
    "pipit.exe",
    "pipit-plugin-host.exe",
    "README.md",
    "THIRD_PARTY_NOTICES.md",
    "plugin-sdk-guide.md",
    "plugin-package-spec.md",
    "plugin-packages\com.pipit.agent-sessions.pipitpkg",
    "plugin-packages\com.pipit.developer-tools.pipitpkg",
    "plugin-packages\com.pipit.ide-projects.pipitpkg",
    "plugin-packages\com.pipit.system-tools.pipitpkg",
    "plugin-packages\com.pipit.web-search.pipitpkg",
    "plugin-packages\com.pipit.translate.pipitpkg"
)
foreach ($relative in $requiredFiles) {
    $path = Join-Path $packageDir $relative
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Staged package is missing $relative`: $path"
    }
}
$licensesDir = Join-Path $packageDir "LICENSES"
if (-not (Test-Path -LiteralPath $licensesDir -PathType Container)) {
    throw "Staged package is missing LICENSES directory: $licensesDir"
}
$packages = @(Get-ChildItem -LiteralPath (Join-Path $packageDir "plugin-packages") -Filter "*.pipitpkg" -File)
if ($packages.Count -ne 6) {
    throw "Staged package must contain exactly 6 first-party plugin packages (found $($packages.Count)) in $packageDir\plugin-packages"
}

$script = Join-Path $repo "installer\pipit.iss"
if (-not (Test-Path -LiteralPath $script -PathType Leaf)) {
    throw "Missing installer script: $script"
}

$candidates = @()
if ($IsccPath) {
    $candidates += $IsccPath
} else {
    if (${env:ProgramFiles(x86)}) { $candidates += (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe") }
    if ($env:ProgramFiles) { $candidates += (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe") }
    if ($env:LOCALAPPDATA) { $candidates += (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe") }
    $onPath = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($onPath) { $candidates += $onPath.Source }
}
$iscc = $null
foreach ($candidate in $candidates) {
    if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
        $iscc = $candidate
        break
    }
}
if (-not $iscc) {
    $searched = if ($candidates.Count -gt 0) { $candidates -join "; " } else { "(none)" }
    throw "ISCC.exe not found (searched: $searched). Install Inno Setup 6.7.4 or pass -IsccPath."
}

$output = Join-Path $repo "dist\Pipit-$Tag-windows-x64-Setup.exe"
if (Test-Path -LiteralPath $output) {
    Remove-Item -LiteralPath $output -Force
}

& $iscc "/DTag=$Tag" $script
if ($LASTEXITCODE -ne 0) {
    throw "ISCC failed with exit code $LASTEXITCODE"
}
if (-not (Test-Path -LiteralPath $output -PathType Leaf)) {
    throw "ISCC did not produce $output"
}

$info = Get-Item -LiteralPath $output
$hash = (Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "Built $($info.FullName) ($($info.Length) bytes, SHA256 $hash)"
