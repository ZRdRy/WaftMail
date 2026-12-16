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
# current installer replaces a lower-version test installation with the native updater's arguments
# (waftmail-core's nsis_parameters: /P /UPDATE /R /ARGS …), which must update it in place, leave
# one uninstall entry and both data directories as they were, and start the app again; then the
# uninstaller runs and everything it registered must be gone. Screenshots go to OUT.
param(
    [Parameter(Mandatory = $true)][string]$Installer,
    [Parameter(Mandatory = $true)][string]$OutputDirectory
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This installs the app for the current user: GitHub-hosted runners only.'
}
$Installer = (Resolve-Path -LiteralPath $Installer).Path
$name = [IO.Path]::GetFileName($Installer)
$match = [regex]::Match($name, '^Waft Native_(\d+\.\d+\.\d+)_x64-setup\.exe$')
if (!$match.Success) {
    throw "Only the test flavour (Waft Native_…_x64-setup.exe) is installed on a runner, not $name."
}
$version = $match.Groups[1].Value
$current = [version]$version
$previous = if ($current.Build -gt 0) {
    "$($current.Major).$($current.Minor).$($current.Build - 1)"
} elseif ($current.Minor -gt 0) {
    "$($current.Major).$($current.Minor - 1).0"
} elseif ($current.Major -gt 0) {
    "$($current.Major - 1).0.0"
} else { throw 'No lower test version exists.' }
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
if ((Test-Path -LiteralPath $uninstallKey) -or (Test-Path -LiteralPath $senderClass)) {
    throw 'The test flavour is already registered on this runner.'
}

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

# Timestamped progress with the runner's free memory and disk, streamed as it goes: run 11 lost
# its Windows runner in this step and no log of it was kept (actions run 49288665433).
function Step([string]$Message) {
    $os = Get-CimInstance Win32_OperatingSystem
    $disk = Get-PSDrive -Name ([IO.Path]::GetPathRoot([IO.Path]::GetTempPath()).Substring(0, 1))
    Write-Host ("[{0:HH:mm:ss}] {1} (free memory {2:N1} GB, free disk {3:N1} GB)" -f (Get-Date), $Message,
        ($os.FreePhysicalMemory / 1MB), ($disk.Free / 1GB))
}

# Runs an installer or uninstaller and waits for that process only, at most 5 minutes; on a
# time-out it stops that process (by its id) and fails.
function Invoke-Setup([string]$Label, [string]$File, [string]$Arguments) {
    Step "$Label`: $File $Arguments"
    $setup = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru
    $null = $setup.Handle  # keeps the exit code readable after WaitForExit
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try {
        while (!$setup.WaitForExit(500)) {
            $setup.Refresh()
            if ($setup.HasExited) { break }
            $title = $setup.MainWindowTitle
            if ($Label -eq 'update' -and $title -like '*Installer language') {
                throw 'Passive update blocked on the NSIS language selector.'
            }
            if ($timer.Elapsed.TotalMinutes -ge 5) {
                throw "${Label}: did not finish within 5 minutes. Installer window '$title'."
            }
        }
    } finally {
        if (!$setup.HasExited) {
            $setup.Kill()
            [void]$setup.WaitForExit(10000)
        }
    }
    Step "$Label`: exit code $($setup.ExitCode)"
    return $setup.ExitCode
}

function Wait-Window([string]$Shot, [string[]]$Arguments) {
    $log = Join-Path $OutputDirectory "$Shot.log"
    $errorLog = Join-Path $OutputDirectory "$Shot.stderr.log"
    $launch = @{ FilePath = $binary; PassThru = $true; RedirectStandardOutput = $log; RedirectStandardError = $errorLog }
    if ($Arguments.Count -gt 0) { $launch.ArgumentList = $Arguments }
    Confirm-Window $Shot (Start-Process @launch) $errorLog
}

# Waits for the process's window, takes a screenshot of it, then stops the process.
# Fails rather than let the app starve the runner: at most 4 GB of memory, 200 MB of logs.
function Assert-Bounded([string]$Shot, [Diagnostics.Process]$process, [string]$errorLog, [bool]$Report) {
    $memory = $process.WorkingSet64
    $logs = 0
    foreach ($file in @($errorLog, ($errorLog -replace '\.stderr\.log$', '.log'))) {
        if ($file -and (Test-Path -LiteralPath $file)) { $logs += (Get-Item -LiteralPath $file).Length }
    }
    if ($Report) { Step ("{0}: pid {1}, {2:N0} MB in memory, {3:N1} s of CPU, {4:N0} KB of logs" -f $Shot, $process.Id, ($memory / 1MB), $process.TotalProcessorTime.TotalSeconds, ($logs / 1KB)) }
    if ($memory -gt 4GB) { throw ("{0}: the app uses {1:N1} GB of memory." -f $Shot, ($memory / 1GB)) }
    if ($logs -gt 200MB) { throw ("{0}: the app wrote {1:N0} MB of logs." -f $Shot, ($logs / 1MB)) }
}

