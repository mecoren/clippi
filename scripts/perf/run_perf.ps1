#requires -Version 5.1
<#
.SYNOPSIS
    Run one fixed Clippi UI measurement scenario in a portable directory.

.DESCRIPTION
    Uses a generated database, the portable config in scripts/perf/clippi.toml.template,
    and CLIPPI_FRAME_TRACE. Never reads the user's history database. Raw output
    stays under .out/perf/ and is not committed.

    Supported scenarios: idle, scroll, hover, search, quick.
    Insert/theme are covered by the manual checklist in docs/quality/1000x-acceptance.md.
#>
param(
    [ValidateSet('idle', 'scroll', 'hover', 'search', 'quick')]
    [string]$Scenario = 'idle',
    [int]$Rows = 10000,
    [int]$Seconds = 8,
    [ValidateSet('dark', 'light')]
    [string]$Theme = 'dark',
    [string]$Exe = '',
    [switch]$SkipBuild,
    [switch]$ReuseDb,
    # Passive idle: do not request animation frames, so the app shows its real
    # idle CPU and whether it is still producing frames on its own.
    [switch]$Passive,
    # Startup settle time excluded from the measured trace/CPU window.
    [int]$WarmupSeconds = 4
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$appDir = Join-Path $repo 'apps/desktop-gpui'
if (-not $Exe) { $Exe = Join-Path $appDir 'target/release/clippi.exe' }

if (-not (Get-Command python -ErrorAction SilentlyContinue)) {
    throw 'python is required for the synthetic database and summary'
}

if (-not $SkipBuild) {
    Push-Location $appDir
    try {
        & cargo build --release
        if ($LASTEXITCODE -ne 0) { throw 'cargo build --release failed' }
    }
    finally { Pop-Location }
}
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "clippi.exe not found: $Exe"
}

$runDir = Join-Path $repo (".out/perf/rows-$Rows-$Scenario-$Theme")
if (-not $ReuseDb -and (Test-Path -LiteralPath $runDir)) {
    Remove-Item -LiteralPath $runDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $runDir | Out-Null

$exeDir = Split-Path -Parent ([System.IO.Path]::GetFullPath($Exe))
$db = Join-Path $runDir 'clippi.db'
if (-not (Test-Path -LiteralPath $db)) {
    & python (Join-Path $PSScriptRoot 'seed_db.py') --db $db --rows $Rows | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'seed_db.py failed' }
}

# Portable mode is keyed off clippi.toml next to the executable. The copied
# binary under .out/ cannot be launched from this session, so keep the trusted
# build output as the exe and point db_path at the generated fixture instead.
$config = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'clippi.toml.template') -Raw
$config = $config -replace 'theme = "dark"', "theme = `"$Theme`""
$config = $config -replace 'db_path = ""', ("db_path = `"" + ($db -replace '\\', '/') + "`"")
$hover = if ($Scenario -eq 'hover') { 'true' } else { 'false' }
$config = $config -replace 'preview_hover_enabled = true', "preview_hover_enabled = $hover"
[System.IO.File]::WriteAllText(
    (Join-Path $exeDir 'clippi.toml'),
    $config,
    (New-Object System.Text.UTF8Encoding($false))
)
$appLog = Join-Path $exeDir 'clippi.log'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;

