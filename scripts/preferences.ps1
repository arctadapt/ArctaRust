# Shared, data-only preferences. No registry edits or arbitrary commands.
function New-ArctaPreferences {
    [pscustomobject]@{ Theme = 'Dark'; Accent = 'Blue'; DockPosition = 'Bottom'; DockOpacity = 93; DockWidth = 510; DockCompact = $false }
}
function ConvertTo-ArctaPreferences($InputValue) {
    $result = New-ArctaPreferences
    if ($null -eq $InputValue) { return $result }
    foreach ($key in 'Theme','Accent','DockPosition','DockOpacity','DockWidth','DockCompact') {
        $prop = $InputValue.PSObject.Properties[$key]
        if ($null -eq $prop) { continue }
        $v = $prop.Value
        switch ($key) {
            Theme { if ($v -is [string] -and $v -cin @('Dark','Light','System')) { $result.Theme = $v } }
            Accent { if ($v -is [string] -and $v -cin @('Blue','Teal','Purple','Rose')) { $result.Accent = $v } }
            DockPosition { if ($v -is [string] -and $v -cin @('Top','Bottom')) { $result.DockPosition = $v } }
            DockOpacity { if (($v -is [int] -or $v -is [long]) -and $v -ge 65 -and $v -le 100) { $result.DockOpacity = [int]$v } }
            DockWidth { if (($v -is [int] -or $v -is [long]) -and $v -ge 510 -and $v -le 720) { $result.DockWidth = [int]$v } }
            DockCompact { if ($v -is [bool]) { $result.DockCompact = $v } }
        }
    }
    $result
}
function Get-ArctaPreferencePath {
    $base = [Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)
    if (-not $base) { throw 'Local application data is unavailable.' }
    Join-Path (Join-Path $base 'ArctaRust') 'preferences.json'
}
function Assert-ArctaOrdinaryPath([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        $item = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Preference path is a reparse point.' }
    }
}
function Read-ArctaPreferences {
    try {
        $path = Get-ArctaPreferencePath
        Assert-ArctaOrdinaryPath (Split-Path -Parent $path)
        Assert-ArctaOrdinaryPath $path
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { return New-ArctaPreferences }
        $stream = [IO.File]::OpenRead($path)
        try {
            if ($stream.Length -gt 8192) { throw 'Preference file too large.' }
            $bytes = New-Object byte[] 8193
            $n = 0
            while ($n -lt $bytes.Length) {
                $read = $stream.Read($bytes, $n, $bytes.Length - $n)
                if ($read -eq 0) { break }
                $n += $read
            }
            if ($n -gt 8192) { throw 'Preference file too large.' }
            $utf = New-Object Text.UTF8Encoding($false,$true)
            $raw = $utf.GetString($bytes, 0, $n)
            ConvertTo-ArctaPreferences (ConvertFrom-Json -InputObject $raw -ErrorAction Stop)
        } finally { $stream.Dispose() }
    } catch {
        Write-Warning 'Preferences unavailable or invalid; using defaults.'
        New-ArctaPreferences
    }
}
function Save-ArctaPreferences($Value) {
    $p = ConvertTo-ArctaPreferences $Value
    $path = Get-ArctaPreferencePath
    $dir = Split-Path -Parent $path
    Assert-ArctaOrdinaryPath $dir
    [void][IO.Directory]::CreateDirectory($dir)
    Assert-ArctaOrdinaryPath $dir
    Assert-ArctaOrdinaryPath $path
    $temp = Join-Path $dir ([Guid]::NewGuid().ToString('N') + '.tmp')
    $utf = New-Object Text.UTF8Encoding($false)
    $bytes = $utf.GetBytes(($p | ConvertTo-Json -Compress))
    $created = $false
    try {
        $stream = [IO.File]::Open($temp, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        $created = $true
        try { $stream.Write($bytes,0,$bytes.Length); $stream.Flush() } finally { $stream.Dispose() }
        Assert-ArctaOrdinaryPath $dir
        Assert-ArctaOrdinaryPath $path
        if ([IO.File]::Exists($path)) { [IO.File]::Replace($temp,$path,[System.Management.Automation.Language.NullString]::Value) }
        else { [IO.File]::Move($temp,$path) }
    } finally { if ($created -and [IO.File]::Exists($temp)) { [IO.File]::Delete($temp) } }
}
function Get-ArctaPalette($Preferences) {
    $light = $Preferences.Theme -eq 'Light'
    if ($Preferences.Theme -eq 'System') {
        # WPF system window color; may not reflect the Windows app dark-mode setting.
        $c = [Windows.SystemColors]::WindowColor
        $light = (0.2126 * $c.R + 0.7152 * $c.G + 0.0722 * $c.B) -ge 128
    }
    $accent = switch ($Preferences.Accent) {
        Teal { '#168477' }; Purple { '#7956C8' }; Rose { '#B94E77' }; default { '#3B78C7' }
    }
    if ($light) {
        return @{ Surface = '#F7F9FD'; Panel = '#E8EDF5'; Button = '#D8E2F1'; Text = '#162337'; Muted = '#415671'; Border = '#A6B6CD'; Accent = $accent }
    }
    @{ Surface = '#10141C'; Panel = '#182232'; Button = '#27364A'; Text = '#EDF4FF'; Muted = '#BED1E8'; Border = '#53647E'; Accent = $accent }
}
function Get-ArctaBrush([string]$Value) {
    (New-Object Windows.Media.BrushConverter).ConvertFromString($Value)
}

# Recolor only trusted, bundled XAML source before loading; never read XAML from preferences.
function ConvertTo-ArctaThemedMarkup([string]$Markup, $Palette) {
    $colors = @{
        '#10141C' = $Palette.Surface; '#151D2A' = $Palette.Panel
        '#182232' = $Palette.Panel; '#1C2939' = $Palette.Button
        '#273244' = $Palette.Button; '#172131' = $Palette.Panel
        '#202B3C' = $Palette.Button; '#20344A' = $Palette.Button
        '#E8EEF8' = $Palette.Text; '#F0F5FF' = $Palette.Text
        '#A3B7D2' = $Palette.Muted; '#BDD7F5' = $Palette.Text
        '#405069' = $Palette.Border; '#30415A' = $Palette.Border
    }
    # A single pass prevents replacement values from being replaced a second time.
    $pattern = ($colors.Keys | ForEach-Object { [regex]::Escape($_) }) -join '|'
    [regex]::Replace($Markup, $pattern, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) $colors[$m.Value] })
}