function Confirm-Window([string]$Shot, [Diagnostics.Process]$process, [string]$errorLog) {
    Step "${Shot}: waiting for the window of pid $($process.Id)"
    try {
        $hwnd = [IntPtr]::Zero
        for ($i = 0; $i -lt 90; $i++) {
            Start-Sleep -Seconds 1
            $process.Refresh()
            if (!$process.HasExited) { Assert-Bounded $Shot $process $errorLog (($i % 10) -eq 9) }
            if ($process.HasExited) {
                if ($errorLog) { Get-Content -LiteralPath $errorLog -ErrorAction SilentlyContinue | Write-Host }
                throw "${Shot}: the installed app exited (code $($process.ExitCode)) before showing its window."
            }
            if ($process.MainWindowHandle -ne [IntPtr]::Zero -and $process.MainWindowTitle -eq 'Waft') { $hwnd = $process.MainWindowHandle; break }
        }
        if ($hwnd -eq [IntPtr]::Zero) {
            if ($errorLog) { Get-Content -LiteralPath $errorLog -ErrorAction SilentlyContinue | Write-Host }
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
        Assert-Bounded $Shot $process $errorLog $true
        Write-Host "${Shot}: the installed app showed its window (${width}x${height})."
    } finally {
        if (!$process.HasExited) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
            if (!$process.WaitForExit(30000)) { Write-Host "::warning::${Shot}: pid $($process.Id) did not stop within 30 s." }
        }
        Step "${Shot}: stopped pid $($process.Id)"
    }
}

