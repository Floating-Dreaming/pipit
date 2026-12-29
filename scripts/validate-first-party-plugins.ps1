param(
    [string]$OutputDirectory = "artifacts\plugin-packages",
    [switch]$KeepTemporary,
    [switch]$PackOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$root = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot ".."))
$output = [System.IO.Path]::GetFullPath((Join-Path $root $OutputDirectory))
$stageRoot = Join-Path $output "_stage"
New-Item -ItemType Directory -Force -Path $output, $stageRoot | Out-Null

$packages = @(
    @{
        Crate = "pipit-plugin-agent-sessions"
        Id = "com.pipit.agent-sessions"
        Source = "plugins\first-party\agent-sessions"
        Binary = "pipit-plugin-agent-sessions.exe"
    },
    @{
        Crate = "pipit-plugin-developer-tools"
        Id = "com.pipit.developer-tools"
        Source = "plugins\first-party\developer-tools"
        Binary = "pipit-plugin-developer-tools.exe"
    },
    @{
        Crate = "pipit-plugin-ide-projects"
        Id = "com.pipit.ide-projects"
        Source = "plugins\first-party\ide-projects"
        Binary = "pipit-plugin-ide-projects.exe"
    },
    @{
        Crate = "pipit-plugin-system-tools"
        Id = "com.pipit.system-tools"
        Source = "plugins\first-party\system-tools"
        Binary = "pipit-plugin-system-tools.exe"
    },
    @{
        Crate = "pipit-plugin-web-search"
        Id = "com.pipit.web-search"
        Source = "plugins\first-party\web-search"
        Binary = "pipit-plugin-web-search.exe"
    },
    @{
        Crate = "pipit-plugin-translate"
        Id = "com.pipit.translate"
        Source = "plugins\first-party\translate"
        Binary = "pipit-plugin-translate.exe"
    }
)

