# Summarize only counters produced by Measure-Strata.ps1. Peak, end-point
# changes and repeated full-bitmap-size jumps are separate signals.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$InputPath)
$ErrorActionPreference = 'Stop'
$rows = @(Import-Csv -LiteralPath $InputPath -Encoding utf8)
if (!$rows.Count) { throw 'Empty counter file' }
$inv = [Globalization.CultureInfo]::InvariantCulture
function Read-CounterValue([object]$Number) {
    [double]::Parse([string]$Number, $inv)
}
function Round-Counter([double]$Value) {
    [math]::Round($Value,3)
}
foreach ($group in $rows | Group-Object pid) {
    $samples = @($group.Group)
    $a = $samples[0]
    $b = $samples[-1]
    $high = 0
    $streak = 0
    $maxStreak = 0
    $old = Read-CounterValue $a.sharedMiB
    $previous = Read-CounterValue $a.elapsed_s
    $largestGap = 0
    $maxIncrease = 0
    $minFree = [double]::MaxValue
    $peakPrivate = $peakShared = $peakWorking = $peakGdi = $peakHandles = 0
    foreach ($r in $samples) {
        $now = Read-CounterValue $r.elapsed_s
        if ($now -lt $previous) { throw 'Non-monotonic samples' }
        $largestGap = [math]::Max([double]$largestGap, ($now - $previous))
        $previous = $now
        $value = Read-CounterValue $r.sharedMiB
        $change = $value - $old
        $old = $value
        $maxIncrease = [math]::Max([double]$maxIncrease, $change)
        if ($change -ge 8) {
            $high++
            $streak++
            $maxStreak = [math]::Max($streak, $maxStreak)
        } else { $streak = 0 }
        $minFree = [math]::Min($minFree, (Read-CounterValue $r.freeCommitMiB))
        $peakPrivate = [math]::Max([double]$peakPrivate, (Read-CounterValue $r.privateMiB))
        $peakShared = [math]::Max([double]$peakShared, $value)
        $peakWorking = [math]::Max([double]$peakWorking, (Read-CounterValue $r.workingMiB))
        $peakGdi = [math]::Max([int]$peakGdi, [int]$r.GDI)
        $peakHandles = [math]::Max([int]$peakHandles, [int]$r.handles)
    }
    [pscustomobject]@{
        app=$a.app
        pid=$a.pid
        samples=$samples.Count
        start=$a.local
        end=$b.local
        elapsed_s=Round-Counter ((Read-CounterValue $b.elapsed_s)-(Read-CounterValue $a.elapsed_s))
        maxGap_s=Round-Counter $largestGap
        privateEndMiB=$b.privateMiB
        privatePeakMiB=$peakPrivate
        privateDeltaMiB=Round-Counter ((Read-CounterValue $b.privateMiB)-(Read-CounterValue $a.privateMiB))
        sharedEndMiB=$b.sharedMiB
        sharedPeakMiB=$peakShared
        sharedDeltaMiB=Round-Counter ((Read-CounterValue $b.sharedMiB)-(Read-CounterValue $a.sharedMiB))
        workingEndMiB=$b.workingMiB
        workingPeakMiB=$peakWorking
        maxSharedIncreaseMiB=Round-Counter $maxIncrease
        jumpsOverOrEqual8MiB=$high
        maxConsecutiveJumps=$maxStreak
        gdiEnd=$b.GDI
        gdiDelta=([int]$b.GDI-[int]$a.GDI)
        gdiPeak=$peakGdi
        handlesEnd=$b.handles
        handlesDelta=([int]$b.handles-[int]$a.handles)
        handlesPeak=$peakHandles
        minFreeCommitMiB=$minFree
        cpuSeconds=$b.cpuSeconds
    }
}
