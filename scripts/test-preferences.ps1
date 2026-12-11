# Exercise preference storage in a new disposable directory, not the user's app data.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'preferences.ps1')
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('ArctaRust-Prefs-Test-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($fixture)
function Get-ArctaPreferencePath { Join-Path $fixture 'preferences.json' }
try {
    $initial = Read-ArctaPreferences
    if ($initial.Theme -ne 'Dark') { throw 'Default theme mismatch.' }
    $p = New-ArctaPreferences
    $p.Theme = 'Light'
    $p.DockWidth = 620
    Save-ArctaPreferences $p
    $actual = Read-ArctaPreferences
    if ($actual.Theme -ne 'Light' -or $actual.DockWidth -ne 620) { throw 'Initial preference save failed.' }
    Save-ArctaPreferences (New-ArctaPreferences)
    $actual = Read-ArctaPreferences
    if ($actual.Theme -ne 'Dark' -or $actual.DockWidth -ne 510) { throw 'Preference replacement failed.' }
    [IO.File]::WriteAllText((Get-ArctaPreferencePath),'invalid JSON')
    $actual = Read-ArctaPreferences
    if ($actual.Theme -ne 'Dark') { throw 'Malformed preference fallback failed.' }
    [IO.File]::WriteAllText((Get-ArctaPreferencePath),('x' * 8193))
    $actual = Read-ArctaPreferences
    if ($actual.DockWidth -ne 510) { throw 'Oversize preference fallback failed.' }
    if (@(Get-ChildItem -LiteralPath $fixture -Force).Count -ne 1) { throw 'Unexpected temporary files.' }
    Write-Output 'Preference storage QA passed.'
} finally {
    [IO.File]::Delete((Get-ArctaPreferencePath))
    [IO.Directory]::Delete($fixture,$false)
}
