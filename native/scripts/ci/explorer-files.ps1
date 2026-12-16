# Windows PowerShell -STA. The hosted desktop and its clipboard belong to this one job.
param([Parameter(Mandatory=$true)][string]$Binary)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:WAFT_RUNNER_ENVIRONMENT -ne 'github-hosted' -or ![Environment]::UserInteractive -or [Threading.Thread]::CurrentThread.ApartmentState -ne 'STA') {
    throw 'This UI check needs an interactive disposable hosted runner.'
}
Add-Type -AssemblyName System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class WaftExplorer {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int x, y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr h, int x, int y, int w, int ht, bool repaint);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint which);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);

    public static void Place(IntPtr h, int x) {
        ShowWindow(h, 9);
        if (!MoveWindow(h, x, 50, 870, 760, true)) throw new Exception("Window positioning failed");
        SetForegroundWindow(h);
        Thread.Sleep(400);
    }
    public static bool Hit(IntPtr h, int x, int y) {
        return h != IntPtr.Zero && GetAncestor(WindowFromPoint(new Point {x=x, y=y}), 2) == h;
    }
    static void Check(IntPtr h, int x, int y, string stage) {
        if (!Hit(h, x, y))
            throw new Exception("Wrong window under test pointer at " + stage);
    }
    public static void Move(IntPtr from, int x, int y, IntPtr dest, int dx, int dy) {
        Check(from, x, y, "source before move");
        Check(dest, dx, dy, "destination before move");
        if (!SetCursorPos(x,y)) throw new Exception("No input desktop");
        Thread.Sleep(120);
        Check(from, x, y, "source before press");
        Check(dest, dx, dy, "destination before press");
        mouse_event(2,0,0,0,UIntPtr.Zero);
        try {
            if (dest != from) {
                Thread.Sleep(120);
                for (int i=1;i<=40;i++) {
                    if (!SetCursorPos(x+(dx-x)*i/40, y+(dy-y)*i/40)) throw new Exception("Pointer lost");
                    Thread.Sleep(i==1 ? 180 : 20);
                }
                Thread.Sleep(250);
            }
        } finally { mouse_event(4,0,0,0,UIntPtr.Zero); }
        Thread.Sleep(250);
    }
}
'@
[void][WaftExplorer]::SetProcessDPIAware()

function Wait-ForStage([string]$Label, [scriptblock]$Check) {
    $deadline = [DateTime]::UtcNow.AddSeconds(25)
    do {
        $result = & $Check
        if ($result) {
            Write-Host "[explorer-e2e] $Label"
            return $result
        }
        if ($app.HasExited) { throw "Compose process exited before $Label" }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out waiting for $Label"
}
function Get-FilePoint([string]$Name) {
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($explorerHwnd)
        $condition = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::ListItem)
        foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
            $info = $item.Current
            if (!$info.IsOffscreen -and ($info.Name -eq $Name -or $info.Name -eq [IO.Path]::GetFileNameWithoutExtension($Name))) {
                $rect = $info.BoundingRectangle
                if ($rect.Width -gt 20 -and $rect.Height -gt 5) {
                    return @{ X = [int]($rect.Left + [Math]::Min(40.0, $rect.Width/2)); Y = [int]($rect.Top + $rect.Height/2) }
                }
            }
        }
    } catch [System.Windows.Automation.ElementNotAvailableException] {
        # Explorer is replacing its list while navigating. Reacquire it on the next poll.
        return $null
    }
}

function Find-FileItem([string]$Name, [string]$Stage) {
    # UI Automation may expose the item at its old screen position while
    # Explorer restores its window. Never click that first rectangle blindly.
    $state = @{ Previous = $null; Repositioned = $false }
    Wait-ForStage "Explorer $Stage item stable and hit-tested" {
        $point = Get-FilePoint $Name
        $last = $state.Previous
        $state.Previous = $null
        if (!$point) { return }
        if (![WaftExplorer]::Hit($explorerHwnd, $point.X, $point.Y)) {
            if (!$state.Repositioned) {
                $state.Repositioned = $true
                [WaftExplorer]::Place($explorerHwnd, 20)
            }
            return
        }
        $state.Previous = $point
        if ($last -and $last.X -eq $point.X -and $last.Y -eq $point.Y) { return $point }
    }
}

