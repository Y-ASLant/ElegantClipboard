# Report Rust source inventory; responsibility boundaries are reviewed in code review.
[CmdletBinding()]
param(
    [string]$SourceRoot
)

$ErrorActionPreference = 'Stop'
if (-not $SourceRoot) {
    $SourceRoot = Join-Path (Join-Path $PSScriptRoot '..') 'crates'
}
$files = @(Get-ChildItem -LiteralPath $SourceRoot -Recurse -File -Filter '*.rs')
if ($files.Count -eq 0) {
    throw "No Rust source files found in $SourceRoot"
}

$totalLines = 0
foreach ($file in $files) {
    foreach ($line in [System.IO.File]::ReadLines($file.FullName)) {
        $totalLines++
    }
}

Write-Host "Rust source inventory passed: $($files.Count) files, $totalLines lines."
