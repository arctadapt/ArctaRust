# Standalone companion dock: no taskbar replacement, startup registration or elevation.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase
if ([Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') { throw 'Use an STA Windows PowerShell session.' }
. (Join-Path $PSScriptRoot 'preferences.ps1')
$prefs = Read-ArctaPreferences
$palette = Get-ArctaPalette $prefs
$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="ArctaRust Dock" Width="510" Height="100"
        WindowStyle="None" ResizeMode="NoResize" AllowsTransparency="True"
        Background="Transparent" ShowInTaskbar="True" Topmost="False"
        FontFamily="Segoe UI" WindowStartupLocation="Manual">
  <Window.Resources>
    <Style TargetType="Button">
      <Setter Property="Foreground" Value="#EDF4FF"/>
      <Setter Property="Background" Value="#27364A"/>
      <Setter Property="BorderThickness" Value="0"/>
      <Setter Property="Padding" Value="12,8"/>
      <Setter Property="Margin" Value="3"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="Frame" Background="{TemplateBinding Background}" CornerRadius="12" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="Frame" Property="Background" Value="#405775"/></Trigger>
              <Trigger Property="IsPressed" Value="True"><Setter TargetName="Frame" Property="Opacity" Value="0.65"/></Trigger>
              <Trigger Property="IsEnabled" Value="False"><Setter TargetName="Frame" Property="Opacity" Value="0.4"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
  </Window.Resources>
  <Border CornerRadius="20" Background="#ED172131" BorderBrush="#53647E" BorderThickness="1" Padding="10">
    <Grid>
      <Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="*"/></Grid.RowDefinitions>
      <DockPanel>
        <Button x:Name="Close" DockPanel.Dock="Right" Content="×" Padding="7,0" ToolTip="Close dock"/>
        <Button x:Name="Position" DockPanel.Dock="Right" Content="Top / bottom" Padding="7,0"/>
        <Button x:Name="Compact" DockPanel.Dock="Right" Content="Collapse" Padding="7,0"/>
        <TextBlock x:Name="Clock" Foreground="#BED1E8" VerticalAlignment="Center" Text="ArctaRust"/>
      </DockPanel>
      <StackPanel x:Name="Launchers" Grid.Row="1" Orientation="Horizontal" HorizontalAlignment="Center">
        <Button x:Name="Explorer" Content="Files" ToolTip="Open ArctaRust Explorer"/>
        <Button x:Name="Monitor" Content="Monitor" ToolTip="Open ArctaRust System Monitor"/>
        <Button x:Name="WindowsFiles" Content="Windows files"/>
        <Button x:Name="Notepad" Content="Notepad"/>
        <Button x:Name="Settings" Content="Settings"/>
      </StackPanel>
    </Grid>
  </Border>
</Window>
'@
$alpha = '{0:X2}' -f [int][Math]::Round(255 * $prefs.DockOpacity / 100)
$xaml = $xaml.Replace('#ED172131', ('#' + $alpha + $palette.Panel.Substring(1))).Replace('#EDF4FF',$palette.Text).Replace('#27364A',$palette.Button).Replace('#53647E',$palette.Border).Replace('#BED1E8',$palette.Muted).Replace('#405775',$palette.Accent)
$window = [Windows.Markup.XamlReader]::Load((New-Object System.Xml.XmlNodeReader ([xml]$xaml)))
$ui = @{}
foreach ($name in 'Close','Position','Compact','Clock','Launchers','Explorer','Monitor','WindowsFiles','Notepad','Settings') {
    $ui[$name] = $window.FindName($name)
}
$state = @{ Top = ($prefs.DockPosition -eq 'Top'); Compact = $prefs.DockCompact }
# Only fixed, local applications; never read a command from a configuration file or input box.
$system = [Environment]::SystemDirectory
$ps = Join-Path $PSHOME 'powershell.exe'
function Launch-Local([string]$File, [string]$Arguments = '') {
    try {
        if (-not (Test-Path -LiteralPath $File -PathType Leaf)) { throw 'Application not found.' }
        $info = New-Object Diagnostics.ProcessStartInfo
        $info.FileName = $File
        $info.Arguments = $Arguments
        $info.UseShellExecute = $false
        $p = [Diagnostics.Process]::Start($info)
        if ($null -ne $p) { $p.Dispose() }
    } catch {
        [void][Windows.MessageBox]::Show($window, $_.Exception.Message, 'ArctaRust Dock')
    }
}
function Launch-Preview([string]$Name) {
    # Name comes exclusively from the two fixed event handlers below.
    $path = Join-Path $PSScriptRoot $Name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { return }
    Launch-Local $ps ('-NoProfile -STA -File "' + $path + '"')
}
function Place-Dock {
    $area = [Windows.SystemParameters]::WorkArea
    $window.Width = [Math]::Min([double]$prefs.DockWidth, [Math]::Max(100.0, $area.Width - 24.0))
    $window.Left = $area.Left + ($area.Width - $window.Width) / 2
    $window.Top = if ($state.Top) { $area.Top + 12 } else { $area.Bottom - $window.Height - 12 }
}
function Update-Clock {
    $ui.Clock.Text = 'ArctaRust  ·  ' + (Get-Date -Format 'HH:mm')
    # Indicators denote process-name presence, not window focus or ownership.
    $running = @(Get-Process -Name notepad -ErrorAction SilentlyContinue)
    $ui.Notepad.Content = if ($running.Count -gt 0) { 'Notepad •' } else { 'Notepad' }
    $ui.Notepad.ToolTip = if ($running.Count -gt 0) { 'A Notepad process is present' } else { 'Open Windows Notepad' }
}
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromSeconds(2)
$timer.Add_Tick({ Update-Clock })
$ui.Explorer.Add_Click({ Launch-Preview 'explorer-gui.ps1' })
$ui.Monitor.Add_Click({ Launch-Preview 'monitor-gui.ps1' })
$ui.Settings.Add_Click({ Launch-Preview 'settings-gui.ps1' })
$ui.WindowsFiles.Add_Click({ Launch-Local (Join-Path $env:WINDIR 'explorer.exe') })
$ui.Notepad.Add_Click({ Launch-Local (Join-Path $system 'notepad.exe') })
$ui.Close.Add_Click({ $window.Close() })
$ui.Position.Add_Click({ $state.Top = -not $state.Top; Place-Dock })
$ui.Compact.Add_Click({
    $state.Compact = -not $state.Compact
    $ui.Launchers.Visibility = if ($state.Compact) { 'Collapsed' } else { 'Visible' }
    $ui.Compact.Content = if ($state.Compact) { 'Expand' } else { 'Collapse' }
    $window.Height = if ($state.Compact) { 48 } else { 100 }
    Place-Dock
})
$window.Add_Closing({ $timer.Stop() })
if ($state.Compact) {
    $ui.Launchers.Visibility = 'Collapsed'
    $ui.Compact.Content = 'Expand'
    $window.Height = 48
}
Update-Clock
Place-Dock
$timer.Start()
[void]$window.ShowDialog()
