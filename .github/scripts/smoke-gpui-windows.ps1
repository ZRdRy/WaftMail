param(
    [Parameter(Mandatory)]
    [string] $BundleDirectory,
    [string] $VisualDirectory,
    [switch] $Inspection
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$installers = @(Get-ChildItem -LiteralPath $BundleDirectory -Filter '*-setup.exe' -File)
if ($installers.Count -ne 1) {
    throw "Expected one NSIS installer in $BundleDirectory."
}

$profileDir = [Environment]::GetFolderPath('ApplicationData')
if ([string]::IsNullOrWhiteSpace($profileDir)) {
    throw 'Windows application data is unavailable.'
}
$database = Join-Path $profileDir 'app.waftmail.desktop\waftmail.sqlite'
if (Test-Path -LiteralPath $database) {
    throw 'Use a clean Windows user profile for the installer smoke test.'
}

$installDir = Join-Path ([IO.Path]::GetTempPath()) "WaftMail-smoke-$([guid]::NewGuid())"
$binary = Join-Path $installDir 'Waft.exe'
$uninstaller = Join-Path $installDir 'uninstall.exe'
$senderClass = 'HKCU:\Software\Classes\AppUserModelId\app.waftmail.desktop'
$installerLanguageKey = 'HKCU:\Software\app.waftmail.desktop'

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or (Get-UICulture).TwoLetterISOLanguageName -ne 'en') {
    throw 'Use a fresh English Windows desktop on GitHub Actions.'
}
if ((Test-Path (Split-Path $database)) -or (Test-Path $senderClass) -or (Test-Path $installerLanguageKey)) {
    throw 'Refusing an existing desktop profile or registration.'
}
$version = (Get-Content -Raw -LiteralPath 'package.json' | ConvertFrom-Json).version
if ($installers[0].Name -cne "Waft_${version}_x64-setup.exe") { throw 'Unexpected production installer name.' }
$signed = Test-Path ($installers[0].FullName + '.sig')
if ($Inspection) {
    if ($signed -or $env:GITHUB_REF -ne 'refs/heads/codex/gpui-acceptance-20261214' -or $env:GITHUB_WORKFLOW -ne 'Native client') {
        throw 'Only the isolated GPUI inspection job may install an unsigned candidate.'
    }
} elseif (!$signed) {
    throw 'Missing updater signature.'
}
[void](New-Item -ItemType Directory -Path $VisualDirectory -Force)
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


function Confirm-Desktop([string]$Label, [string[]]$Options) {
    $app = Get-Process -Name Waft -ErrorAction SilentlyContinue | Where-Object Path -eq $binary
    if (!$app) {
        $app = if ($Options) { Start-Process $binary -ArgumentList $Options -PassThru }
               else { Start-Process $binary -PassThru }
    }
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 250
            $app.Refresh()
            if ($app.HasExited) { throw 'The installed GPUI client exited early.' }
            $ready = $app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Waft' -and
                     (Test-Path -LiteralPath $database -PathType Leaf)
        } until ($ready -or $timer.Elapsed.TotalSeconds -ge 45)
        if (!$ready) { throw 'Missing main window or production database after 45 s.' }
        $hwnd = $app.MainWindowHandle
        [void][WaftPackageWindow]::SetForegroundWindow($hwnd)
        Start-Sleep -Seconds 6
        if (Get-CimInstance Win32_Process -Filter "ParentProcessId = $($app.Id) AND Name = 'msedgewebview2.exe'") {
            throw 'Unexpected WebView2 process under the GPUI client.'
        }
        $bounds = [WaftPackageWindow+Rect]::new()
        if (![WaftPackageWindow]::GetWindowRect($hwnd, [ref]$bounds)) { throw 'Window bounds unavailable.' }
        $width = $bounds.Right - $bounds.Left
        $height = $bounds.Bottom - $bounds.Top
        if ($width -lt 400 -or $height -lt 320) { throw 'Unexpectedly small client window.' }
        $bitmap = [Drawing.Bitmap]::new($width, $height)
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $graphics.CopyFromScreen($bounds.Left, $bounds.Top, 0, 0, $bitmap.Size)
            $colors = [Collections.Generic.HashSet[int]]::new()
            for ($x = 32; $x -lt $width - 32; $x += 9) {
                for ($y = 80; $y -lt $height - 32; $y += 9) {
                    [void]$colors.Add($bitmap.GetPixel($x, $y).ToArgb())
                }
            }
            if ($colors.Count -lt 2) { throw 'The client area is blank.' }
            $bitmap.Save((Join-Path $VisualDirectory "$Label.png"), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $graphics.Dispose(); $bitmap.Dispose() }
        if ($app.HasExited) { throw 'Client exited during the display check.' }
        Write-Host "$Label GPUI window painted (${width}x${height})."
    } finally {
        if (!$app.HasExited) { $app.Kill() }
        if (!$app.WaitForExit(30000)) { throw 'GPUI did not exit.' }
    }
}

