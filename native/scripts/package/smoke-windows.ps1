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
# uninstaller runs and everything it registered must be gone. The app runs when the update starts
# and another program reads its file: the installer must end the app and leave the other one alone.
# Before all that, another account installs and updates a copy in Program Files without
# administrator rights, which the installer has to ask for. Screenshots go to OUT.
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
$drawingAssemblies = @(
    [Drawing.Bitmap].Assembly.Location
    [Drawing.Rectangle].Assembly.Location
    Get-ChildItem -Path "$PSHOME/System.Private.Windows*.dll" -File | ForEach-Object FullName
)
Add-Type -ReferencedAssemblies $drawingAssemblies -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
public static class WaftPackageWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref Point origin);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    public static bool Visible(IntPtr hwnd, uint expected) {
        uint pid;
        return GetWindowThreadProcessId(hwnd, out pid) != 0 && pid == expected
               && IsWindowVisible(hwnd) && !IsIconic(hwnd);
    }
    // PrintWindow can block. The worker owns the bitmap and DC until the
    // native call returns, including when the caller has already timed out.
    public static Bitmap Capture(IntPtr hwnd, int width, int height, Rectangle area, int timeout) {
        var task = Task.Run(() => {
            const PixelFormat format = PixelFormat.Format24bppRgb;
            using (var image = new Bitmap(width, height, format)) {
                using (var graphics = Graphics.FromImage(image)) {
                    var dc = graphics.GetHdc();
                    try {
                        if (!PrintWindow(hwnd, dc, 2)) return null; // PW_RENDERFULLCONTENT
                    } finally { graphics.ReleaseHdc(dc); }
                }
                return image.Clone(area, format);
            }
        });
        if (task.Wait(timeout)) return task.Result;
        task.ContinueWith(t => t.Result?.Dispose(), TaskContinuationOptions.OnlyOnRanToCompletion);
        throw new TimeoutException("The window did not finish painting within the capture deadline.");
    }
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

# Another administrator of this runner. Programs of the runner's own account, the built-in
# administrator, have all rights from the start. Those of any other have a standard user's until
# they ask, as on a computer at home, and a hosted runner then gives them without a prompt.
function New-Administrator {
    $name = "waft-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
    $password = ConvertTo-SecureString "Aa1!$([guid]::NewGuid().ToString('N'))" -AsPlainText -Force
    $user = New-LocalUser -Name $name -Password $password
    Add-LocalGroupMember -SID 'S-1-5-32-544' -Member $name
    $account = @{ Name = $name; Sid = $user.SID.Value; Credential = [pscredential]::new("$env:COMPUTERNAME\$name", $password) }
    # Its part of the registry can be read while a program of it runs.
    $account.Session = Start-As $account "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" '-NoProfile -WindowStyle Hidden -Command Start-Sleep 1200'
    return $account
}

function Start-As([hashtable]$Account, [string]$File, [string]$Arguments) {
    Step "as $($Account.Name): $File $Arguments"
    Start-Process -Credential $Account.Credential -LoadUserProfile -WorkingDirectory $env:PUBLIC -FilePath $File -ArgumentList $Arguments -PassThru
}

