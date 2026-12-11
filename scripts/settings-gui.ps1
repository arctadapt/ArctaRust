# Central settings and module hub; changes only ArctaRust preferences.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase
if ([Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') { throw 'Use an STA Windows PowerShell session.' }
. (Join-Path $PSScriptRoot 'preferences.ps1')
[xml]$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
 Title="ArctaRust — Settings" Width="780" Height="650" MinWidth="600" MinHeight="520" FontFamily="Segoe UI" WindowStartupLocation="CenterScreen">
 <Grid Margin="24">
  <Grid.ColumnDefinitions><ColumnDefinition Width="170"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
  <StackPanel Margin="0,0,20,0">
   <TextBlock Text="ArctaRust" FontSize="24" FontWeight="SemiBold"/>
   <TextBlock Text="WORKSPACE" FontSize="11" Margin="0,8,0,20"/>
   <Button x:Name="Explorer" Content="File Explorer" Margin="0,0,0,8" Padding="8"/>
   <Button x:Name="Monitor" Content="System Monitor" Margin="0,0,0,8" Padding="8"/>
   <Button x:Name="Dock" Content="Floating Dock" Margin="0,0,0,8" Padding="8"/>
   <TextBlock Text="Preferences apply to ArctaRust only." TextWrapping="Wrap" Margin="0,20,0,0"/>
  </StackPanel>
  <ScrollViewer Grid.Column="1" VerticalScrollBarVisibility="Auto">
   <StackPanel Margin="4,0,12,0">
    <TextBlock Text="Personalization" FontSize="28" FontWeight="SemiBold"/>
    <TextBlock Text="Appearance and dock behavior" Margin="0,6,0,24"/>
    <TextBlock Text="Theme"/>
    <ComboBox x:Name="Theme" Margin="0,5,0,16" Padding="8"/>
    <TextBlock Text="Accent color"/>
    <ComboBox x:Name="Accent" Margin="0,5,0,16" Padding="8"/>
    <Border x:Name="Preview" Height="48" CornerRadius="8" Margin="0,0,0,20" BorderThickness="2">
     <TextBlock x:Name="PreviewText" Text="Appearance preview" HorizontalAlignment="Center" VerticalAlignment="Center"/>
    </Border>
    <TextBlock Text="Dock position"/>
    <ComboBox x:Name="Position" Margin="0,5,0,16" Padding="8"/>
    <TextBlock Text="Dock background opacity (%)"/>
    <Slider x:Name="Opacity" Minimum="65" Maximum="100" TickFrequency="1" IsSnapToTickEnabled="True" AutoToolTipPlacement="TopLeft" Margin="0,5,0,16"/>
    <TextBlock Text="Dock width (logical pixels)"/>
    <Slider x:Name="Width" Minimum="510" Maximum="720" TickFrequency="10" IsSnapToTickEnabled="True" AutoToolTipPlacement="TopLeft" Margin="0,5,0,16"/>
    <CheckBox x:Name="Compact" Content="Start dock collapsed" Margin="0,0,0,20"/>
    <StackPanel Orientation="Horizontal">
     <Button x:Name="Save" Content="Save preferences" Padding="12,8" Margin="0,0,8,0"/>
     <Button x:Name="Reset" Content="Reset defaults" Padding="12,8"/>
    </StackPanel>
    <TextBlock x:Name="Status" Text="Changes apply when each module is reopened." TextWrapping="Wrap" Margin="0,12,0,0"/>
   </StackPanel>
  </ScrollViewer>
 </Grid>
</Window>
'@
$window = [Windows.Markup.XamlReader]::Load((New-Object System.Xml.XmlNodeReader $xaml))
$ui = @{}
foreach ($n in 'Explorer','Monitor','Dock','Theme','Accent','Position','Opacity','Width','Compact','Save','Reset','Status','Preview','PreviewText') { $ui[$n] = $window.FindName($n) }
$ui.Theme.ItemsSource = @('Dark','Light','System')
$ui.Accent.ItemsSource = @('Blue','Teal','Purple','Rose')
$ui.Position.ItemsSource = @('Top','Bottom')
function Current-Preferences {
    ConvertTo-ArctaPreferences ([pscustomobject]@{
        Theme = [string]$ui.Theme.SelectedItem; Accent = [string]$ui.Accent.SelectedItem
        DockPosition = [string]$ui.Position.SelectedItem; DockOpacity = [int]$ui.Opacity.Value
        DockWidth = [int]$ui.Width.Value; DockCompact = [bool]$ui.Compact.IsChecked
    })
}
function Show-Preview {
    $p = Get-ArctaPalette (Current-Preferences)
    $window.Background = Get-ArctaBrush $p.Surface
    $window.Foreground = Get-ArctaBrush $p.Text
    $ui.Compact.Foreground = Get-ArctaBrush $p.Text
    $ui.Preview.Background = Get-ArctaBrush $p.Panel
    $ui.Preview.BorderBrush = Get-ArctaBrush $p.Accent
    $ui.PreviewText.Foreground = Get-ArctaBrush $p.Text
    foreach ($n in 'Explorer','Monitor','Dock','Save','Reset') {
        $ui[$n].Background = Get-ArctaBrush $p.Button
        $ui[$n].Foreground = Get-ArctaBrush $p.Text
        $ui[$n].BorderBrush = Get-ArctaBrush $p.Border
    }
    $ui.Save.BorderBrush = Get-ArctaBrush $p.Accent
}
function Set-Form($p) {
    $ui.Theme.SelectedItem = $p.Theme
    $ui.Accent.SelectedItem = $p.Accent
    $ui.Position.SelectedItem = $p.DockPosition
    $ui.Opacity.Value = $p.DockOpacity
    $ui.Width.Value = $p.DockWidth
    $ui.Compact.IsChecked = $p.DockCompact
    Show-Preview
}
function Open-Module([string]$Name) {
    try {
        $path = Join-Path $PSScriptRoot $Name
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw 'Module not found.' }
        $info = New-Object Diagnostics.ProcessStartInfo
        $info.FileName = Join-Path $PSHOME 'powershell.exe'
        $info.Arguments = '-NoProfile -STA -File "' + $path + '"'
        $info.UseShellExecute = $false
        $process = [Diagnostics.Process]::Start($info)
        if ($null -ne $process) { $process.Dispose() }
    } catch { $ui.Status.Text = 'Could not launch module: ' + $_.Exception.Message }
}
Set-Form (Read-ArctaPreferences)
$ui.Theme.Add_SelectionChanged({ Show-Preview })
$ui.Accent.Add_SelectionChanged({ Show-Preview })
$ui.Save.Add_Click({
    try {
        Save-ArctaPreferences (Current-Preferences)
        $ui.Status.Text = 'Saved. Reopen modules to apply preferences.'
    } catch { $ui.Status.Text = 'Save failed: ' + $_.Exception.Message }
})
$ui.Reset.Add_Click({ Set-Form (New-ArctaPreferences); $ui.Status.Text = 'Defaults loaded. Save to confirm.' })
$ui.Explorer.Add_Click({ Open-Module 'explorer-gui.ps1' })
$ui.Monitor.Add_Click({ Open-Module 'monitor-gui.ps1' })
$ui.Dock.Add_Click({ Open-Module 'dock-gui.ps1' })
[void]$window.ShowDialog()
