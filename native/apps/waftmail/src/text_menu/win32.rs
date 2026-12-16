//! The field menu on Windows, as a Win32 popup menu: WebView2 draws its own (`webview2_entries`
//! has its items), and this shows the same items, shortcuts and mnemonics in the system's.
//! Only the standard library is used, so the file type-checks on its own for the Windows
//! target.

use std::ffi::c_void;

use super::Entry;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyboardInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}

/// `INPUT` with its keyboard member (the union is as large as its mouse member, which this
/// pads to).
#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    kind: u32,
    key: KeyboardInput,
    _pad: [u8; 8],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(menu: isize, flags: u32, id: usize, item: *const u16) -> i32;
    fn TrackPopupMenuEx(menu: isize, flags: u32, x: i32, y: i32, hwnd: isize, params: *const c_void) -> i32;
    fn DestroyMenu(menu: isize) -> i32;
    fn ClientToScreen(hwnd: isize, point: *mut Point) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn PostMessageW(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> i32;
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

const MF_STRING: u32 = 0x0;
const MF_GRAYED: u32 = 0x1;
const MF_CHECKED: u32 = 0x8;
const MF_POPUP: u32 = 0x10;
const MF_SEPARATOR: u32 = 0x800;
const TPM_RIGHTBUTTON: u32 = 0x2;
const TPM_RETURNCMD: u32 = 0x100;
const WM_NULL: u32 = 0;
const VK_LBUTTON: i32 = 0x01;
const VK_RBUTTON: i32 = 0x02;
const VK_LWIN: u16 = 0x5B;
const VK_OEM_PERIOD: u16 = 0xBE;
const SM_SWAPBUTTON: i32 = 23;
const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_KEYUP: u32 = 0x2;

/// Whether WebView2 speaks Simplified Chinese: the user's display language (it follows the
/// system's, and the app sets none) is zh-CN or zh-SG.
pub fn chinese() -> bool {
    matches!(unsafe { GetUserDefaultUILanguage() }, 0x0804 | 0x1004)
}

/// Whether the secondary button is still down (Chromium opens the menu on Windows when it
/// comes up).
pub fn secondary_down() -> bool {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let key = if swapped { VK_LBUTTON } else { VK_RBUTTON };
    (unsafe { GetAsyncKeyState(key) } as u16 & 0x8000) != 0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Builds `entries` into a popup menu; ids are the commands' tags.
fn build(entries: &[Entry]) -> isize {
    let menu = unsafe { CreatePopupMenu() };
    for entry in entries {
        match entry {
            Entry::Separator => unsafe {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            },
            Entry::Item { title, command, enabled, on } => {
                let flags = MF_STRING | if *enabled { 0 } else { MF_GRAYED } | if *on { MF_CHECKED } else { 0 };
                let text = wide(title);
                unsafe { AppendMenuW(menu, flags, *command as i32 as usize, text.as_ptr()) };
            }
            Entry::Guess { title, index } => {
                let text = wide(title);
                unsafe { AppendMenuW(menu, MF_STRING, (super::GUESS_TAG + *index as i32) as usize, text.as_ptr()) };
            }
            Entry::Menu { title, entries } => {
                let submenu = build(entries);
                let text = wide(title);
                unsafe { AppendMenuW(menu, MF_POPUP, submenu as usize, text.as_ptr()) };
            }
        }
    }
    menu
}

/// Shows the menu at `(x, y)` (the window's client area, physical pixels) and returns the tag
/// of the item chosen, if any. It runs the system's menu loop until the menu closes.
pub fn show(hwnd: isize, x: f32, y: f32, entries: &[Entry]) -> Option<i32> {
    if hwnd == 0 {
        return None;
    }
    let mut at = Point { x: x.round() as i32, y: y.round() as i32 };
    let menu = build(entries);
    let chosen = unsafe {
        ClientToScreen(hwnd, &mut at);
        // The menu closes on a click elsewhere only when its owner is in front (TrackPopupMenu's
        // remarks), and the message after it lets the loop notice the close.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenuEx(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, at.x, at.y, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        // Destroys the submenus too.
        DestroyMenu(menu);
        chosen
    };
    (chosen > 0).then_some(chosen)
}

/// Emoji: the system's emoji panel, as Chromium opens it (`ui::ShowEmojiPanel`: Windows+.).
pub fn emoji_panel() {
    let key = |vk: u16, up: bool| Input {
        kind: INPUT_KEYBOARD,
        key: KeyboardInput { vk, scan: 0, flags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, extra: 0 },
        _pad: [0; 8],
    };
    let inputs = [key(VK_LWIN, false), key(VK_OEM_PERIOD, false), key(VK_OEM_PERIOD, true), key(VK_LWIN, true)];
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<Input>() as i32) };
}
