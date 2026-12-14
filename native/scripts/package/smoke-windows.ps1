# Installs, starts and uninstalls the native client's NSIS installer made by
# scripts/package/package.sh, as the desktop's .github/scripts/smoke-windows-installer.ps1 does
# with the desktop's. GitHub-hosted runners only, test flavour only.
#
#   pwsh scripts/package/smoke-windows.ps1 -Installer 'Waft Native_<version>_x64-setup.exe' -OutputDirectory OUT
#
# The per-user installation goes into a folder of the runner's temporary directory (/S /D=…);
# the binary, the uninstaller, the uninstall entry and the notification identity the installer
# hook registers are checked; the app is started on a new data directory until its window shows,
# then with no arguments, when an installed copy opens %APPDATA%\app.waft.native; then the
# uninstaller runs and everything it registered must be gone. Screenshots go to OUT.
param(
    [Parameter(Mandatory = $true)][string]$Installer,
    [Parameter(Mandatory = $true)][string]$OutputDirectory
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This installs the app for the current user: GitHub-hosted runners only.'
}
$Installer = (Resolve-Path -LiteralPath $Installer).Path
$name = [IO.Path]::GetFileName($Installer)
if ($name -notlike 'Waft Native_*_x64-setup.exe') {
    throw "Only the test flavour (Waft Native_…_x64-setup.exe) is installed on a runner, not $name."
}
$product = 'Waft Native'
$identifier = 'app.waft.native'
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).Path

$roaming = [Environment]::GetFolderPath('ApplicationData')
$defaultData = Join-Path $roaming $identifier
$desktopData = Join-Path $roaming 'app.waftmail.desktop'
if (Test-Path -LiteralPath $defaultData) { throw "$defaultData exists already; use a fresh runner." }
$desktopDataBefore = Test-Path -LiteralPath $desktopData

$installDir = Join-Path ([IO.Path]::GetTempPath()) "WaftNative-smoke-$([guid]::NewGuid())"
$binary = Join-Path $installDir 'waftmail-native.exe'
$uninstaller = Join-Path $installDir 'uninstall.exe'
$senderClass = "HKCU:\Software\Classes\AppUserModelId\$identifier"
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WaftPackageWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][WaftPackageWindow]::SetProcessDPIAware()