$work = Join-Path $env:RUNNER_TEMP ("waft-files-" + [guid]::NewGuid())
$folder = Join-Path $work 'Explorer'
$log = Join-Path $work 'out.txt'
$copy = 'copy ' + [char]0x6587 + [char]0x4ef6 + '.txt'
$drop = 'drop ' + [char]0x6587 + [char]0x4ef6 + '.bin'
[void][IO.Directory]::CreateDirectory($folder)
try {
    $copyPath = Join-Path $folder $copy
    $dropPath = Join-Path $folder $drop
    [IO.File]::WriteAllBytes($copyPath, [Text.Encoding]::ASCII.GetBytes('waft-clipboard'))
    [IO.File]::WriteAllBytes($dropPath, [byte[]]([Text.Encoding]::ASCII.GetBytes('waft-drop') + @(0,255)))
    $app = Start-Process -FilePath $Binary -ArgumentList '--lang en --theme light --demo compose:explorer-files' -PassThru -RedirectStandardOutput $log -RedirectStandardError (Join-Path $work 'err.txt')
    # As in smoke-windows.ps1, retain the process handle while the app is
    # alive. Windows PowerShell can otherwise lose ExitCode after WaitForExit.
    $null = $app.Handle
    $compose = Wait-ForStage 'in-memory compose ready' {
        if ((Get-Content $log -Raw) -match '\[explorer-e2e\] ready (\d+)') { return [IntPtr]([long]$Matches[1]) }
    }
    [WaftExplorer]::Place($compose, 960)
    $shell = New-Object -ComObject Shell.Application
    $shell.Explore($folder)
    $explorer = Wait-ForStage 'isolated Explorer folder open' {
        foreach ($w in $shell.Windows()) {
            try { if ($w.Document.Folder.Self.Path -eq $folder) { return $w } } catch {}
        }
    }
    $explorerHwnd = [IntPtr]([long]$explorer.HWND)
    [WaftExplorer]::Place($explorerHwnd, 20)
    $source = Find-FileItem $copy 'copy'
    [WaftExplorer]::Move($explorerHwnd, $source.X, $source.Y, $explorerHwnd, $source.X, $source.Y)
    if ([WaftExplorer]::GetForegroundWindow() -ne $explorerHwnd) { throw 'Explorer did not receive focus' }
    [System.Windows.Forms.SendKeys]::SendWait('^c')
    [void](Wait-ForStage 'Explorer published the selected CF_HDROP' {
        try {
            $files = [System.Windows.Forms.Clipboard]::GetFileDropList()
            return ($files.Count -eq 1 -and $files[0] -eq $copyPath)
        } catch { return $false }
    })
    # Click the middle of the compose body. Keep the two windows side by side.
    [WaftExplorer]::Move($compose, 1395, 430, $compose, 1395, 430)
    if ([WaftExplorer]::GetForegroundWindow() -ne $compose) { throw 'Compose did not receive focus' }
    [System.Windows.Forms.SendKeys]::SendWait('^v')
    [void](Wait-ForStage 'Ctrl+V staged the first file' { (Get-Content $log -Raw) -match '\[explorer-e2e\] paste verified' })

    $source = Find-FileItem $drop 'drop'
    [WaftExplorer]::Move($explorerHwnd, $source.X, $source.Y, $compose, 1395, 430)
    if (!$app.WaitForExit(25000)) { throw 'The Explorer drop did not finish' }
    $app.WaitForExit()
    $proof = '[explorer-e2e] PASS paste=1 drop=1 names=2 contents=2 body=unchanged'
    $code = $app.ExitCode
    $verified = (Get-Content -LiteralPath $log) -ccontains $proof
    $copyRetained = Test-Path -LiteralPath $copyPath -PathType Leaf
    $dropRetained = Test-Path -LiteralPath $dropPath -PathType Leaf
    $status = if ($null -eq $code) { 'unavailable' } else { $code }
    Write-Host "[explorer-e2e] exit=$status proof=$verified copyRetained=$copyRetained dropRetained=$dropRetained"
    if ($null -eq $code) { throw 'Compose exit code unavailable' }
    if ($code -ne 0) { throw 'Compose process failed' }
    if (!$verified) { throw 'Missing attachment and unchanged body proof' }
    if (!$copyRetained -or !$dropRetained) { throw 'Source file was moved' }
    Write-Host $proof
} finally {
    if ($app -and !$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    if ($app) { $app.Dispose() }
    if ($explorer -and $explorer.Document.Folder.Self.Path -eq $folder) { $explorer.Quit() }
    Remove-Item -LiteralPath $work -Recurse -Force
}
