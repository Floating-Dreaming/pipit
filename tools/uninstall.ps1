param(
    [switch]$RemoveData,
    [switch]$Force
)

$ErrorActionPreference = "Stop"

if (-not $Force) {
    $answer = Read-Host "Uninstall Pipit and its shortcuts? [y/N]"
    if ($answer -notin @("y", "Y", "yes", "YES")) {
        Write-Host "Cancelled."
        exit 0
    }
}

Get-Process pipit -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 250

$installDirectory = Join-Path $env:LOCALAPPDATA "Programs\Pipit"
$startMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Pipit.lnk"
$desktopShortcut = Join-Path ([Environment]::GetFolderPath("Desktop")) "Pipit.lnk"
$startupShortcut = Join-Path ([Environment]::GetFolderPath("Startup")) "Pipit.lnk"

foreach ($path in @($startMenuShortcut, $desktopShortcut, $startupShortcut)) {
    if (Test-Path -LiteralPath $path) {
        Remove-Item -LiteralPath $path -Force
    }
}

if (Test-Path -LiteralPath $installDirectory) {
    $resolvedInstall = [System.IO.Path]::GetFullPath($installDirectory)
    $allowedRoot = [System.IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA "Programs"))
    if (-not $resolvedInstall.StartsWith($allowedRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to remove unexpected path: $resolvedInstall"
    }
    Remove-Item -LiteralPath $resolvedInstall -Recurse -Force
}

if ($RemoveData) {
    $dataDirectory = Join-Path $env:LOCALAPPDATA "Pipit"
    if (Test-Path -LiteralPath $dataDirectory) {
        $resolvedData = [System.IO.Path]::GetFullPath($dataDirectory)
        $localRoot = [System.IO.Path]::GetFullPath($env:LOCALAPPDATA)
        if (-not $resolvedData.StartsWith($localRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw "Refusing to remove unexpected path: $resolvedData"
        }
        Remove-Item -LiteralPath $resolvedData -Recurse -Force
    }
}

Write-Host "Pipit was uninstalled."
