# Windows desktop prototype. Runs as the current user; no installation or policy changes.
# Requires a locally built arcta-explorer.exe from this branch.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase, System.Windows.Forms
if ([Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') {
    throw 'Start the GUI from an STA Windows PowerShell session.'
}
$project = Split-Path -Parent $PSScriptRoot
$portable = Join-Path $project 'bin'
$backendDirectory = if (Test-Path -LiteralPath $portable -PathType Container) { $portable } else { Join-Path $project 'target\debug' }
$exe = Join-Path $backendDirectory 'arcta-explorer.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw 'Reviewed backend is missing. Build from source in the development VM or verify the portable package.'
}
. (Join-Path $PSScriptRoot 'preferences.ps1')
$palette = Get-ArctaPalette (Read-ArctaPreferences)
$searchExe = Join-Path $backendDirectory 'arcta-search.exe'
$markup = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="ArctaRust Explorer — Preview" Width="1040" Height="680"
        MinWidth="680" MinHeight="460" Background="#10141C" Foreground="#E8EEF8"
        FontFamily="Segoe UI" WindowStartupLocation="CenterScreen">
  <Window.Resources>
    <Style TargetType="Button">
      <Setter Property="Background" Value="#273244"/>
      <Setter Property="Foreground" Value="#F0F5FF"/>
      <Setter Property="BorderBrush" Value="#405069"/>
      <Setter Property="Padding" Value="12,7"/>
      <Setter Property="Margin" Value="0,0,8,0"/>
      <Setter Property="Cursor" Value="Hand"/>
    </Style>
    <Style TargetType="TextBox">
      <Setter Property="Background" Value="#172131"/>
      <Setter Property="Foreground" Value="#E8EEF8"/>
      <Setter Property="BorderBrush" Value="#405069"/>
      <Setter Property="Padding" Value="8"/>
    </Style>
    <Style TargetType="DataGridColumnHeader">
      <Setter Property="Background" Value="#202B3C"/>
      <Setter Property="Foreground" Value="#E8EEF8"/>
      <Setter Property="Padding" Value="12,8"/>
      <Setter Property="BorderThickness" Value="0"/>
    </Style>
  </Window.Resources>
  <Grid>
    <Grid.ColumnDefinitions><ColumnDefinition Width="190"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
    <Border Grid.Column="0" Background="#151D2A" Padding="20">
      <StackPanel>
        <TextBlock Text="ArctaRust" FontSize="24" FontWeight="SemiBold"/>
        <TextBlock Text="EXPLORER / PREVIEW" FontSize="10" Foreground="#A3B7D2" Margin="0,6,0,28"/>
        <Button x:Name="Choose" Content="Choose folder" HorizontalAlignment="Stretch" Margin="0,0,0,12"/>
        <Button x:Name="Home" Content="Selected root" HorizontalAlignment="Stretch" Margin="0,0,0,12"/>
        <Border Background="#20344A" CornerRadius="8" Padding="10" Margin="0,20,0,0">
          <TextBlock Text="Read-only mode. No file execution or system changes." TextWrapping="Wrap" Foreground="#BDD7F5"/>
        </Border>
      </StackPanel>
    </Border>
    <Grid Grid.Column="1" Margin="22">
      <Grid.RowDefinitions>
        <RowDefinition Height="Auto"/><RowDefinition Height="Auto"/><RowDefinition Height="Auto"/>
        <RowDefinition Height="*"/><RowDefinition Height="Auto"/>
      </Grid.RowDefinitions>
      <TextBlock Text="Your files" FontSize="29" FontWeight="SemiBold" Margin="0,0,0,15"/>
      <DockPanel Grid.Row="1" Margin="0,0,0,12">
        <Button x:Name="Up" Content="↑ Up" DockPanel.Dock="Left"/>
        <Button x:Name="Refresh" Content="Refresh" DockPanel.Dock="Left"/>
        <Button x:Name="TreeSearch" Content="Search tree" DockPanel.Dock="Left"/>
        <Button x:Name="Cancel" Content="Cancel" DockPanel.Dock="Left" IsEnabled="False"/>
        <TextBox x:Name="Search" ToolTip="Filter names in the current folder" DockPanel.Dock="Right" Width="220"/>
        <TextBlock x:Name="Crumb" Text="Choose a local folder" VerticalAlignment="Center" TextTrimming="CharacterEllipsis" Margin="4,0,12,0"/>
      </DockPanel>
      <TextBlock x:Name="Status" Grid.Row="2" Foreground="#A3B7D2" Margin="0,0,0,10" TextWrapping="Wrap" Text="No folder selected."/>
      <DataGrid x:Name="Files" Grid.Row="3" AutoGenerateColumns="False" IsReadOnly="True"
                CanUserAddRows="False" CanUserDeleteRows="False" CanUserSortColumns="False"
                SelectionMode="Single" SelectionUnit="FullRow" HeadersVisibility="Column"
                Background="#151D2A" RowBackground="#182232" AlternatingRowBackground="#1C2939"
                Foreground="#E8EEF8" BorderBrush="#30415A" GridLinesVisibility="None" RowHeight="34">
        <DataGrid.Columns>
          <DataGridTextColumn Header="Name" Binding="{Binding name}" Width="*"/>
          <DataGridTextColumn Header="Type" Binding="{Binding kind}" Width="120"/>
          <DataGridTextColumn Header="Bytes" Binding="{Binding bytes}" Width="130"/>
        </DataGrid.Columns>
      </DataGrid>
      <DockPanel Grid.Row="4" Margin="0,14,0,0">
        <Button x:Name="Prev" Content="Previous" DockPanel.Dock="Left"/>
        <Button x:Name="Next" Content="Next" DockPanel.Dock="Left"/>
        <TextBlock x:Name="PageLabel" VerticalAlignment="Center" Foreground="#A3B7D2"/>
      </DockPanel>
    </Grid>
  </Grid>
