# Verify an internal QA archive without extracting or executing any entry.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Archive,
    [Parameter(Mandatory=$true)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedSha256,
    [Parameter(Mandatory=$true)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$ExpectedCommit
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
$allowed = @(
    'bin/arctarust.exe','bin/arcta-explorer.exe','bin/arcta-search.exe',
    'scripts/preferences.ps1','scripts/explorer-gui.ps1','scripts/monitor-snapshot.ps1',
    'scripts/monitor-gui.ps1','scripts/dock-gui.ps1','scripts/settings-gui.ps1',
    'docs/AUDIT.md','docs/SECURITY-QA.md','docs/EXPLORER.md','docs/SEARCH.md',
    'docs/MONITOR.md','docs/DOCK.md','docs/SETTINGS.md','docs/RELEASE-QA.md',
    'README.md','LICENSE-MIT','LICENSE-APACHE'
)
$item = Get-Item -LiteralPath $Archive -Force
if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.Length -gt 64MB) {
    throw 'Invalid archive file or size.'
}
$stream = [IO.File]::Open($item.FullName,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $actual = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','')
    if ($actual -ine $ExpectedSha256) { throw 'Archive checksum mismatch.' }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream,[IO.Compression.ZipArchiveMode]::Read,$true)
    try {
        if ($zip.Entries.Count -gt 32) { throw 'Archive entry count exceeded.' }
        $entries = @{}
        $root = 'ArctaRust-QA/'
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName.Replace('\','/')
            if (-not $name.StartsWith($root,[StringComparison]::Ordinal)) { throw 'Unexpected archive root.' }
            $relative = $name.Substring($root.Length)
            if ($relative -ceq '' -or $relative -cin @('bin/','scripts/','docs/')) {
                if ($entry.Length -ne 0) { throw 'Invalid directory record.' }
                continue
            }
            if ($relative -cnotin ($allowed + 'manifest.json') -or $entries.ContainsKey($relative)) { throw "Unexpected or duplicate entry: $relative" }
            if ($entry.Length -gt 32MB) { throw 'Entry size exceeded.' }
            $entries[$relative] = $entry
        }
        if ($entries.Count -ne ($allowed.Count + 1) -or -not $entries.ContainsKey('manifest.json')) { throw 'Incomplete archive.' }
        if ($entries['manifest.json'].Length -gt 64KB) { throw 'Manifest size exceeded.' }
        $reader = [IO.StreamReader]::new($entries['manifest.json'].Open(),[Text.UTF8Encoding]::new($false,$true))
        try { $meta = ConvertFrom-Json -InputObject $reader.ReadToEnd() } finally { $reader.Dispose() }
        if ($meta.Status -cne 'INTERNAL_QA_ONLY' -or $meta.Commit -ine $ExpectedCommit -or
            $meta.Target -cne 'x86_64-pc-windows-msvc' -or $meta.Rust -cne '1.85.0' -or
            $meta.Signed -isnot [bool] -or $meta.Signed) { throw 'Invalid package metadata.' }
        if (@($meta.Files).Count -ne $allowed.Count) { throw 'Manifest count mismatch.' }
        $seen = @{}
        foreach ($file in $meta.Files) {
            if ($file.Path -cnotin $allowed -or $seen.ContainsKey($file.Path) -or
                $file.SHA256 -notmatch '^[0-9a-fA-F]{64}$' -or -not $entries.ContainsKey($file.Path)) {
                throw 'Invalid manifest record.'
            }
            $seen[$file.Path] = $true
            $entry = $entries[$file.Path]
            if ($file.Bytes -ne $entry.Length) { throw 'Entry length mismatch.' }
            $data = $entry.Open()
            try { $hash = [BitConverter]::ToString($sha.ComputeHash($data)).Replace('-','') }
            finally { $data.Dispose() }
            if ($hash -ine $file.SHA256) { throw "Entry checksum mismatch: $($file.Path)" }
        }
        Write-Output "QA package integrity passed: $ExpectedCommit ($($allowed.Count) files)"
    } finally { $zip.Dispose() }
} finally { $sha.Dispose(); $stream.Dispose() }