public class PerfWin {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr SetFocus(IntPtr h);
    [DllImport("user32.dll")] static extern bool AttachThreadInput(uint attach, uint attachTo, bool enable);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, int data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }

    public static IntPtr FindMain(uint targetPid, string titlePart) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint pid; GetWindowThreadProcessId(h, out pid);
            if (pid != targetPid || !IsWindowVisible(h)) return true;
            var title = new StringBuilder(256);
            GetWindowTextW(h, title, 256);
            if (title.ToString().IndexOf(titlePart, StringComparison.OrdinalIgnoreCase) >= 0) {
                found = h;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static void Focus(IntPtr h) {
        ShowWindow(h, 9);
        // SetForegroundWindow alone is often refused by the Windows foreground
        // lock; share the current foreground thread's input state briefly so
        // SendKeys reaches this window rather than whichever app had focus.
        uint foregroundPid;
        uint foregroundThread = GetWindowThreadProcessId(GetForegroundWindow(), out foregroundPid);
        uint currentThread = GetCurrentThreadId();
        bool attached = foregroundThread != 0
            && AttachThreadInput(currentThread, foregroundThread, true);
        BringWindowToTop(h);
        SetForegroundWindow(h);
        SetFocus(h);
        if (attached) { AttachThreadInput(currentThread, foregroundThread, false); }
        System.Threading.Thread.Sleep(200);
    }

    public static void MoveCenter(IntPtr h, double fraction) {
        RECT r; GetWindowRect(h, out r);
        int x = r.L + (r.R - r.L) / 2;
        int y = r.T + (int)((r.B - r.T) * fraction);
        SetCursorPos(x, y);
    }

    public static void Wheel(int delta) {
        mouse_event(0x0800, 0, 0, delta, UIntPtr.Zero);
    }

    public static void CtrlKey(byte vk) {
        keybd_event(0x11, 0, 0, UIntPtr.Zero);
        keybd_event(vk, 0, 0, UIntPtr.Zero);
        keybd_event(vk, 0, 2, UIntPtr.Zero);
        keybd_event(0x11, 0, 2, UIntPtr.Zero);
    }
    public static void TypeAscii(string text) {
        foreach (char ch in text.ToLowerInvariant()) {
            byte vk = (byte)ch;
            keybd_event(vk, 0, 0, UIntPtr.Zero);
            keybd_event(vk, 0, 2, UIntPtr.Zero);
            System.Threading.Thread.Sleep(25);
        }
    }
    public static void Backspaces(int count) {
        for (int i = 0; i < count; i++) {
            keybd_event(0x08, 0, 0, UIntPtr.Zero);
            keybd_event(0x08, 0, 2, UIntPtr.Zero);
            System.Threading.Thread.Sleep(25);
        }
    }
}
'@