</Window>
'@
$reader = New-Object System.Xml.XmlNodeReader ([xml](ConvertTo-ArctaThemedMarkup $markup $palette))
$window = [Windows.Markup.XamlReader]::Load($reader)
$ui = @{}
foreach ($name in 'Choose','Home','Up','Refresh','Search','Crumb','Status','Files','Prev','Next','PageLabel','TreeSearch','Cancel') {
    $ui[$name] = $window.FindName($name)
}
$state = @{
    Root = ''; Relative = ''; Entries = @(); Page = 0; Limited = $false; Skipped = 0
    Pending = $null; Mode = 'Folder'; Query = ''; Total = 0
}
$pageSize = 25
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromMilliseconds(100)

function Set-Controls {
    $ready = ($null -eq $state.Pending) -and ($state.Root -ne '')
    $ui.Choose.IsEnabled = $null -eq $state.Pending
    $ui.Home.IsEnabled = $ready
    $ui.Up.IsEnabled = $ready -and ($state.Relative -ne '')
    $ui.Refresh.IsEnabled = $ready
    $ui.Files.IsEnabled = $ready
    $ui.Search.IsEnabled = $ready
    $ui.TreeSearch.IsEnabled = $ready -and (Test-Path -LiteralPath $searchExe -PathType Leaf)
    $ui.Cancel.IsEnabled = $null -ne $state.Pending
    $ui.TreeSearch.BorderBrush = Get-ArctaBrush $palette.Accent
    if (-not $ready) {
        $ui.Prev.IsEnabled = $false
        $ui.Next.IsEnabled = $false
    }
}
function Render-Listing {
    $filter = if ($state.Mode -eq 'Search') { '' } else { $ui.Search.Text }
    $items = @($state.Entries | Where-Object { $_.name.IndexOf($filter, [StringComparison]::OrdinalIgnoreCase) -ge 0 })
    $pages = [Math]::Max(1, [int][Math]::Ceiling($items.Count / $pageSize))
    $state.Page = [Math]::Min($state.Page, $pages - 1)
    $ui.Files.ItemsSource = @($items | Select-Object -Skip ($state.Page * $pageSize) -First $pageSize)
    $ui.PageLabel.Text = "Page $($state.Page + 1) / $pages"
    $ui.Crumb.Text = if ($state.Relative) { Join-Path $state.Root $state.Relative } else { $state.Root }
    $note = if ($state.Limited -or $state.Skipped) { ' · Partial listing' } else { '' }
    if ($state.Mode -eq 'Search') {
        $ui.Crumb.Text = "Search: $($state.Root)"
        $ui.Status.Text = "Search '$($state.Query)' · $($state.Entries.Count) shown / $($state.Total) found$note · Refresh to browse"
    } else { $ui.Status.Text = "$($items.Count) visible / $($state.Entries.Count) loaded$note" }
    Set-Controls
    $ready = $null -eq $state.Pending -and $state.Root -ne ''
    $ui.Prev.IsEnabled = $ready -and $state.Page -gt 0
    $ui.Next.IsEnabled = $ready -and ($state.Page + 1) -lt $pages
}
function Start-Snapshot([string]$Root, [string]$Relative, [string]$Mode = 'Folder', [string]$Query = '') {
    if ($null -ne $state.Pending) { return }
    if (-not $Root -or $Root.Contains("`n") -or $Root.Contains("`r") -or $Relative.Contains("`n") -or $Relative.Contains("`r")) {
        $ui.Status.Text = 'Invalid folder.'
        return
    }
    $p = New-Object Diagnostics.Process
    try {
        $p.StartInfo.FileName = if ($Mode -eq 'Search') { $searchExe } else { $exe }
        $p.StartInfo.Arguments = '--snapshot'
        $p.StartInfo.WorkingDirectory = $project
        $p.StartInfo.UseShellExecute = $false
        $p.StartInfo.CreateNoWindow = $true
        $p.StartInfo.RedirectStandardInput = $true
        $p.StartInfo.RedirectStandardOutput = $true
        $p.StartInfo.RedirectStandardError = $true
        $utf8 = New-Object Text.UTF8Encoding($false)
        $p.StartInfo.StandardOutputEncoding = $utf8
        $p.StartInfo.StandardErrorEncoding = $utf8
        if (-not $p.Start()) { throw 'Backend failed to start.' }
        $stdout = $p.StandardOutput.ReadToEndAsync()
        $stderr = $p.StandardError.ReadToEndAsync()
        $payload = if ($Mode -eq 'Search') { $Query } else { $Relative }
        $bytes = $utf8.GetBytes($Root + "`n" + $payload + "`n")
        $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
        $p.StandardInput.Close()
        $state.Pending = @{
            Process = $p; Out = $stdout; Err = $stderr; Root = $Root
            Relative = $Relative; Mode = $Mode; Query = $Query; Started = [DateTime]::UtcNow
        }
        $ui.Status.Text = if ($Mode -eq 'Search') { 'Searching selected root…' } else { 'Reading folder metadata…' }
        Set-Controls
        $timer.Start()
    } catch {
        try { if (-not $p.HasExited) { $p.Kill() } } catch {}
        $p.Dispose()
        $state.Pending = $null
        Set-Controls
        $ui.Status.Text = "Could not read folder: $($_.Exception.Message)"
    }
}
$timer.Add_Tick({
    $job = $state.Pending
    if ($null -eq $job) { $timer.Stop(); return }
    $p = $job.Process
    try {
        $limit = if ($job.Mode -eq 'Search') { 20 } else { 15 }
        if (([DateTime]::UtcNow - $job.Started).TotalSeconds -gt $limit) {
            if (-not $p.HasExited) { $p.Kill() }
            throw 'Folder listing timed out.'
        }
        if (-not ($p.HasExited -and $job.Out.IsCompleted -and $job.Err.IsCompleted)) { return }
        if ($p.ExitCode -ne 0) { throw $job.Err.GetAwaiter().GetResult() }
        $data = $job.Out.GetAwaiter().GetResult() | ConvertFrom-Json
        $state.Root = $job.Root
        $state.Relative = $job.Relative
        $state.Mode = $job.Mode
        $state.Query = $job.Query
        $state.Total = if ($job.Mode -eq 'Search') { [int]$data.total } else { @($data.entries).Count }
        $state.Entries = @($data.entries)
        $state.Limited = [bool]$data.limited
        $state.Skipped = [int]$data.skipped
        $state.Page = 0
        $state.Pending = $null
        $timer.Stop()
        $p.Dispose()
        Render-Listing
    } catch {
        $state.Pending = $null
        $timer.Stop()
        $p.Dispose()
        Render-Listing
        $ui.Status.Text = "Listing failed: $($_.Exception.Message)"
    }
})
$ui.Choose.Add_Click({
    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
    $dialog.ShowNewFolderButton = $false
    $dialog.Description = 'Select a local folder for read-only browsing.'
    try {
        if ($dialog.ShowDialog() -eq [Windows.Forms.DialogResult]::OK) {
            $path = $dialog.SelectedPath
            $drive = New-Object IO.DriveInfo([IO.Path]::GetPathRoot($path))
            if ($drive.DriveType -notin @([IO.DriveType]::Fixed, [IO.DriveType]::Removable)) {
                $ui.Status.Text = 'Choose a local fixed or removable drive.'
                return
            }
            Start-Snapshot $path ''
        }
    } finally { $dialog.Dispose() }
})
$ui.Home.Add_Click({ Start-Snapshot $state.Root '' })
$ui.Up.Add_Click({
    if ($state.Relative) {
        $parent = [IO.Path]::GetDirectoryName($state.Relative)
        Start-Snapshot $state.Root $parent
    }
})
$ui.Refresh.Add_Click({ Start-Snapshot $state.Root $state.Relative })
$ui.TreeSearch.Add_Click({
    $query = $ui.Search.Text.Trim()
    if (-not $query -or $query.Contains([char]10) -or $query.Contains([char]13) -or [Text.Encoding]::UTF8.GetByteCount($query) -gt 1024) {
        $ui.Status.Text = 'Enter a search name (up to 1024 UTF-8 bytes).'
        return
    }
    Start-Snapshot $state.Root $state.Relative 'Search' $query
})
$ui.Cancel.Add_Click({
    if ($null -eq $state.Pending) { return }
    $p = $state.Pending.Process
    try {
        if (-not $p.HasExited) { $p.Kill() }
    } catch {
        $ui.Status.Text = 'Cancellation unavailable; waiting for timeout.'
        return
    }
    $timer.Stop()
    $p.Dispose()
    $state.Pending = $null
    Render-Listing
    $ui.Status.Text = 'Cancelled; previous results retained.'
})
$ui.Search.Add_TextChanged({ $state.Page = 0; Render-Listing })
$ui.Prev.Add_Click({ $state.Page = [Math]::Max(0, $state.Page - 1); Render-Listing })
$ui.Next.Add_Click({ $state.Page++; Render-Listing })
$ui.Files.Add_MouseDoubleClick({
    $e = $ui.Files.SelectedItem
    if ($state.Mode -eq 'Folder' -and $null -ne $e -and $e.kind -eq 'Directory') {
        $relative = if ($state.Relative) { Join-Path $state.Relative $e.name } else { $e.name }
        Start-Snapshot $state.Root $relative
    }
})
$window.Add_Closing({
    $timer.Stop()
    if ($null -ne $state.Pending) {
        $p = $state.Pending.Process
        try { if (-not $p.HasExited) { $p.Kill() } } catch {}
        $p.Dispose()
    }
})
Set-Controls
[void]$window.ShowDialog()