try {
    & (Join-Path $PSScriptRoot 'install-windows-in-chinese.ps1') $installers[0].FullName $installDir
    if ((Get-ItemPropertyValue -LiteralPath $senderClass -Name DisplayName) -ne 'Waft' -or
        (Get-ItemPropertyValue -LiteralPath $installerLanguageKey -Name InstallerLanguage) -ne 2052) {
        throw 'Missing notification identity or incorrect first-run language.'
    }
    if (!(Test-Path $binary) -or !(Test-Path $uninstaller)) { throw 'Missing app or uninstaller.' }
    & sh native/scripts/ci/check-release-binary.sh --packaged --identity production $binary.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Invalid GPUI production binary.' }
    & (Join-Path $PSScriptRoot 'check-windows-icons.ps1') -Installer $installers[0].FullName `
        -Executable $binary -VisualDirectory $VisualDirectory
    Confirm-Desktop 'first-run' @()
    $verify = @'
import json, sqlite3, sys
from pathlib import Path
with sqlite3.connect(Path(sys.argv[1]).as_uri() + '?mode=rw', uri=True) as db:
    language = json.loads(db.execute("SELECT value_json FROM kv_settings WHERE key='app_settings'").fetchone()[0])["language"]
    if language != "zh-CN" or db.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
        raise RuntimeError("Unexpected language or database corruption")
    if db.execute("SELECT count(*) FROM messages WHERE account_id='demo-waftmail'").fetchone()[0] < 6:
        raise RuntimeError("The fresh installation lacks the offline starter mailbox")
    if sys.argv[2] == "first":
        db.execute("INSERT INTO kv_settings(key,value_json) VALUES ('release.reopen','true')")
    elif db.execute("SELECT value_json FROM kv_settings WHERE key='release.reopen'").fetchall() != [("true",)]:
        raise RuntimeError("Setting did not survive reopening")
'@
    & python -c $verify $database first
    if ($LASTEXITCODE -ne 0) { throw 'Invalid first-run settings.' }
    foreach ($theme in 'light', 'dark') {
        Confirm-Desktop $theme @('--theme', $theme, '--size', '1280x820')
        Confirm-Desktop "$theme-narrow" @('--theme', $theme, '--size', '963x740')
    }
    & python -c $verify $database reopen
    if ($LASTEXITCODE -ne 0) { throw 'Invalid settings after reopening.' }
} finally {
    Get-Process -Name Waft -ErrorAction SilentlyContinue | Where-Object Path -eq $binary | ForEach-Object {
        $_.Kill()
        if (!$_.WaitForExit(30000)) { throw 'The installed client is still running.' }
    }
    if (Test-Path -LiteralPath $uninstaller -PathType Leaf) {
        # _?= keeps the uninstaller in the test directory so its exit can be awaited.
        $uninstall = Start-Process -FilePath $uninstaller -ArgumentList "/S _?=$installDir" -Wait -PassThru
        if ($uninstall.ExitCode -ne 0 -or (Test-Path -LiteralPath $binary)) {
            throw "Uninstallation failed (exit code $($uninstall.ExitCode))."
        }
        if (Get-ItemPropertyValue -LiteralPath $senderClass -Name DisplayName -ErrorAction SilentlyContinue) {
            throw 'The uninstaller left its notification identity registered.'
        }
        if (Get-ItemPropertyValue -LiteralPath $installerLanguageKey -Name InstallerLanguage -ErrorAction SilentlyContinue) {
            throw 'The uninstaller left its initial language registered.'
        }
        Write-Host 'Waft uninstalled successfully.'
    }
}
