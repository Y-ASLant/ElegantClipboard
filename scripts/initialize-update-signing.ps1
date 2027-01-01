#Requires -Version 7.2
[CmdletBinding()]
param([switch]$Restore)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'This provisioning tool uses Windows DPAPI.' }
$repo = 'Y-ASLant/ElegantClipboard'
$secret = 'UPDATE_SIGNING_KEY'
$root = Split-Path -Parent $PSScriptRoot
$public = Join-Path $root 'assets/update-public-key.hex'
$backupDir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'ElegantClipboard-Release'
$backup = Join-Path $backupDir 'update-signing-key.dpapi'
$scope = [Security.Cryptography.DataProtectionScope]::CurrentUser

# Never overwrite a trust anchor, a local backup, or a configured signing secret.
if (-not $Restore -and ((Test-Path -LiteralPath $public) -or (Test-Path -LiteralPath $backup))) {
    throw 'Signing key already initialized. To re-upload a missing secret, use -Restore.'
}
if ($Restore -and -not (Test-Path -LiteralPath $public -PathType Leaf)) {
    throw 'Cannot restore without the pinned public key.'
}
$names = & gh secret list --repo $repo --app actions --json name --jq '.[].name'
if ($LASTEXITCODE) { throw 'Cannot inspect repository secret names.' }
if ($names -contains $secret) { throw "$secret already exists. Refusing to replace it." }

Push-Location $root
try {
    & cargo build --locked -p update-manifest --bin sign-update
    if ($LASTEXITCODE) { throw 'Unable to build the signing tool.' }
    $meta = & cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot locate the signing tool.' }
    $exe = Join-Path $meta.target_directory 'debug/sign-update.exe'
} finally {
    Pop-Location
}

[byte[]]$seed = [byte[]]::new(32)
try {
    if ($Restore) {
        $seed = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($backup), $null, $scope)
    } else {
        $seed = [Security.Cryptography.RandomNumberGenerator]::GetBytes(32)
        $null = [IO.Directory]::CreateDirectory($backupDir)
        $encrypted = [Security.Cryptography.ProtectedData]::Protect($seed, $null, $scope)
        $file = [IO.File]::Open($backup, 'CreateNew', 'Write', 'None')
        try { $file.Write($encrypted, 0, $encrypted.Length) } finally { $file.Dispose() }
        [Array]::Clear($seed, 0, $seed.Length)
        $seed = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($backup), $null, $scope)
    }
    if ($seed.Length -ne 32) { throw 'Invalid signing key backup.' }
    # Pass the binary seed directly over stdin, not argv, shell history or a plaintext file.
    $start = [Diagnostics.ProcessStartInfo]::new($exe, 'public-key')
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    $start.RedirectStandardOutput = $true
    $tool = [Diagnostics.Process]::Start($start)
    try {
        $tool.StandardInput.BaseStream.Write($seed, 0, $seed.Length)
        $tool.StandardInput.Close()
        $key = $tool.StandardOutput.ReadToEnd().Trim()
        $tool.WaitForExit()
        if ($tool.ExitCode -ne 0 -or $key -cnotmatch '^[0-9a-f]{64}$') { throw 'Public key derivation failed.' }
    } finally { $tool.Dispose() }
    if ($Restore) {
        if ([IO.File]::ReadAllText($public).Trim() -cne $key) { throw 'Backup does not match the pinned public key.' }
    } else {
        $file = [IO.File]::Open($public, 'CreateNew', 'Write', 'None')
        try { $file.Write([Text.Encoding]::ASCII.GetBytes("$key`n"), 0, 65) } finally { $file.Dispose() }
    }
    $upload = [Diagnostics.ProcessStartInfo]::new('gh', "secret set $secret --app actions --repo $repo")
    $upload.UseShellExecute = $false
    $upload.RedirectStandardInput = $true
    $upload.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    $upload.Environment.Remove('GH_DEBUG') | Out-Null
    $gh = [Diagnostics.Process]::Start($upload)
    try {
        $gh.StandardInput.Write([Convert]::ToHexString($seed))
        $gh.StandardInput.Close()
        $gh.WaitForExit()
        if ($gh.ExitCode) { throw 'Secret upload failed. Fix GitHub CLI access and rerun with -Restore.' }
    } finally { $gh.Dispose() }
    Write-Output "Configured $repo Actions secret $secret. DPAPI backup: $backup"
} finally {
    [Array]::Clear($seed, 0, $seed.Length)
}
