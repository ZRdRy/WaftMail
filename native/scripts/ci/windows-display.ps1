# Sets the hosted Windows runner's screen to a larger resolution for the window tests, for
# .github/workflows/native.yml. The runner's desktop starts at 1024x768, which cannot hold the
# 1280-point-wide window several tests lay out (multiselect_e2e at 1280, run 49206621589).
# Only the throwaway runner's display is changed. Prints the modes the display offers and the
# resolution it ends up with; fails if it is still smaller than asked.
param(
    [int]$Width = 1920,
    [int]$Height = 1080
)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class WaftDisplay {
    // DEVMODEW, with the display half of its first union.
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DevMode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public short dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra;
        public int dmFields;
        public int dmPositionX, dmPositionY, dmDisplayOrientation, dmDisplayFixedOutput;
        public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public short dmLogPixels;
        public int dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency;
        public int dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2;
        public int dmPanningWidth, dmPanningHeight;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern bool EnumDisplaySettingsW(string device, int mode, ref DevMode devMode);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int ChangeDisplaySettingsW(ref DevMode devMode, int flags);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();

    const int CurrentSettings = -1;
    const int PelsWidth = 0x80000, PelsHeight = 0x100000;
    const int UpdateRegistry = 1;

    static DevMode Fresh() {
        var mode = new DevMode();
        mode.dmSize = (short)Marshal.SizeOf(typeof(DevMode));
        return mode;
    }
    public static string Current() {
        SetProcessDPIAware();
        var mode = Fresh();
        if (!EnumDisplaySettingsW(null, CurrentSettings, ref mode)) return "unknown";
        return mode.dmPelsWidth + "x" + mode.dmPelsHeight;
    }
    public static string Modes() {
        var seen = new SortedSet<string>();
        for (int i = 0; ; i++) {
            var mode = Fresh();
            if (!EnumDisplaySettingsW(null, i, ref mode)) break;
            seen.Add(mode.dmPelsWidth.ToString("D5") + "x" + mode.dmPelsHeight);
        }
        var list = new List<string>();
        foreach (var size in seen) list.Add(size.TrimStart('0'));
        return string.Join(" ", list);
    }
    // 0 is DISP_CHANGE_SUCCESSFUL; the others are the DISP_CHANGE_* codes.
    public static int Set(int width, int height) {
        var mode = Fresh();
        if (!EnumDisplaySettingsW(null, CurrentSettings, ref mode)) return -100;
        mode.dmPelsWidth = width;
        mode.dmPelsHeight = height;
        mode.dmFields = PelsWidth | PelsHeight;
        return ChangeDisplaySettingsW(ref mode, UpdateRegistry);
    }
}
'@

Write-Host "display modes: $([WaftDisplay]::Modes())"
Write-Host "before: $([WaftDisplay]::Current())"
$result = [WaftDisplay]::Set($Width, $Height)
Write-Host "ChangeDisplaySettings ${Width}x${Height}: $result"
Start-Sleep -Seconds 2
$now = [WaftDisplay]::Current()
Write-Host "after: $now"
$size = $now -split 'x'
if ($size.Count -ne 2 -or [int]$size[0] -lt $Width -or [int]$size[1] -lt $Height) {
    throw "the screen is $now, not ${Width}x${Height}"
}
