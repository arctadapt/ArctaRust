# Internal QA packaging only; no installation, signing or release publishing.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$commit = (& git -C $project rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $commit -notmatch '^[0-9a-f]{40}$') { throw 'A committed checkout is required.' }
$dirty = @(& git -C $project status --porcelain --untracked-files=normal)
if ($LASTEXITCODE -ne 0 -or $dirty.Count -ne 0) { throw 'Review and commit changes before packaging.' }

# Use a new directory rather than overwrite an existing artifact.
$out = Join-Path ([IO.Path]::GetTempPath()) ('ArctaRust-QA-' + $commit.Substring(0,12) + '-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
$stage = Join-Path $out 'ArctaRust-QA'
$build = Join-Path $out 'build'
$target = 'x86_64-pc-windows-msvc'
Push-Location $project
try {
    & cargo +1.85.0 test --locked --target $target --target-dir $build
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed; package not created.' }
    & cargo +1.85.0 build --locked --release --bins --target $target --target-dir $build
    if ($LASTEXITCODE -ne 0) { throw 'Build failed; package not created.' }
} finally { Pop-Location }
foreach ($dir in @($stage,(Join-Path $stage 'bin'),(Join-Path $stage 'scripts'),(Join-Path $stage 'docs'))) {
    [void][IO.Directory]::CreateDirectory($dir)
}
$manifest = New-Object 'System.Collections.Generic.List[object]'
function Add-QaFile([string]$Source, [string]$Relative) {
    $item = Get-Item -LiteralPath $Source -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected package source.' }
    $dest = Join-Path $stage $Relative
    [IO.File]::Copy($item.FullName,$dest,$false)
    $hash = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLowerInvariant()
    $manifest.Add([pscustomobject]@{ Path = $Relative.Replace('\','/'); SHA256 = $hash; Bytes = (Get-Item -LiteralPath $dest).Length })
}
$bin = Join-Path $build "$target\release"
foreach ($name in 'arctarust.exe','arcta-explorer.exe','arcta-search.exe') {
    Add-QaFile (Join-Path $bin $name) "bin\$name"
}
foreach ($name in 'preferences.ps1','explorer-gui.ps1','monitor-snapshot.ps1','monitor-gui.ps1','dock-gui.ps1','settings-gui.ps1') {
    Add-QaFile (Join-Path $PSScriptRoot $name) "scripts\$name"
}
foreach ($name in 'AUDIT.md','SECURITY-QA.md','EXPLORER.md','SEARCH.md','MONITOR.md','DOCK.md','SETTINGS.md','RELEASE-QA.md') {
    Add-QaFile (Join-Path $project "docs\$name") "docs\$name"
}
foreach ($name in 'README.md','LICENSE-MIT','LICENSE-APACHE') { Add-QaFile (Join-Path $project $name) $name }
$metadata = [ordered]@{ Status = 'INTERNAL_QA_ONLY'; Commit = $commit; Target = $target; Rust = '1.85.0'; Signed = $false; Files = @($manifest.ToArray()) }
$utf8 = New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $stage 'manifest.json'),($metadata | ConvertTo-Json -Depth 5),$utf8)
$zip = Join-Path $out 'ArctaRust-QA-windows-x64.zip'
Compress-Archive -LiteralPath $stage -DestinationPath $zip -CompressionLevel Optimal
$sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$zip.sha256",($sha + '  ArctaRust-QA-windows-x64.zip' + [Environment]::NewLine),$utf8)
& (Join-Path $PSScriptRoot 'verify-qa-package.ps1') -Archive $zip -ExpectedSha256 $sha -ExpectedCommit $commit
Write-Output "Internal QA package: $zip"
Write-Output "SHA256: $sha"