function ConvertTo-CommandLineArgument {
    param([string]$Value)
    if ($Value.Length -eq 0) {
        return '""'
    }
    if ($Value -notmatch '[\s"]') {
        return $Value
    }
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

function Invoke-Native {
    param(
        [string]$Program,
        [string[]]$Arguments
    )
    $stdoutFile = [System.IO.Path]::GetTempFileName()
    $stderrFile = [System.IO.Path]::GetTempFileName()
    try {
        $commandLine = ($Arguments | ForEach-Object { ConvertTo-CommandLineArgument $_ }) -join " "
        $process = Start-Process -FilePath $Program -ArgumentList $commandLine -NoNewWindow -Wait -PassThru `
            -RedirectStandardOutput $stdoutFile -RedirectStandardError $stderrFile
        return [pscustomobject]@{
            ExitCode = $process.ExitCode
            StdOut = [System.IO.File]::ReadAllText($stdoutFile)
            StdErr = [System.IO.File]::ReadAllText($stderrFile)
        }
    } finally {
        Remove-Item -LiteralPath $stdoutFile, $stderrFile -Force -ErrorAction SilentlyContinue
    }
}

function Invoke-Checked {
    param(
        [string]$Program,
        [string[]]$Arguments
    )
    $captured = Invoke-Native $Program $Arguments
    if ($captured.StdOut) {
        Write-Host $captured.StdOut.TrimEnd()
    }
    if ($captured.StdErr) {
        Write-Host $captured.StdErr.TrimEnd()
    }
    if ($captured.ExitCode -ne 0) {
        throw "Command failed ($($captured.ExitCode)): $Program $($Arguments -join ' ')"
    }
}

function Invoke-Smoke {
    param(
        [string]$Pipit,
        [string]$PluginId,
        [string]$Scope,
        [string]$Query,
        [int]$Limit = 10,
        [string]$ExpectedPattern
    )
    $arguments = @("plugin", "smoke", $PluginId, $Scope)
    if ($Query) {
        $arguments += @("--query", $Query)
    }
    $arguments += @("--limit", $Limit.ToString())
    $captured = Invoke-Native $Pipit $arguments
    if ($captured.ExitCode -ne 0) {
        throw "Smoke query failed for ${PluginId}/${Scope}: $($captured.StdOut) $($captured.StdErr)"
    }
    $text = $captured.StdOut.Trim()
    if ($ExpectedPattern -and $text -notmatch $ExpectedPattern) {
        throw "Smoke assertion failed for $PluginId/$Scope (missing $ExpectedPattern): $text"
    }
    return $text
}

function Write-Utf8NoBom {
    param(
        [string]$Path,
        [string[]]$Lines
    )
    $content = ($Lines -join [Environment]::NewLine) + [Environment]::NewLine
    [System.IO.File]::WriteAllText($Path, $content, [System.Text.UTF8Encoding]::new($false))
}

Push-Location $root
try {
    $hostLine = & rustc -vV | Where-Object { $_ -match '^host:\s*' } | Select-Object -First 1
    $hostTriple = if ($hostLine) { ($hostLine -replace '^host:\s*', '').Trim() } else { '' }
    if (-not $hostTriple) {
        throw "Unable to determine the active Rust host target"
    }
    foreach ($package in $packages) {
        Invoke-Checked "cargo" @("build", "--release", "-p", $package.Crate)
        $stage = Join-Path $stageRoot $package.Id
        New-Item -ItemType Directory -Force -Path $stage | Out-Null
        Copy-Item (Join-Path $root "$($package.Source)\manifest.pipit") (Join-Path $stage "manifest.pipit") -Force
        $nativeStage = Join-Path $stage "native\$hostTriple"
        New-Item -ItemType Directory -Force -Path $nativeStage | Out-Null
        Copy-Item (Join-Path $root "target\release\$($package.Binary)") (Join-Path $nativeStage "plugin.exe") -Force
    }

    Invoke-Checked "cargo" @("build", "-p", "pipit")
    $pipit = Join-Path $root "target\debug\pipit.exe"
    foreach ($package in $packages) {
        $stage = Join-Path $stageRoot $package.Id
        $archive = Join-Path $output "$($package.Id).pipitpkg"
        Invoke-Checked $pipit @("plugin", "pack", $stage, "--out", $archive)
        Invoke-Checked $pipit @("plugin", "validate", $archive)
    }

    if ($PackOnly) {
        Write-Output "PACKED $($packages.Count) first-party plugin packages into $output"
        return
    }

    $temporary = Join-Path ([System.IO.Path]::GetTempPath()) "pipit-plugin-validation-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Force -Path $temporary | Out-Null
    $oldLocal = $env:LOCALAPPDATA
    $oldProfile = $env:USERPROFILE
    $oldHome = $env:HOME
    try {
        $env:LOCALAPPDATA = Join-Path $temporary "localappdata"
        $env:USERPROFILE = Join-Path $temporary "home"
        $env:HOME = $env:USERPROFILE
        New-Item -ItemType Directory -Force -Path $env:LOCALAPPDATA, $env:USERPROFILE | Out-Null

        $codexDirectory = Join-Path $env:USERPROFILE ".codex\sessions\2026\12\20"
        $claudeDirectory = Join-Path $env:USERPROFILE ".claude\projects\demo"
        $opencodeDirectory = Join-Path $env:USERPROFILE ".local\share\opencode\storage\session\demo"
        $vscodeStorageDirectory = Join-Path $env:USERPROFILE "AppData\Roaming\Code\User\globalStorage"
        $vscodeProjectDirectory = Join-Path $env:USERPROFILE "projects\vscode-project"
        $ideaOptionsDirectory = Join-Path $env:USERPROFILE "AppData\Roaming\JetBrains\IntelliJIdea2025.3\options"
        $ideaProjectDirectory = Join-Path $env:USERPROFILE "IdeaProjects\fixture-idea"
        New-Item -ItemType Directory -Force -Path $codexDirectory, $claudeDirectory, $opencodeDirectory, $vscodeStorageDirectory, $vscodeProjectDirectory, $ideaOptionsDirectory, $ideaProjectDirectory | Out-Null
        $vscodeProjectUri = [System.Uri]::new($vscodeProjectDirectory).AbsoluteUri
        $longCodexTitle = "修复插件协议" * 40
        Write-Utf8NoBom (Join-Path $codexDirectory "fixture.jsonl") @(
            '{"type":"session_meta","payload":{"id":"fixture-codex","cwd":"D:\\fixture\\codex"}}',
            '{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>ignored</environment_context>"}]}}',
            ('{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":' + (ConvertTo-Json $longCodexTitle -Compress) + '}]}}')
        )
        Write-Utf8NoBom (Join-Path $env:USERPROFILE ".codex\session_index.jsonl") @(
            ('{"id":"fixture-codex","thread_name":' + (ConvertTo-Json $longCodexTitle -Compress) + ',"updated_at":"2026-12-20T10:00:00Z"}'),
            '{"id":"fixture-large-codex","thread_name":"Large session remains searchable","updated_at":"2026-12-20T11:00:00Z"}'
        )
        $largeCodexPath = Join-Path $codexDirectory "large.jsonl"
        $largeCodexLines = @(
            '{"type":"session_meta","payload":{"id":"fixture-large-codex","cwd":"D:\\fixture\\large"}}',
            '{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Large session remains searchable"}]}}'
        )
        $largeCodexBytes = [System.Text.UTF8Encoding]::new($false).GetBytes(($largeCodexLines -join "`n") + "`n")
        $stream = [System.IO.File]::Open($largeCodexPath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write)
        try {
            $stream.Write($largeCodexBytes, 0, $largeCodexBytes.Length)
            $stream.SetLength(34MB)
        } finally {
            $stream.Dispose()
        }
        Write-Utf8NoBom (Join-Path $claudeDirectory "fixture.jsonl") @(
            '{"sessionId":"fixture-claude","cwd":"D:\\fixture\\claude","summary":"Refactor scope registry"}',
            '{"message":{"role":"user","content":"Fallback title"}}'
        )
        Write-Utf8NoBom (Join-Path $opencodeDirectory "fixture.json") @(
            '{"id":"fixture-opencode","title":"Inspect native workers","directory":"D:\\fixture\\opencode","time":{"updated":1797780000000}}'
        )
        Write-Utf8NoBom (Join-Path $vscodeStorageDirectory "storage.json") @(
            ('{"windowsState":{"lastActiveWindow":{"folder":"' + $vscodeProjectUri + '"},"openedWindows":[]},"profileAssociations":{"workspaces":{"' + $vscodeProjectUri + '":{}}}}')
        )
        Write-Utf8NoBom (Join-Path $ideaOptionsDirectory "recentProjects.xml") @(
            '<application><component name="RecentProjectsManager"><option name="recentPaths"><list><option value="$USER_HOME$/IdeaProjects/fixture-idea" /></list></option></component></application>'
        )

        foreach ($package in $packages) {
            $archive = Join-Path $output "$($package.Id).pipitpkg"
            Invoke-Checked $pipit @("plugin", "validate", $archive)
            Invoke-Checked $pipit @("plugin", "install", $archive)
        }

        $bareList = Invoke-Native $pipit @("plugin", "list")
        if ($bareList.ExitCode -ne 0) {
            throw "Bare exe plugin list failed: $($bareList.StdErr)"
        }
        foreach ($package in $packages) {
            $pattern = "(?m)^$([regex]::Escape($package.Id))\t[^\r\n]*\tenabled\t[^\r\n]*\tbundled=none\tsource=user$"
            if ($bareList.StdOut -notmatch $pattern) {
                throw "Bare exe plugin list missing user plugin $($package.Id): $($bareList.StdOut)"
            }
        }

        $bareList = Invoke-Native $pipit @("plugin", "list")
        if ($bareList.ExitCode -ne 0) {
            throw "Bare exe plugin list failed: $($bareList.StdErr)"
        }
        foreach ($package in $packages) {
            $pattern = "(?m)^$([regex]::Escape($package.Id))\t[^\r\n]*\tenabled\t[^\r\n]*\tbundled=none\tsource=user$"
            if ($bareList.StdOut -notmatch $pattern) {
                throw "Bare exe plugin list missing user plugin $($package.Id): $($bareList.StdOut)"
            }
        }
        if ($bareList.StdOut -match "source=bundled") {
            throw "Bare exe unexpectedly reported bundled plugins: $($bareList.StdOut)"
        }

        Invoke-Smoke $pipit "com.pipit.ide-projects" "ide-projects" "vscode-project" 10 "vscode-project" | Out-Null
        Invoke-Smoke $pipit "com.pipit.ide-projects" "ide-projects" "fixture-idea" 10 "fixture-idea" | Out-Null
        Invoke-Smoke $pipit "com.pipit.ide-projects" "vscode" "vscode-project" 10 "vscode-project" | Out-Null
        Invoke-Smoke $pipit "com.pipit.ide-projects" "idea" "fixture-idea" 10 "fixture-idea" | Out-Null

        $agent = Invoke-Smoke $pipit "com.pipit.agent-sessions" "agent-sessions" "" 10 "Large session remains searchable"
        if ($agent -notmatch "Refactor scope registry" -or $agent -notmatch "Inspect native workers") {
            throw "Agent package did not return all three fixture sessions: $agent"
        }
        if ($agent -notmatch "修复插件协议") {
            throw "Agent package did not return the truncated Unicode title: $agent"
        }
        $codexIdSearch = Invoke-Smoke $pipit "com.pipit.agent-sessions" "agent-sessions" "fixture-codex" 10
        if ($codexIdSearch -notmatch "count=0") {
            throw "Agent search matched a Codex session ID instead of a title: $codexIdSearch"
        }
        $claudeIdSearch = Invoke-Smoke $pipit "com.pipit.agent-sessions" "agent-sessions" "fixture-claude" 10
        if ($claudeIdSearch -notmatch "count=0") {
            throw "Agent search matched a Claude session ID instead of a title: $claudeIdSearch"
        }
        $opencodeIdSearch = Invoke-Smoke $pipit "com.pipit.agent-sessions" "agent-sessions" "fixture-opencode" 10
        if ($opencodeIdSearch -notmatch "count=0") {
            throw "Agent search matched an OpenCode session ID instead of a title: $opencodeIdSearch"
        }
        Invoke-Smoke $pipit "com.pipit.agent-sessions" "codex" "修复插件" 5 "修复插件" | Out-Null

        Invoke-Smoke $pipit "com.pipit.developer-tools" "encode" "base64 hello" 5 "GVsbG8=" | Out-Null
        Invoke-Smoke $pipit "com.pipit.developer-tools" "calculate" "1+2*3" 5 "7" | Out-Null
        Invoke-Smoke $pipit "com.pipit.developer-tools" "json" 'compact { "a": 1 }' 5 "a" | Out-Null
        Invoke-Smoke $pipit "com.pipit.developer-tools" "diff" "old || new" 5 "Diff" | Out-Null
        # Windows PowerShell 5.1 reads this UTF-8 (no BOM) file as ANSI, so use
        # regex \u escapes for the tool's UTF-8 output instead of literals.
        Invoke-Smoke $pipit "com.pipit.web-search" "google" "rust" 5 "\u7528 Google \u641c\u7d22\uff1arust" | Out-Null

        Invoke-Smoke $pipit "com.pipit.system-tools" "layouts" "left" 5 "layout:left" | Out-Null
        Invoke-Smoke $pipit "com.pipit.system-tools" "settings" "display" 5 "setting:" | Out-Null
        Invoke-Smoke $pipit "com.pipit.system-tools" "power" "sleep" 5 "power:sleep" | Out-Null
        Invoke-Smoke $pipit "com.pipit.system-tools" "windows" "" 5 "QUERIED" | Out-Null
        Invoke-Smoke $pipit "com.pipit.system-tools" "processes" "svchost" 5 "QUERIED" | Out-Null

        $translate = Invoke-Smoke $pipit "com.pipit.translate" "translate" "hello" 5 "translation-setup"
        if ($translate -notmatch "QUERIED com\.pipit\.translate scope=translate count=1") {
            throw "Translate package did not return the setup guide smoke result: $translate"
        }
        $translateToEnglish = Invoke-Smoke $pipit "com.pipit.translate" "to-en" "hello" 5 "translation-setup"
        if ($translateToEnglish -notmatch "QUERIED com\.pipit\.translate scope=to-en count=1") {
            throw "Translate package did not return the to-en setup guide smoke result: $translateToEnglish"
        }

        foreach ($package in $packages) {
            Invoke-Checked $pipit @("plugin", "uninstall", $package.Id)
        }
        Write-Output "VALIDATED: $($packages.Count) first-party packages packed, installed, queried, and uninstalled in isolation."
    } finally {
        $env:LOCALAPPDATA = $oldLocal
        $env:USERPROFILE = $oldProfile
        $env:HOME = $oldHome
        if (-not $KeepTemporary -and (Test-Path -LiteralPath $temporary)) {
            $resolvedTemporary = [System.IO.Path]::GetFullPath($temporary)
            $resolvedBase = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath())
            if (-not $resolvedTemporary.StartsWith($resolvedBase, [System.StringComparison]::OrdinalIgnoreCase)) {
                throw "Refusing to clean temporary path outside the system temp directory: $resolvedTemporary"
            }
            Remove-Item -LiteralPath $resolvedTemporary -Recurse -Force
        }
    }
} finally {
    Pop-Location
}
