# Starts the release build on the seeded sample mailbox and saves a screenshot of each case, for
# .github/workflows/native.yml. On a hosted runner there is no GPU: Direct3D 11 runs on the
# Microsoft Basic Render Driver (WARP). Everything stays on this machine: a new data directory
# holds only the made-up sample mailbox, whose accounts have no servers, so no mail code runs.
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$Binary = (Resolve-Path -LiteralPath $Binary).Path
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).Path

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WaftSmokeWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][WaftSmokeWindow]::SetProcessDPIAware()

$failed = $false
function Save-Shot([string]$Name, [string[]]$Arguments) {
    $data = Join-Path ([IO.Path]::GetTempPath()) ("waft-smoke-$Name-" + [Guid]::NewGuid().ToString('N'))
    $log = Join-Path $OutputDirectory "$Name.log"
    $errorLog = Join-Path $OutputDirectory "$Name.stderr.log"
    # The hosted runner's screen is 1024x768; Windows keeps a window inside it.
    $allArguments = @('--data-dir', $data, '--seed', '--size', '1000x700') + $Arguments
    $process = Start-Process -FilePath $Binary -ArgumentList $allArguments -PassThru -RedirectStandardOutput $log -RedirectStandardError $errorLog
    $hwnd = [IntPtr]::Zero
    for ($i = 0; $i -lt 90; $i++) {
        Start-Sleep -Seconds 1
        $process.Refresh()
        if ($process.HasExited) {
            Write-Host "::error::${Name}: the app exited (code $($process.ExitCode)) before showing its window"
            Get-Content -LiteralPath $errorLog -ErrorAction SilentlyContinue | Write-Host
            $script:failed = $true
            return
        }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) { $hwnd = $process.MainWindowHandle; break }
    }
    if ($hwnd -eq [IntPtr]::Zero) {
        Write-Host "::error::${Name}: no window within 90 s"
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        Get-Content -LiteralPath $errorLog -ErrorAction SilentlyContinue | Write-Host
        $script:failed = $true
        return
    }
    [void][WaftSmokeWindow]::SetForegroundWindow($hwnd)
    # Time to open the database, lay out the list and the first mail, and run the demo.
    Start-Sleep -Seconds 8
    $bounds = [WaftSmokeWindow+Rect]::new()
    [void][WaftSmokeWindow]::GetWindowRect($hwnd, [ref]$bounds)
    $width = $bounds.Right - $bounds.Left
    $height = $bounds.Bottom - $bounds.Top
    # PrintWindow with PW_RENDERFULLCONTENT (2) reads what DirectComposition shows; the screen
    # copy is kept as well, in case the window's swap chain isn't captured that way.
    foreach ($method in @('window', 'screen')) {
        $bitmap = [Drawing.Bitmap]::new($width, $height, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        try {
            if ($method -eq 'window') {
                $dc = $graphics.GetHdc()
                try { $ok = [WaftSmokeWindow]::PrintWindow($hwnd, $dc, 2) } finally { $graphics.ReleaseHdc($dc) }
                if (!$ok) { Write-Host "${Name}: PrintWindow failed"; continue }
                $path = Join-Path $OutputDirectory "$Name.png"
            } else {
                $graphics.CopyFromScreen($bounds.Left, $bounds.Top, 0, 0, $bitmap.Size)
                $path = Join-Path $OutputDirectory "$Name.screen.png"
            }
            $bitmap.Save($path, [Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $graphics.Dispose()
            $bitmap.Dispose()
        }
    }
    $process.Refresh()
    if ($process.HasExited) {
        Write-Host "::error::${Name}: the app exited while it was shown"
        $script:failed = $true
    } else {
        Stop-Process -Id $process.Id -Force
    }
    Write-Host "${Name}: ${width}x${height} window, log in $Name.log"
}

Save-Shot 'main-window' @()
Save-Shot 'palette' @('--demo', 'palette-command')
Save-Shot 'dark-en' @('--theme', 'dark', '--lang', 'en')
# A text field's and the compose body's menu (WebView2's items, src/text_menu.rs), left open;
# the menu is a window of its own, so it shows in the .screen.png.
Save-Shot 'text-menu' @('--demo', 'text-menu-show')
Save-Shot 'text-menu-rich' @('--theme', 'dark', '--demo', 'text-menu-show-rich')
if ($failed) { exit 1 }
