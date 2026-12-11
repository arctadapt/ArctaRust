# Preview only: read-only dashboard using the local snapshot script.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase
if ([Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') { throw 'Use an STA Windows PowerShell session.' }
$snapshot = Join-Path $PSScriptRoot 'monitor-snapshot.ps1'
. (Join-Path $PSScriptRoot 'preferences.ps1')
$palette = Get-ArctaPalette (Read-ArctaPreferences)
$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="ArctaRust — System Monitor" Width="1000" Height="700" MinWidth="680" MinHeight="520"
        Background="#10141C" Foreground="#E8EEF8" FontFamily="Segoe UI" WindowStartupLocation="CenterScreen">
  <Window.Resources>
    <Style TargetType="Button"><Setter Property="Background" Value="#273244"/><Setter Property="Foreground" Value="#E8EEF8"/><Setter Property="Padding" Value="12,8"/><Setter Property="Margin" Value="8,0,0,0"/></Style>
    <Style TargetType="DataGridColumnHeader"><Setter Property="Background" Value="#273244"/><Setter Property="Foreground" Value="#E8EEF8"/><Setter Property="Padding" Value="10,8"/></Style>
  </Window.Resources>
  <Grid Margin="24">
    <Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="Auto"/><RowDefinition Height="100"/><RowDefinition Height="Auto"/><RowDefinition Height="*"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
    <DockPanel Margin="0,0,0,18">
      <Button x:Name="Pause" Content="Pause" DockPanel.Dock="Right"/>
      <TextBlock Text="System monitor" FontSize="28" FontWeight="SemiBold"/>
    </DockPanel>
    <UniformGrid Grid.Row="1" Columns="3" Margin="0,0,0,12">
      <Border Background="#182232" CornerRadius="8" Padding="15" Margin="0,0,8,0"><StackPanel><TextBlock Text="CPU"/><TextBlock x:Name="Cpu" Text="—" FontSize="26"/></StackPanel></Border>
      <Border Background="#182232" CornerRadius="8" Padding="15" Margin="4,0"><StackPanel><TextBlock Text="Memory"/><TextBlock x:Name="Ram" Text="—" FontSize="26"/></StackPanel></Border>
      <Border Background="#182232" CornerRadius="8" Padding="15" Margin="8,0,0,0"><StackPanel><TextBlock Text="GPU · busiest engine"/><TextBlock x:Name="Gpu" Text="—" FontSize="26"/></StackPanel></Border>
    </UniformGrid>
    <Border Grid.Row="2" Background="#182232" CornerRadius="8" Padding="8">
      <Grid><Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="*"/></Grid.RowDefinitions>
        <TextBlock Text="Recent CPU (blue) and memory (green) samples · 0–100%" Foreground="#A3B7D2"/>
        <Viewbox Grid.Row="1" Stretch="Fill">
          <Canvas Width="300" Height="60" ClipToBounds="True">
            <Line X1="0" Y1="30" X2="300" Y2="30" Stroke="#405069"/>
            <Polyline x:Name="CpuLine" Stroke="#73AFFF" StrokeThickness="1.7"/>
            <Polyline x:Name="RamLine" Stroke="#63D7A0" StrokeThickness="1.7"/>
          </Canvas>
        </Viewbox>
      </Grid>
    </Border>
    <StackPanel Grid.Row="3" Margin="0,12,0,10">
      <TextBlock x:Name="Io" Text="Disk and network: —" TextWrapping="Wrap"/>
      <TextBlock x:Name="Uptime" Text="Uptime: —" Foreground="#A3B7D2"/>
      <TextBlock Text="Processes · top 100 by working set" FontWeight="SemiBold" Margin="0,12,0,0"/>
    </StackPanel>
    <DataGrid x:Name="Processes" Grid.Row="4" AutoGenerateColumns="False" IsReadOnly="True" CanUserAddRows="False" CanUserDeleteRows="False"
              Background="#151D2A" RowBackground="#182232" AlternatingRowBackground="#1C2939" Foreground="#E8EEF8" BorderBrush="#30415A" GridLinesVisibility="None" HeadersVisibility="Column">
      <DataGrid.Columns>
        <DataGridTextColumn Header="Process" Binding="{Binding Name}" Width="*"/>
        <DataGridTextColumn Header="PID" Binding="{Binding PID}" Width="100"/>
        <DataGridTextColumn Header="CPU %" Binding="{Binding CpuPercent}" Width="100"/>
        <DataGridTextColumn Header="Working set MiB" Binding="{Binding WorkingSetMiB}" Width="145"/>
      </DataGrid.Columns>
    </DataGrid>
    <TextBlock x:Name="Status" Grid.Row="5" Foreground="#A3B7D2" Text="Waiting for sample…" Margin="0,12,0,0" TextWrapping="Wrap"/>
  </Grid>
</Window>
'@
$window = [Windows.Markup.XamlReader]::Load((New-Object System.Xml.XmlNodeReader ([xml](ConvertTo-ArctaThemedMarkup $xaml $palette))))
$ui = @{}
foreach ($n in 'Pause','Cpu','Ram','Gpu','CpuLine','RamLine','Io','Uptime','Processes','Status') { $ui[$n] = $window.FindName($n) }
$ui.Pause.BorderBrush = Get-ArctaBrush $palette.Accent
$state = @{ Paused = $false; Job = $null; Next = [DateTime]::UtcNow; Cpu = (New-Object 'System.Collections.Generic.List[double]'); Ram = (New-Object 'System.Collections.Generic.List[double]') }
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromMilliseconds(250)

function Format-Percent($Value) {
    if ($null -eq $Value) { return 'N/A' }
    '{0:N1}%' -f $Value
}
function Format-Rate($Value) {
    if ($null -eq $Value) { return 'N/A' }
    '{0:N2} MiB/s' -f ($Value / 1MB)
}
function Add-Sample($History, $Value, $Line) {
    # Unavailable samples reset the trace instead of displaying a fabricated zero.
    if ($null -eq $Value) { $History.Clear(); $Line.Points.Clear(); return }
    $History.Add([Math]::Max(0.0, [Math]::Min(100.0, [double]$Value)))
    if ($History.Count -gt 60) { $History.RemoveAt(0) }
    $points = New-Object Windows.Media.PointCollection
    for ($i = 0; $i -lt $History.Count; $i++) {
        $points.Add((New-Object Windows.Point(($i * 300.0 / 59), (60 - $History[$i] * 0.6))))
    }
    $Line.Points = $points
}
function Render-Snapshot($Data) {
    $ram = if ($null -ne $Data.MemoryUsedBytes -and $Data.MemoryTotalBytes -gt 0) { 100 * $Data.MemoryUsedBytes / $Data.MemoryTotalBytes } else { $null }
    $ui.Cpu.Text = Format-Percent $Data.CpuPercent
    $ui.Ram.Text = Format-Percent $ram
    $ui.Gpu.Text = Format-Percent $Data.GpuBusiestEnginePercent
    Add-Sample $state.Cpu $Data.CpuPercent $ui.CpuLine
    Add-Sample $state.Ram $ram $ui.RamLine
    $ui.Io.Text = "Disk read $(Format-Rate $Data.DiskReadBytesSec) / write $(Format-Rate $Data.DiskWriteBytesSec) · Network RX $(Format-Rate $Data.NetworkRxBytesSec) / TX $(Format-Rate $Data.NetworkTxBytesSec)"
    $ui.Uptime.Text = if ($null -eq $Data.UptimeSeconds) { 'Uptime: N/A' } else { 'Uptime: {0:N1} hours' -f ($Data.UptimeSeconds / 3600) }
    $ui.Processes.ItemsSource = @($Data.Processes)
    $note = if ($Data.Warnings.Count) { ' · ' + ($Data.Warnings -join '; ') } else { '' }
    $ui.Status.Text = "Read-only · $($Data.CapturedAt.ToLocalTime().ToString('HH:mm:ss'))$note"
}
$timer.Add_Tick({
    if ($null -ne $state.Job) {
        $job = $state.Job
        if (-not $job.Handle.IsCompleted) { return }
        try {
            $result = @($job.Worker.EndInvoke($job.Handle))
            if ($result.Count -ne 1) { throw 'Invalid snapshot response.' }
            Render-Snapshot $result[0]
        } catch { $ui.Status.Text = "Snapshot unavailable: $($_.Exception.Message)" }
        finally {
            $job.Worker.Dispose()
            $state.Job = $null
            $state.Next = [DateTime]::UtcNow.AddSeconds(3)
        }
    }
    if ($state.Paused -or [DateTime]::UtcNow -lt $state.Next) { return }
    $worker = [PowerShell]::Create()
    try {
        [void]$worker.AddCommand($snapshot)
        $state.Job = @{ Worker = $worker; Handle = $worker.BeginInvoke() }
        $ui.Status.Text = 'Reading local counters…'
    } catch {
        $worker.Dispose()
        $state.Next = [DateTime]::UtcNow.AddSeconds(3)
        $ui.Status.Text = 'Could not start snapshot.'
    }
})
$ui.Pause.Add_Click({
    $state.Paused = -not $state.Paused
    $ui.Pause.Content = if ($state.Paused) { 'Resume' } else { 'Pause' }
    if (-not $state.Paused) { $state.Next = [DateTime]::UtcNow }
})
$window.Add_Closing({
    $timer.Stop()
    if ($null -ne $state.Job) {
        $state.Job.Worker.Stop()
        $state.Job.Worker.Dispose()
        $state.Job = $null
    }
})
$timer.Start()
[void]$window.ShowDialog()
