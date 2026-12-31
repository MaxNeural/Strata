# Read-only sampler for the host and installed chat clients. Run in x64
# PowerShell. No UI, client images, window titles, logs or message data.
[CmdletBinding()]
param(
    [ValidateRange(0,86400)][int]$Seconds = 600,
    [ValidateRange(1,60)][int]$Interval = 2,
    [int[]]$ProcessIds = @(),
    [string]$OutputPath = (Join-Path $PSScriptRoot ("strata-memory-{0:yyyyMMdd-HHmmss}.csv" -f (Get-Date)))
)
$ErrorActionPreference = 'Stop'
if (-not [Environment]::Is64BitProcess) { throw 'Use x64 PowerShell.' }
if (-not ('StrataCheck.NativeCounters' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace StrataCheck {
    public static class NativeCounters {
        [StructLayout(LayoutKind.Sequential)]
        public struct Memory {
            public uint Size, Faults;
            public ulong PeakWS, WS, PeakPaged, Paged, PeakNonPaged, NonPaged;
            public ulong PageFile, PeakPageFile, Private, PrivateWS, Shared;
        }
        [StructLayout(LayoutKind.Sequential)]
        private struct Performance {
            public uint Size;
            public ulong Commit, Limit, Peak, Total, Available, Cache, Kernel, Paged, NonPaged, PageSize;
            public uint Handles, Processes, Threads;
        }
        [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint flags, bool inherit, int id);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
        [DllImport("kernel32.dll")] static extern bool K32GetProcessMemoryInfo(IntPtr handle, ref Memory memory, uint size);
        [DllImport("kernel32.dll")] static extern bool K32GetPerformanceInfo(ref Performance data, uint size);
        [DllImport("user32.dll")] static extern uint GetGuiResources(IntPtr handle, uint flag);
        public static double HeadroomMiB() {
            Performance p = new Performance();
            p.Size = (uint)Marshal.SizeOf(p);
            if (!K32GetPerformanceInfo(ref p, p.Size) || p.Limit == 0 || p.PageSize == 0)
                throw new InvalidOperationException("System counters unavailable.");
            return Math.Max(0.0, (double)p.Limit - p.Commit) * p.PageSize / 1048576.0;
        }
        public static double[] Read(int id) {
            IntPtr h = OpenProcess(0x1000, false, id);
            if (h == IntPtr.Zero) return null;
            try {
                Memory m = new Memory();
                uint size = (uint)Marshal.SizeOf(m);
                m.Size = size;
                if (!K32GetProcessMemoryInfo(h, ref m, size) || m.Size != size) return null;
                return new double[]{m.Private / 1048576.0, m.Shared / 1048576.0, m.WS / 1048576.0, GetGuiResources(h,0)};
            } finally { CloseHandle(h); }
        }
    }
}
'@
}
$names = @('Strata','Weixin','WeChat','DingTalk','DingDing','WXWork')
$targets = @(Get-Process | Where-Object {
    # Include a Cargo live-check binary only if explicitly selected by PID.
    ($_.ProcessName -in $names -and (!$ProcessIds.Count -or $_.Id -in $ProcessIds)) -or
    ($_.Id -in $ProcessIds -and $_.ProcessName -match '^Strata-[a-f0-9]{16}$')
})
if (!$targets.Count) { throw 'No matching processes.' }
if ($ProcessIds.Count -and ($ProcessIds | Where-Object { $_ -notin $targets.Id })) {
    throw 'Unknown or missing process. Check the IDs and retry.'
}
$full = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
$stream = [IO.File]::Open($full, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
$writer = [IO.StreamWriter]::new($stream,[Text.UTF8Encoding]::new($false))
$first = @{}
$clock = [Diagnostics.Stopwatch]::StartNew()
$culture = [Globalization.CultureInfo]::InvariantCulture
try {
    $writer.WriteLine('local,elapsed_s,freeCommitMiB,pid,app,privateMiB,sharedMiB,workingMiB,GDI,handles,cpuSeconds')
    for ($target = 0; ; $target = [Math]::Min($Seconds, $target + $Interval)) {
        $delay = [int](1000 * ($target - $clock.Elapsed.TotalSeconds))
        if ($delay -gt 0) { Start-Sleep -Milliseconds $delay }
        $elapsed = $clock.Elapsed.TotalSeconds
        $time = (Get-Date).ToString('HH:mm:ss',$culture)
        $free = [StrataCheck.NativeCounters]::HeadroomMiB()
        $rows = 0
        foreach ($proc in $targets) {
            $proc.Refresh()
            if ($proc.HasExited) { continue }
            $m = [StrataCheck.NativeCounters]::Read($proc.Id)
            if (!$m) { continue }
            try {
                $cpu = $proc.TotalProcessorTime.TotalSeconds
                $handles = $proc.HandleCount
                $name = $proc.ProcessName
            } catch {
                if ($proc.HasExited) { continue }
                throw
            }
            if (!$first.ContainsKey($proc.Id)) { $first[$proc.Id] = $cpu }
            $values = @($time, $elapsed, $free, $proc.Id, $name, $m[0], $m[1], $m[2], $m[3], $handles, ($cpu - $first[$proc.Id]))
            $writer.WriteLine([string]::Format($culture,'{0},{1:F2},{2:F2},{3},{4}.exe,{5:F3},{6:F3},{7:F3},{8},{9},{10:F3}',[object[]]$values))
            $rows++
        }
        $writer.Flush()
        if (!$rows) { throw 'Processes exited or extended memory counters unavailable.' }
        if ($free -lt 2048) { Write-Warning 'Low system commit headroom. Ending measurement.'; break }
        if ($target -ge $Seconds) { break }
    }
} finally {
    $writer.Dispose()
    foreach ($proc in $targets) { $proc.Dispose() }
}
Write-Output $full