# A copy in Program Files, installed and updated by programs that have no right to change that
# folder (#153). The installer has to ask for it once, keep its options, and replace that copy.
function Confirm-ProtectedFolder([string]$OldInstaller) {
    $id = [guid]::NewGuid().ToString('N').Substring(0, 8)
    $folder = Join-Path $env:ProgramFiles "WaftNative-smoke-$id"
    $exe = Join-Path $folder 'waftmail-native.exe'
    $restart = Join-Path ([IO.Path]::GetTempPath()) "waft-native-protected-$id"
    # The other account may not read the runner's own folders.
    $shared = Join-Path $env:PUBLIC "waft-smoke-$id"
    # A process that ends while it is looked at has no path any more.
    $setups = { Get-Process | Where-Object { "$($_.Path)".StartsWith("$shared\", [StringComparison]::OrdinalIgnoreCase) } }
    $account = $null
    try {
        New-Item -ItemType Directory -Path $shared | Out-Null
        & icacls.exe $shared /grant '*S-1-1-0:(OI)(CI)F' | Out-Null
        $old = Join-Path $shared 'old-setup.exe'
        $new = Join-Path $shared 'new-setup.exe'
        Copy-Item -LiteralPath $OldInstaller -Destination $old
        Copy-Item -LiteralPath $Installer -Destination $new
        $account = New-Administrator
        $entry = "Registry::HKEY_USERS\$($account.Sid)\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
        $registered = { if (Test-Path -LiteralPath $entry) { Get-ItemPropertyValue -LiteralPath $entry -Name DisplayVersion } }
        # The installer that is started ends at once; the copy it starts with the rights goes on.
        $finish = {
            param([string]$Expected)
            $timer = [Diagnostics.Stopwatch]::StartNew()
            do { Start-Sleep -Milliseconds 500 } while (((& $registered) -ne $Expected -or (& $setups)) -and $timer.Elapsed.TotalMinutes -lt 3)
            if ((& $registered) -ne $Expected -or (& $setups)) { throw "$Expected was not installed in $folder (registered: $(& $registered))." }
        }

        [void](Start-As $account $old "/S /D=$folder")
        & $finish $previous
        if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "The installer left nothing in $folder." }
        $before = (Get-FileHash -LiteralPath $exe).Hash

        $denied = Join-Path $shared 'denied.txt'
        $try = Start-As $account "$env:SystemRoot\System32\cmd.exe" "/c (echo x > `"$folder\probe.txt`") 2>nul || echo denied > `"$denied`""
        if (!$try.WaitForExit(60000) -or !(Test-Path -LiteralPath $denied) -or (Test-Path -LiteralPath (Join-Path $folder 'probe.txt'))) {
            throw 'The account this test updates from can change Program Files.'
        }

        # As the copy started for the rights, and still without them: it stops, and starts no other.
        $refused = Start-As $account $new "/S /UPDATE /ELEVATED=1033 /D=$folder"
        if (!$refused.WaitForExit(60000)) { throw 'Without the rights the installer did not stop.' }
        Start-Sleep -Seconds 3
        if ((& $setups) -or (Get-FileHash -LiteralPath $exe).Hash -ne $before) {
            throw 'Without the rights the installer went on, or started itself again.'
        }

        $running = Start-As $account $exe "--data-dir `"$shared\running`""
        $null = $running.Handle
        Start-Sleep -Seconds 5
        if ($running.HasExited) { throw 'The app in Program Files ended before its update.' }
        [void](Start-As $account $new "/P /UPDATE /R /ARGS --data-dir `"$restart`"")
        & $finish $version
        if (!$running.HasExited) { throw 'The update in Program Files left the old copy running.' }
        if ((Get-FileHash -LiteralPath $exe).Hash -eq $before) { throw "The copy in $folder was not replaced." }
        $accountHome = Get-ItemPropertyValue -LiteralPath "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$($account.Sid)" -Name ProfileImagePath
        $elsewhere = Join-Path $accountHome "AppData\Local\$product\waftmail-native.exe"
        if (Test-Path -LiteralPath $elsewhere) { throw "The update installed a second copy at $elsewhere." }
        $restarted = $null
        for ($i = 0; $i -lt 60 -and !$restarted; $i++) {
            Start-Sleep -Seconds 1
            $restarted = Get-Process -Name 'waftmail-native' -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
        }
        if (!$restarted) { throw 'The update in Program Files did not start the app again.' }
        Confirm-Window 'protected' $restarted ''
        if (!(Test-Path -LiteralPath (Join-Path $restart 'waftmail.sqlite') -PathType Leaf)) { throw 'The app did not get its /ARGS after the elevation.' }
        Write-Host 'Verified the installation and update of a copy in Program Files, both started without administrator rights.'
    } finally {
        & $setups | Stop-Process -Force -ErrorAction SilentlyContinue
        Get-Process -Name 'waftmail-native' -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Stop-Process -Force -ErrorAction SilentlyContinue
        $remove = Join-Path $folder 'uninstall.exe'
        if (Test-Path -LiteralPath $remove -PathType Leaf) { [void](Invoke-Setup 'uninstall from Program Files' $remove "/S _?=$folder") }
        if ($account) {
            Stop-Process -Id $account.Session.Id -Force -ErrorAction SilentlyContinue
            Remove-LocalUser -Name $account.Name -ErrorAction SilentlyContinue
        }
        Remove-Item -LiteralPath $folder, $shared, $restart -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Wait-Window([string]$Shot, [string[]]$Arguments) {
    $log = Join-Path $work "$Shot.log"
    $errorLog = Join-Path $work "$Shot.stderr.log"
    $launch = @{ FilePath = $binary; PassThru = $true; RedirectStandardOutput = $log; RedirectStandardError = $errorLog }
    if ($Arguments.Count -gt 0) { $launch.ArgumentList = $Arguments }
    Confirm-Window $Shot (Start-Process @launch) $errorLog
}

# A program that only reads the given file, as a virus scanner may: nobody can write the file for
# ten seconds, then it lets go and stays.
function Start-Reader([string]$File) {
    $opened = Join-Path $work 'reader-opened'
    $read = "`$f = [IO.File]::Open('$File', 'Open', 'Read', 'Read'); Set-Content '$opened' 1; Start-Sleep 10; `$f.Dispose(); Start-Sleep 1200"
    $reader = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList '-NoProfile', '-Command', "`"$read`"" -WindowStyle Hidden -PassThru
    $null = $reader.Handle
    for ($i = 0; $i -lt 120 -and !(Test-Path -LiteralPath $opened); $i++) { Start-Sleep -Milliseconds 250 }
    if (!(Test-Path -LiteralPath $opened)) { throw "Nobody reads $File." }
    return $reader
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

# No button is pressed on any of these five launches. Both builds use the
# same launch-intro scene. Look for its blue vertical gradient on both sides
# and light envelope in the middle, in either theme. A title or a non-uniform
# desktop behind an unpainted client cannot establish that the app rendered.
function Test-WelcomeFrame([Drawing.Bitmap]$Image) {
    foreach ($fraction in @(0.1, 0.9)) {
        $x = [int]($Image.Width * $fraction)
        $upper = $Image.GetPixel($x, [int]($Image.Height * 0.2))
        $lower = $Image.GetPixel($x, [int]($Image.Height * 0.8))
        foreach ($color in @($upper, $lower)) {
            if ($color.B -le $color.G -or $color.G -le $color.R) { return $false }
        }
        if ($upper.G - $lower.G -lt 12) { return $false }
    }
    $paper = 0
    for ($y = 25; $y -le 48; $y += 2) {
        $color = $Image.GetPixel([int]($Image.Width / 2), [int]($Image.Height * $y / 100))
        if ($color.R -gt 190 -and $color.G -gt 190 -and $color.B -gt 190) { $paper++ }
    }
    return $paper -ge 2
}

function Confirm-Window([string]$Shot, [Diagnostics.Process]$process, [string]$errorLog) {
    Step "${Shot}: waiting for the window of pid $($process.Id)"
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $hwnd = [IntPtr]::Zero
        $consecutive = 0
        $captures = 0
        $mismatches = 0
        $captureAfter = 0
        while ($timer.ElapsedMilliseconds -lt 90000) {
            Start-Sleep -Milliseconds 500
            $process.Refresh()
            if ($process.HasExited) {
                throw "${Shot}: the installed app exited (code $($process.ExitCode)) before showing its window."
            }
            Assert-Bounded $Shot $process $errorLog $false
            $previousFrames = $consecutive
            $consecutive = 0
            $handle = $process.MainWindowHandle
            if ($handle -eq [IntPtr]::Zero -or $process.MainWindowTitle -ne 'Waft' -or
                ![WaftPackageWindow]::Visible($handle, $process.Id)) { continue }
            if ($hwnd -ne $handle) {
                $hwnd = $handle
                [void][WaftPackageWindow]::SetForegroundWindow($hwnd)
                # Keep the original six seconds of observation inside the
                # deadline. A slow first present can still arrive after that.
                $captureAfter = $timer.ElapsedMilliseconds + 6000
                continue
            }
            if ($timer.ElapsedMilliseconds -lt $captureAfter) { continue }
            $bounds = [WaftPackageWindow+Rect]::new()
            $client = [WaftPackageWindow+Rect]::new()
            $origin = [WaftPackageWindow+Point]::new()
            if (![WaftPackageWindow]::GetWindowRect($hwnd, [ref]$bounds) -or
                ![WaftPackageWindow]::GetClientRect($hwnd, [ref]$client) -or
                ![WaftPackageWindow]::ClientToScreen($hwnd, [ref]$origin)) { continue }
            $width = $bounds.Right - $bounds.Left
            $height = $bounds.Bottom - $bounds.Top
            $left = $origin.X - $bounds.Left
            $top = $origin.Y - $bounds.Top
            if ($client.Right -lt 400 -or $client.Bottom -lt 320 -or $left -lt 0 -or $top -lt 0 -or
                $left + $client.Right -gt $width -or $top + $client.Bottom -gt $height) { continue }
            $area = [Drawing.Rectangle]::new($left, $top, $client.Right, $client.Bottom)
            $remaining = 90000 - $timer.ElapsedMilliseconds
            if ($remaining -le 0) { break }
            $captures++
            $frame = [WaftPackageWindow]::Capture($hwnd, $width, $height, $area, $remaining)
            if ($null -eq $frame) { continue }
            try {
                if (!(Test-WelcomeFrame $frame)) { $mismatches++; continue }
                $process.Refresh()
                if ($process.HasExited -or $process.MainWindowHandle -ne $hwnd -or
                    $process.MainWindowTitle -ne 'Waft' -or
                    ![WaftPackageWindow]::Visible($hwnd, $process.Id)) { continue }
                $consecutive = $previousFrames + 1
                if ($consecutive -lt 2) { continue }
                Assert-Bounded $Shot $process $errorLog $true
                if ($timer.ElapsedMilliseconds -ge 90000) { break }
                $frame.Save((Join-Path $OutputDirectory "$Shot.png"), [Drawing.Imaging.ImageFormat]::Png)
                Write-Host "${Shot}: two painted welcome frames ($($frame.Width)x$($frame.Height), $captures captures)."
                return
            } finally { $frame.Dispose() }
        }
        throw "${Shot}: no two consecutive painted welcome frames within 90 s ($captures attempts, $mismatches mismatches)."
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
$runningData = $null
$reader = $null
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
    Confirm-ProtectedFolder $oldInstaller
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
    $runningData = Join-Path ([IO.Path]::GetTempPath()) "waft-native-running-$([guid]::NewGuid().ToString('N'))"
    $running = Start-Process -FilePath $binary -ArgumentList '--data-dir', ('"{0}"' -f $runningData) -PassThru
    $null = $running.Handle
    for ($i = 0; $i -lt 180 -and !$running.HasExited -and $running.MainWindowTitle -ne 'Waft'; $i++) { Start-Sleep -Milliseconds 500; $running.Refresh() }
    if ($running.HasExited -or $running.MainWindowTitle -ne 'Waft') { throw 'The app to be updated did not show its window.' }
    $reader = Start-Reader $binary
    # Only the installer is waited for (not Start-Process -Wait, which also waits for the app it starts).
    $code = Invoke-Setup 'update' $downloaded "/P /UPDATE /R /ARGS --data-dir `"$restartData`""
    if ($code -ne 0) { throw "The update failed (exit code $code)." }
    if (!$running.HasExited) { throw 'The update left the old copy running.' }
    if ($reader.HasExited) { throw 'The update ended a program that only read the app''s file.' }
    Write-Host 'Verified that the update ends the app and leaves a program that reads its file alone.'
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
        if ($reader -and !$reader.HasExited) { $reader.Kill(); [void]$reader.WaitForExit(10000) }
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
        if ($runningData) { Remove-Item -LiteralPath $runningData -Recurse -Force -ErrorAction SilentlyContinue }
        if ($updaterDir) { Remove-Item -LiteralPath $updaterDir -Recurse -Force -ErrorAction SilentlyContinue }
        if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
