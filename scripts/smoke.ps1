param([Parameter(Mandatory)][string]$Archive, [switch]$CheckTray)
$ErrorActionPreference = 'Stop'
$folder = Join-Path ([IO.Path]::GetTempPath()) ("DevOrchestrator-" + [guid]::NewGuid())
Expand-Archive -LiteralPath $Archive -DestinationPath $folder
$exe = Join-Path $folder 'dev-orchestrator.exe'
$profileRoot = Join-Path $folder 'empty-profile'
$null = New-Item -ItemType Directory -Path $profileRoot
if (!('OrchestratorWindow' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class OrchestratorWindow {
    public delegate bool Visit(IntPtr window, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumThreadWindows(uint thread, Visit callback, IntPtr state);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int max);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr window);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr handle, int mode);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr handle);
    public static IntPtr Dashboard;
    public static bool Hide() => ShowWindowAsync(Dashboard, 0);
    public static bool TrayClick() => PostMessage(Dashboard, 0x8342, new IntPtr(1), new IntPtr(0x202));
    public static bool Find(uint thread, bool close, bool requireMaximized) {
        bool found = false;
        EnumThreadWindows(thread, (handle, state) => {
            var name = new StringBuilder(256);
            GetWindowText(handle, name, 256);
            if (name.ToString() != "Dev Orchestrator") return true;
            if (requireMaximized && !IsZoomed(handle)) return true;
            Dashboard = handle;
            found = !close || PostMessage(handle, 16, IntPtr.Zero, IntPtr.Zero);
            return false;
        }, IntPtr.Zero);
        return found;
    }
}
'@
}
$savedPath = $env:Path
$savedLocal = $env:LOCALAPPDATA
try {
    $env:Path = "$env:WINDIR\System32;$env:WINDIR"
    $env:LOCALAPPDATA = $profileRoot
    $app = Start-Process -FilePath $exe -WorkingDirectory $folder -WindowStyle Hidden -PassThru
} finally {
    $env:Path = $savedPath
    $env:LOCALAPPDATA = $savedLocal
}
function Find-Window([bool]$Close, [switch]$RequireMaximized) {
    $app.Refresh()
    if ($app.HasExited) { return $false }
    foreach ($thread in $app.Threads) {
        if ([OrchestratorWindow]::Find($thread.Id, $Close, $RequireMaximized.IsPresent)) { return $true }
    }
    return $false
}
try {
    $timeout = [DateTime]::UtcNow.AddSeconds(20)
    while (!(Find-Window $false)) {
        if ($app.HasExited -or [DateTime]::UtcNow -gt $timeout) { throw "Launch failed: $($app.ExitCode)" }
        Start-Sleep -Milliseconds 200
    }
    Start-Sleep -Seconds 2
    $app.Refresh()
    if (!(Test-Path -LiteralPath (Join-Path $profileRoot 'DevOrchestrator'))) { throw 'No application state directory.' }
    if (!$app.Responding -or $app.HasExited) { throw 'Native window is not responding.' }
    if (!(Find-Window $false -RequireMaximized)) { throw 'Native window did not open maximized.' }
    $modules = $app.Modules.ModuleName
    if ($modules -match 'WebView2|node\.dll|bun\.dll') { throw 'Unexpected rendering dependency.' }
    if ($modules -notcontains 'd3d11.dll') { throw 'Direct3D not loaded.' }
    Write-Output "Native window opened maximized from $folder with isolated LOCALAPPDATA and system PATH."
    if ($CheckTray) {
        $dashboard = [OrchestratorWindow]::Dashboard
        if (![OrchestratorWindow]::Hide()) { throw 'Could not hide the smoke test window.' }
        Start-Sleep -Milliseconds 400
        if ([OrchestratorWindow]::IsWindowVisible($dashboard)) { throw 'Test window is still visible.' }
        if (![OrchestratorWindow]::TrayClick()) { throw 'Could not post the tray callback.' }
        $timeout = [DateTime]::UtcNow.AddSeconds(5)
        while (![OrchestratorWindow]::IsWindowVisible($dashboard)) {
            if ($app.HasExited -or [DateTime]::UtcNow -gt $timeout) { throw 'Tray callback did not restore the window.' }
            Start-Sleep -Milliseconds 100
        }
        Write-Output 'Simulated tray click restored the hidden dashboard.'
    }
} finally {
    if (!$app.HasExited) {
        $null = Find-Window $true
        if (!$app.WaitForExit(10000)) {
            $app.Kill()
            throw 'Smoke test window did not close normally.'
        }
    }
}
if ($app.ExitCode -ne 0) { throw "Abnormal exit: $($app.ExitCode)" }
Write-Output 'Native shutdown returned 0.'