function Wait-Window([string]$Shot, [string[]]$Arguments) {
    $log = Join-Path $OutputDirectory "$Shot.log"
    $errorLog = Join-Path $OutputDirectory "$Shot.stderr.log"
    $launch = @{ FilePath = $binary; PassThru = $true; RedirectStandardOutput = $log; RedirectStandardError = $errorLog }
    if ($Arguments.Count -gt 0) { $launch.ArgumentList = $Arguments }
    $process = Start-Process @launch
    try {
        $hwnd = [IntPtr]::Zero
        for ($i = 0; $i -lt 90; $i++) {
            Start-Sleep -Seconds 1
            $process.Refresh()
            if ($process.HasExited) {
                Get-Content -LiteralPath $errorLog -ErrorAction SilentlyContinue | Write-Host
                throw "${Shot}: the installed app exited (code $($process.ExitCode)) before showing its window."
            }
            if ($process.MainWindowHandle -ne [IntPtr]::Zero -and $process.MainWindowTitle -eq 'Waft') { $hwnd = $process.MainWindowHandle; break }
        }
        if ($hwnd -eq [IntPtr]::Zero) {
            Get-Content -LiteralPath $errorLog -ErrorAction SilentlyContinue | Write-Host
            throw "${Shot}: no window within 90 s."
        }
        [void][WaftPackageWindow]::SetForegroundWindow($hwnd)
        Start-Sleep -Seconds 6
        $bounds = [WaftPackageWindow+Rect]::new()
        [void][WaftPackageWindow]::GetWindowRect($hwnd, [ref]$bounds)
        $width = $bounds.Right - $bounds.Left
        $height = $bounds.Bottom - $bounds.Top
        if ($width -gt 0 -and $height -gt 0) {
            $bitmap = [Drawing.Bitmap]::new($width, $height, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
            $graphics = [Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.CopyFromScreen($bounds.Left, $bounds.Top, 0, 0, $bitmap.Size)
                $bitmap.Save((Join-Path $OutputDirectory "$Shot.png"), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $graphics.Dispose(); $bitmap.Dispose() }
        }
        $process.Refresh()
        if ($process.HasExited) { throw "${Shot}: the installed app exited while it was shown." }
        Write-Host "${Shot}: the installed app showed its window (${width}x${height})."
    } finally {
        if (!$process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
    }
}

$data = Join-Path ([IO.Path]::GetTempPath()) "waft-native-data-$([guid]::NewGuid().ToString('N'))"
try {
    # NSIS wants /D= last, unquoted.
    $install = Start-Process -FilePath $Installer -ArgumentList "/S /D=$installDir" -Wait -PassThru
    if ($install.ExitCode -ne 0) { throw "Installation failed (exit code $($install.ExitCode))." }
    if (!(Test-Path -LiteralPath $binary -PathType Leaf) -or !(Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
        throw 'Installation did not create waftmail-native.exe and uninstall.exe.'
    }
    if ((Get-ItemPropertyValue -LiteralPath $senderClass -Name DisplayName) -ne $product) {
        throw "The installer did not register the notification identity $identifier."
    }
    if (!(Test-Path -LiteralPath $uninstallKey)) { throw "No uninstall entry at $uninstallKey." }
    Write-Host "Uninstall entry: $((Get-ItemProperty -LiteralPath $uninstallKey).DisplayName) $((Get-ItemProperty -LiteralPath $uninstallKey).DisplayVersion)"
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$product.lnk"
    if (Test-Path -LiteralPath $shortcut) { Write-Host "Start menu shortcut: $shortcut" } else { Write-Host "::warning::No Start menu shortcut at $shortcut after a silent install." }
    # Git Bash's sh, with forward slashes, which it reads on every Windows runner.
    $check = (Join-Path $PSScriptRoot '..\ci\check-release-binary.sh').Replace('\', '/')
    & sh $check --packaged --identity development $binary.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'The installed binary has test features or e2e drivers.' }
    Write-Host "Installed $product into $installDir."

    Wait-Window 'data-dir' @('--data-dir', $data)
    if (!(Test-Path -LiteralPath (Join-Path $data 'waftmail.sqlite') -PathType Leaf)) { throw 'No database in the --data-dir.' }

    # No arguments: an installed copy of the test flavour keeps its mail in its own folder.
    Wait-Window 'default' @()
    if (!(Test-Path -LiteralPath (Join-Path $defaultData 'waftmail.sqlite') -PathType Leaf)) { throw "No database in $defaultData." }
    if ((Test-Path -LiteralPath $desktopData) -ne $desktopDataBefore) { throw 'The test flavour created the desktop app''s data directory.' }
    Write-Host "Verified the installed copy opens $defaultData and leaves the desktop app's data alone."
} finally {
    if (Test-Path -LiteralPath $uninstaller -PathType Leaf) {
        # _?= keeps the uninstaller in place so its exit can be awaited.
        $uninstall = Start-Process -FilePath $uninstaller -ArgumentList "/S _?=$installDir" -Wait -PassThru
        if ($uninstall.ExitCode -ne 0 -or (Test-Path -LiteralPath $binary)) { throw "Uninstallation failed (exit code $($uninstall.ExitCode))." }
        if (Test-Path -LiteralPath $senderClass) { throw 'The uninstaller left the notification identity registered.' }
        if (Test-Path -LiteralPath $uninstallKey) { throw 'The uninstaller left its uninstall entry.' }
        Write-Host "Uninstalled $product."
    }
    Remove-Item -LiteralPath $data, $defaultData, $installDir -Recurse -Force -ErrorAction SilentlyContinue
}