$trace = Join-Path $runDir ("trace-{0}.log" -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
$previousTrace = $env:CLIPPI_FRAME_TRACE
$previousPassive = $env:CLIPPI_FRAME_TRACE_PASSIVE
New-Item -ItemType File -Path $trace -Force | Out-Null
$env:CLIPPI_FRAME_TRACE = $trace
if ($Passive) { $env:CLIPPI_FRAME_TRACE_PASSIVE = '1' }
else { [Environment]::SetEnvironmentVariable('CLIPPI_FRAME_TRACE_PASSIVE', $null) }

$proc = $null
$traceOffset = 0
try {
    [System.IO.File]::Delete($appLog)
    $proc = Start-Process -FilePath $Exe -WorkingDirectory $runDir -PassThru
    $deadline = (Get-Date).AddSeconds(30)
    $handle = [IntPtr]::Zero
    while ((Get-Date) -lt $deadline) {
        if ($proc.HasExited) { break }
        $handle = [PerfWin]::FindMain([uint32]$proc.Id, 'Clippi')
        if ($handle -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 150
    }
    if ($handle -eq [IntPtr]::Zero) {
        throw "main window not found (log: $appLog)"
    }

    # Wait for the startup pipeline to finish before sampling: the window is
    # created before hotkeys/first-render setup, and measuring during that
    # window would charge startup work to the steady-state scenario.
    $readyDeadline = (Get-Date).AddSeconds(25)
    while ((Get-Date) -lt $readyDeadline) {
        if (Test-Path -LiteralPath $appLog) {
            $tail = Get-Content -LiteralPath $appLog -Tail 30 -ErrorAction SilentlyContinue
            if (($tail -join "`n") -match 'startup: hotkeys ready') { break }
        }
        Start-Sleep -Milliseconds 150
    }
    Start-Sleep -Seconds $WarmupSeconds
    $traceOffset = if (Test-Path -LiteralPath $trace) { (Get-Item -LiteralPath $trace).Length } else { 0 }
    $proc.Refresh()
    $cpuStart = $proc.TotalProcessorTime
    $wallStart = Get-Date

    switch ($Scenario) {
        'idle' {
            Start-Sleep -Seconds $Seconds
        }
        'scroll' {
            [PerfWin]::Focus($handle)
            [PerfWin]::MoveCenter($handle, 0.65)
            $end = (Get-Date).AddSeconds($Seconds)
            $direction = -120
            $tick = 0
            while ((Get-Date) -lt $end) {
                if (($tick % 10) -eq 0) { [PerfWin]::Focus($handle) }
                [PerfWin]::Wheel($direction)
                Start-Sleep -Milliseconds 70
                if ((Get-Random -Maximum 12) -eq 0) { $direction = -$direction }
                $tick++
            }
        }
        'hover' {
            [PerfWin]::Focus($handle)
            $end = (Get-Date).AddSeconds($Seconds)
            $toggle = $false
            while ((Get-Date) -lt $end) {
                [PerfWin]::Focus($handle)
                [PerfWin]::MoveCenter($handle, $(if ($toggle) { 0.42 } else { 0.55 }))
                $toggle = -not $toggle
                Start-Sleep -Milliseconds 600
            }
        }
        'search' {
            [PerfWin]::Focus($handle)
            [PerfWin]::CtrlKey(0x46)
            Start-Sleep -Milliseconds 250
            [PerfWin]::Focus($handle)
            [PerfWin]::TypeAscii('sample')
            Start-Sleep -Milliseconds 400
            [PerfWin]::Focus($handle)
            [PerfWin]::Backspaces(3)
            [PerfWin]::TypeAscii('note')
            Start-Sleep -Milliseconds 400
            [PerfWin]::Focus($handle)
            [PerfWin]::Backspaces(4)
            Start-Sleep -Milliseconds 400
        }
        'quick' {
            [PerfWin]::Focus($handle)
            $end = (Get-Date).AddSeconds($Seconds)
            while ((Get-Date) -lt $end) {
                [System.Windows.Forms.SendKeys]::SendWait('%c')
                Start-Sleep -Milliseconds 700
                [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
                Start-Sleep -Milliseconds 700
            }
        }
    }

    $wallEnd = Get-Date
    $proc.Refresh()
    $cpuEnd = $proc.TotalProcessorTime
    $wallSeconds = ($wallEnd - $wallStart).TotalSeconds
    $cpuSeconds = ($cpuEnd - $cpuStart).TotalSeconds
}
finally {
    if ($proc -and -not $proc.HasExited) {
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        $proc.WaitForExit(3000) | Out-Null
    }
    if ([string]::IsNullOrEmpty($previousTrace)) {
        [Environment]::SetEnvironmentVariable('CLIPPI_FRAME_TRACE', $null)
    } else {
        $env:CLIPPI_FRAME_TRACE = $previousTrace
    }
    if ([string]::IsNullOrEmpty($previousPassive)) {
        [Environment]::SetEnvironmentVariable('CLIPPI_FRAME_TRACE_PASSIVE', $null)
    } else {
        $env:CLIPPI_FRAME_TRACE_PASSIVE = $previousPassive
    }
}

if (-not (Test-Path -LiteralPath $trace)) {
    throw "trace file not written: $trace (log: $appLog)"
}
if (Test-Path -LiteralPath $appLog) {
    Copy-Item -LiteralPath $appLog -Destination (Join-Path $runDir 'clippi.log') -Force
}

$measuredTrace = "$trace.measured"
$bytes = [System.IO.File]::ReadAllBytes($trace)
if ($bytes.Length -le $traceOffset) {
    [System.IO.File]::WriteAllBytes($measuredTrace, [byte[]]@())
} else {
    [System.IO.File]::WriteAllBytes($measuredTrace, $bytes[$traceOffset..($bytes.Length - 1)])
}

$summaryPath = Join-Path $runDir ("summary-{0}.json" -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
& python (Join-Path $PSScriptRoot 'summarize.py') trace `
    --trace $measuredTrace --scenario $Scenario --rows $Rows `
    --wall-seconds $wallSeconds --cpu-seconds $cpuSeconds --out $summaryPath
if ($LASTEXITCODE -ne 0) { throw 'summarize.py failed' }
$summary = Get-Content -LiteralPath $summaryPath -Raw | ConvertFrom-Json
if ($Scenario -in @('scroll', 'hover', 'search') -and $summary.cards_rendered -le 0) {
    throw "scenario '$Scenario' did not change the UI (cards_rendered=0); treating this run as invalid"
}
Write-Host "trace: $trace"
Write-Host "summary: $summaryPath"