$data = Join-Path ([IO.Path]::GetTempPath()) "waft-native-data-$([guid]::NewGuid().ToString('N'))"
$restartData = $null
$updaterDir = $null
$work = Join-Path $env:RUNNER_TEMP "wu-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
try {
    Step "Building previous test installer $previous for update to $version"
    New-Item -ItemType Directory -Path $work | Out-Null
    $gitBash = Join-Path (Split-Path (Get-Command sh.exe -ErrorAction Stop).Source) 'bash.exe'
    & $gitBash (Join-Path $PSScriptRoot 'previous-windows.sh').Replace('\', '/') $work $version $previous
    if ($LASTEXITCODE -ne 0) { throw 'Could not build previous test installer.' }
    $oldInstaller = Join-Path $work "previous\Waft Native_${previous}_x64-setup.exe"
    if (!(Test-Path -LiteralPath $oldInstaller -PathType Leaf)) { throw "No installer at $oldInstaller" }
    # NSIS wants /D= last, unquoted.
    $code = Invoke-Setup 'install' $oldInstaller "/S /D=$installDir"
    if ($code -ne 0) { throw "Installation failed (exit code $code)." }
    if (!(Test-Path -LiteralPath $binary -PathType Leaf) -or !(Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
        throw 'Installation did not create waftmail-native.exe and uninstall.exe.'
    }
    if ((Get-ItemPropertyValue -LiteralPath $senderClass -Name DisplayName) -ne $product) {
        throw "The installer did not register the notification identity $identifier."
    }
    if (!(Test-Path -LiteralPath $uninstallKey)) { throw "No uninstall entry at $uninstallKey." }
    if ((Get-ItemPropertyValue -LiteralPath $uninstallKey -Name DisplayVersion) -ne $previous) { throw 'Wrong baseline version installed.' }
    # MUI uses HKCU\Software\<manufacturer>\<product>. Read the actual
    # installer's choice after /S, without seeding or dismissing any dialog.
    $publisher = Get-ItemPropertyValue -LiteralPath $uninstallKey -Name Publisher
    $muiKey = "HKCU:\Software\$publisher\$product"
    $muiLanguage = Get-ItemPropertyValue -LiteralPath $muiKey -Name 'Installer Language'
    if ([int]$muiLanguage -le 0) { throw 'Silent installation did not remember the installer language.' }
    Write-Host "Silent install saved MUI language $muiLanguage."
    $oldHash = (Get-FileHash -LiteralPath $binary).Hash
    Write-Host "Uninstall entry: $((Get-ItemProperty -LiteralPath $uninstallKey).DisplayName) $((Get-ItemProperty -LiteralPath $uninstallKey).DisplayVersion)"
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$product.lnk"
    if (Test-Path -LiteralPath $shortcut) { Write-Host "Start menu shortcut: $shortcut" } else { Write-Host "::warning::No Start menu shortcut at $shortcut after a silent install." }
    # Git Bash's sh, with forward slashes, which it reads on every Windows runner.
    $check = (Join-Path $PSScriptRoot '..\ci\check-release-binary.sh').Replace('\', '/')
    Step "checking the installed binary with $((Get-Command sh -ErrorAction Stop).Source)"
    & sh $check --packaged --identity development $binary.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'The installed binary has test features or e2e drivers.' }
    Step "Installed $product into $installDir."

    Wait-Window 'data-dir' @('--data-dir', ('"{0}"' -f $data))
    if (!(Test-Path -LiteralPath (Join-Path $data 'waftmail.sqlite') -PathType Leaf)) { throw 'No database in the --data-dir.' }

    # No arguments: an installed copy of the test flavour keeps its mail in its own folder.
    Wait-Window 'default' @()
    if (!(Test-Path -LiteralPath (Join-Path $defaultData 'waftmail.sqlite') -PathType Leaf)) { throw "No database in $defaultData." }
    if ((Test-Path -LiteralPath $desktopData) -ne $desktopDataBefore) { throw 'The test flavour created the desktop app''s data directory.' }
    Write-Host "Verified the installed copy opens $defaultData and leaves the desktop app's data alone."

    # Distinguish a successful reopen from an app silently replacing its database.
    $probe = @'
import json, pathlib, sqlite3, sys
mode, directory, version = sys.argv[1:]
db = pathlib.Path(directory) / 'waftmail.sqlite'
marker = {'version': version, 'directory': db.parent.name}
with sqlite3.connect(db.as_uri() + '?mode=rw', uri=True) as conn:
    if mode == 'write':
        conn.execute('INSERT INTO kv_settings(key,value_json) VALUES (?,?)', ('ci.windows_upgrade', json.dumps(marker)))
    row = conn.execute("SELECT value_json FROM kv_settings WHERE key='ci.windows_upgrade'").fetchone()
    if not row or json.loads(row[0]) != marker or conn.execute('PRAGMA quick_check').fetchone() != ('ok',):
        raise RuntimeError("test data missing or damaged after " + mode)
'@
    foreach ($dir in @($data, $defaultData)) {
        & python -c $probe write $dir $previous
        if ($LASTEXITCODE -ne 0) { throw 'Could not write the previous version test setting.' }
    }

    # The new installer over the installation, as the native updater runs it (passive, the
    # desktop's installMode): /P /UPDATE, then /R /ARGS to start the app again with its arguments.
    # The restarted copy gets a data directory of its own, so the two above can be compared as
    # the installer left them.
    $snapshot = {
        param([string]$Directory)
        Get-ChildItem -LiteralPath $Directory -Recurse -File -Force | Sort-Object FullName |
            ForEach-Object { "$($_.FullName.Substring($Directory.Length)) $((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash)" }
    }
    $dataBefore = (& $snapshot $data) -join "`n"
    $defaultBefore = (& $snapshot $defaultData) -join "`n"
    $restartData = Join-Path ([IO.Path]::GetTempPath()) "waft-native-restart-$([guid]::NewGuid().ToString('N'))"
    $before = @(Get-Process -Name 'waftmail-native' -ErrorAction SilentlyContinue | ForEach-Object Id)
    # Where and under which name the updater keeps the installer it downloaded
    # (%TEMP%\<Product>-<version>-updater-XXXXXX\<Product>-<version>-installer.exe).
    $updaterDir = Join-Path ([IO.Path]::GetTempPath()) "$product-$version-updater-$([guid]::NewGuid().ToString('N').Substring(0, 6))"
    New-Item -ItemType Directory -Force -Path $updaterDir | Out-Null
    $downloaded = Join-Path $updaterDir "$product-$version-installer.exe"
    $env:WAFT_NSIS_TEST_PACKAGE = $Installer
    $env:WAFT_NSIS_DOWNLOAD = $downloaded
    $env:WAFT_NSIS_VERSION = $version
    $env:WAFT_NSIS_PREVIOUS = $previous
    $env:CARGO_PROFILE_RELEASE_STRIP = 'true'
    Step 'Verify the actual NSIS bytes with a disposable minisign key and the native updater'
    Push-Location -LiteralPath (Join-Path $PSScriptRoot '..\..')
    try {
        & cargo test --release --locked -p waftmail-core --features test-updater --test windows_package_upgrade -- --ignored --exact verify_windows_test_installer --nocapture
    } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $downloaded -PathType Leaf)) {
        throw 'The updater test did not stage and verify the NSIS installer.'
    }
    # Only the installer is waited for (not Start-Process -Wait, which also waits for the app it starts).
    $code = Invoke-Setup 'update' $downloaded "/P /UPDATE /R /ARGS --data-dir `"$restartData`""
    if ($code -ne 0) { throw "The update failed (exit code $code)." }
    if (!(Test-Path -LiteralPath $binary -PathType Leaf) -or !(Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
        throw "The update did not leave waftmail-native.exe and uninstall.exe in $installDir."
    }
    $elsewhere = Join-Path $env:LOCALAPPDATA "$product\waftmail-native.exe"
    if (Test-Path -LiteralPath $elsewhere) { throw "The update installed a second copy at $elsewhere instead of updating $installDir." }
    $uninstallRoots = @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    )
    $entries = @(foreach ($root in $uninstallRoots) {
        Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue | Get-ItemProperty |
            Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq $product }
    })
    if ($entries.Count -ne 1) { throw "After the update there are $($entries.Count) uninstall entries for $product, not one." }
    if ($entries[0].DisplayVersion -ne $version) { throw "Installation did not advance from $previous to $version." }
    if ((Get-ItemPropertyValue -LiteralPath $muiKey -Name 'Installer Language') -ne $muiLanguage) {
        throw 'The passive update lost the installer language.'
    }
    if ((Get-ItemPropertyValue -LiteralPath $senderClass -Name DisplayName) -ne $product) {
        throw "The update lost the notification identity $identifier."
    }
    if ((Get-FileHash -LiteralPath $binary).Hash -eq $oldHash) { throw 'The update did not replace the previous executable.' }
    & sh $check --packaged --identity development $binary.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Updated binary is not a packaged test flavour.' }
    if (((& $snapshot $data) -join "`n") -ne $dataBefore) { throw 'The update changed the --data-dir.' }
    if (((& $snapshot $defaultData) -join "`n") -ne $defaultBefore) { throw "The update changed $defaultData." }
    Step 'update: checked; waiting for the app /R starts'
    $restarted = $null
    for ($i = 0; $i -lt 60 -and !$restarted; $i++) {
        Start-Sleep -Seconds 1
        $restarted = Get-Process -Name 'waftmail-native' -ErrorAction SilentlyContinue |
            Where-Object { $before -notcontains $_.Id -and $_.Path -eq $binary } | Select-Object -First 1
    }
    if (!$restarted) { throw 'The update (/R) did not start the app again.' }
    Confirm-Window 'updated' $restarted ''
    if (!(Test-Path -LiteralPath (Join-Path $restartData 'waftmail.sqlite') -PathType Leaf)) { throw 'The app the update started did not get its /ARGS.' }
    Wait-Window 'updated-same-data' @('--data-dir', ('"{0}"' -f $data))
    Wait-Window 'updated-default' @()
    foreach ($dir in @($data, $defaultData)) {
        & python -c $probe read $dir $previous
        if ($LASTEXITCODE -ne 0) { throw 'The upgraded app did not keep the test setting.' }
    }
    if ((Test-Path -LiteralPath $desktopData) -ne $desktopDataBefore) { throw 'The update touched the desktop data directory.' }
    Write-Host 'Verified the update over the installation: one uninstall entry, data untouched, started again with its arguments and on the same data.'
} finally {
    try {
        # Whatever still runs from the installation (the copy the update started, on a failure):
        # only processes of exactly the installed binary's path.
        Get-Process -Name 'waftmail-native' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $binary } | ForEach-Object {
            Step "stopping pid $($_.Id) ($($_.Path))"
            Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
            if (!$_.WaitForExit(30000)) { throw "The installed application did not stop before uninstall." }
        }
        if (Test-Path -LiteralPath $uninstaller -PathType Leaf) {
            # _?= keeps the uninstaller in place so its exit can be awaited.
            $code = Invoke-Setup 'uninstall' $uninstaller "/S _?=$installDir"
            if ($code -ne 0 -or (Test-Path -LiteralPath $binary)) { throw "Uninstallation failed (exit code $code)." }
            if (Test-Path -LiteralPath $senderClass) { throw 'The uninstaller left the notification identity registered.' }
            if (Test-Path -LiteralPath $uninstallKey) { throw 'The uninstaller left its uninstall entry.' }
            Write-Host "Uninstalled $product."
        }
    } finally {
        Remove-Item -LiteralPath $data, $defaultData, $installDir -Recurse -Force -ErrorAction SilentlyContinue
        if ($restartData) { Remove-Item -LiteralPath $restartData -Recurse -Force -ErrorAction SilentlyContinue }
        if ($updaterDir) { Remove-Item -LiteralPath $updaterDir -Recurse -Force -ErrorAction SilentlyContinue }
        if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
