param(
    [switch]$SkipBuild,
    [switch]$NoStartWithWindows,
    [switch]$DesktopShortcut,
    [switch]$NoLaunch,
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"
$repo = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot ".."))
$source = Join-Path $repo "target\release\pipit.exe"
$workerSource = Join-Path $repo "target\release\pipit-plugin-host.exe"
$pluginPackagesDir = Join-Path $repo "artifacts\plugin-packages"
$installDirectory = Join-Path $env:LOCALAPPDATA "Programs\Pipit"

if ($Uninstall) {
    Get-Process pipit, pipit-plugin-host -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 250
    $shortcutPaths = @(
        (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Pipit.lnk"),
        (Join-Path ([Environment]::GetFolderPath("Desktop")) "Pipit.lnk"),
        (Join-Path ([Environment]::GetFolderPath("Startup")) "Pipit.lnk")
    )
    foreach ($shortcutPath in $shortcutPaths) {
        if (Test-Path -LiteralPath $shortcutPath) {
            Remove-Item -LiteralPath $shortcutPath -Force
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
    Write-Host "Pipit was uninstalled. Local settings in %LOCALAPPDATA%\\Pipit were kept."
    exit 0
}

if (-not $SkipBuild) {
    Push-Location $repo
    try {
        cargo build --release -p pipit -p pipit-plugin-host
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed"
        }
        & (Join-Path $repo "scripts\validate-first-party-plugins.ps1") -PackOnly
        if (-not $?) {
            throw "First-party plugin packaging failed"
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path -LiteralPath $source)) {
    if ($SkipBuild) {
        throw "SkipBuild requires existing release binary: $source (run without -SkipBuild or build it first)"
    }
    throw "Release binary not found: $source"
}
if (-not (Test-Path -LiteralPath $workerSource)) {
    if ($SkipBuild) {
        throw "SkipBuild requires existing worker binary: $workerSource (run without -SkipBuild or build it first)"
    }
    throw "Release worker binary not found: $workerSource"
}
$pluginPackages = @()
if (Test-Path -LiteralPath $pluginPackagesDir) {
    $pluginPackages = @(Get-ChildItem -LiteralPath $pluginPackagesDir -Filter "*.pipitpkg" -File -ErrorAction SilentlyContinue)
}
if ($pluginPackages.Count -ne 4) {
    if ($SkipBuild) {
        throw "SkipBuild requires 4 existing first-party plugin packages in $pluginPackagesDir (found $($pluginPackages.Count)); run without -SkipBuild or build them first"
    }
    throw "Expected 4 first-party plugin packages in $pluginPackagesDir, found $($pluginPackages.Count)"
}

$target = Join-Path $installDirectory "pipit.exe"
$workerTarget = Join-Path $installDirectory "pipit-plugin-host.exe"
$installPluginDir = Join-Path $installDirectory "plugin-packages"
New-Item -ItemType Directory -Force -Path $installDirectory | Out-Null
if (Test-Path -LiteralPath $installPluginDir) {
    Remove-Item -LiteralPath $installPluginDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $installPluginDir | Out-Null

Get-Process pipit, pipit-plugin-host -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 250
Copy-Item -LiteralPath $source -Destination $target -Force
Copy-Item -LiteralPath $workerSource -Destination $workerTarget -Force
foreach ($pluginPackage in $pluginPackages) {
    Copy-Item -LiteralPath $pluginPackage.FullName -Destination $installPluginDir -Force
}

$shell = New-Object -ComObject WScript.Shell
$programs = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
New-Item -ItemType Directory -Force -Path $programs | Out-Null
$startMenuShortcut = Join-Path $programs "Pipit.lnk"
$shortcut = $shell.CreateShortcut($startMenuShortcut)
$shortcut.TargetPath = $target
$shortcut.WorkingDirectory = $installDirectory
$shortcut.IconLocation = "$target,0"
$shortcut.Description = "Pipit keyboard launcher"
$shortcut.Save()

if ($DesktopShortcut) {
    $desktopShortcut = Join-Path ([Environment]::GetFolderPath("Desktop")) "Pipit.lnk"
    $shortcut = $shell.CreateShortcut($desktopShortcut)
    $shortcut.TargetPath = $target
    $shortcut.WorkingDirectory = $installDirectory
    $shortcut.IconLocation = "$target,0"
    $shortcut.Description = "Pipit keyboard launcher"
    $shortcut.Save()
}

if (-not $NoStartWithWindows) {
    $startupDirectory = [Environment]::GetFolderPath("Startup")
    New-Item -ItemType Directory -Force -Path $startupDirectory | Out-Null
    $startupShortcut = Join-Path $startupDirectory "Pipit.lnk"
    $shortcut = $shell.CreateShortcut($startupShortcut)
    $shortcut.TargetPath = $target
    $shortcut.WorkingDirectory = $installDirectory
    $shortcut.IconLocation = "$target,0"
    $shortcut.Description = "Start Pipit with Windows"
    $shortcut.Arguments = "--hidden"
    $shortcut.Save()
}

Write-Host "Installed Pipit to $target"
Write-Host "Use Alt+Space to show or hide the launcher."

if (-not $NoLaunch) {
    Start-Process -FilePath $target -WorkingDirectory $installDirectory
}
