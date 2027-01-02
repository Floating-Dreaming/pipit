# Local pre-release coverage helper. Does not fail the process on low coverage;
# it prints a summary so a release candidate can be inspected before tagging.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

rustup component add llvm-tools-preview | Out-Null
if (-not (Get-Command cargo-llvm-cov -ErrorAction SilentlyContinue)) {
    cargo install cargo-llvm-cov --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

New-Item -ItemType Directory -Force -Path "target\coverage" | Out-Null
cargo llvm-cov --workspace --locked --summary-only | Tee-Object -FilePath "target\coverage\summary.txt"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo llvm-cov --workspace --locked --html --output-dir "target\coverage\html"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Coverage summary: target\coverage\summary.txt"
Write-Host "HTML report: target\coverage\html\index.html"
