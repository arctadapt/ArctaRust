# Validate bundled WPF markup and named controls without showing windows or launching modules.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework,PresentationCore,WindowsBase
if ([Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') { throw 'WPF QA requires STA.' }
. (Join-Path $PSScriptRoot 'preferences.ps1')
$modules = @{
    'explorer-gui.ps1' = @('Choose','Home','Up','Refresh','Search','Crumb','Status','Files','Prev','Next','PageLabel','TreeSearch','Cancel')
    'monitor-gui.ps1' = @('Pause','Cpu','Ram','Gpu','CpuLine','RamLine','Io','Uptime','Processes','Status')
    'dock-gui.ps1' = @('Close','Position','Compact','Clock','Launchers','Explorer','Monitor','WindowsFiles','Notepad','Settings')
    'settings-gui.ps1' = @('Explorer','Monitor','Dock','Theme','Accent','Position','Opacity','Width','Compact','Save','Reset','Status','Preview','PreviewText')
}
foreach ($module in $modules.Keys) {
    $source = [IO.File]::ReadAllText((Join-Path $PSScriptRoot $module))
    $match = [regex]::Match($source, "(?s)@'\r?\n(<Window\b.*?</Window>)\r?\n'@")
    if (-not $match.Success) { throw "Bundled XAML not found: $module" }
    foreach ($theme in 'Dark','Light') {
        $prefs = New-ArctaPreferences
        $prefs.Theme = $theme
        $palette = Get-ArctaPalette $prefs
        $text = ConvertTo-ArctaThemedMarkup $match.Groups[1].Value $palette
        $reader = New-Object System.Xml.XmlNodeReader ([xml]$text)
        try { $window = [Windows.Markup.XamlReader]::Load($reader) } finally { $reader.Dispose() }
        try {
            if ($window -isnot [Windows.Window]) { throw "Not a window: $module" }
            foreach ($name in $modules[$module]) {
                if ($null -eq $window.FindName($name)) { throw "Missing control: $module / $name" }
            }
        } finally { $window.Close() }
        Write-Output "WPF markup passed: $module / $theme"
    }
}
