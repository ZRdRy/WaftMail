//! Windows: the system's print dialog (`PrintDlgEx`), then the pages laid out on the chosen
//! printer's paper and sent to it through GDI, as WebView2's `print()` hands a page to the
//! spooler. Each page is drawn as a picture of the whole sheet (`raster.rs`) at the printer's
//! resolution (at most [`crate::PRINT_DPI`]) and stretched onto it in bands.
//!
//! [`print`] does both on a thread of its own, as GPUI shows its own dialogs: the dialog is
//! modal to the app's window, whose thread keeps handling the window's messages meanwhile.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GlobalFree, HWND};
use windows::Win32::Graphics::Gdi::{
    DeleteDC, GetDeviceCaps, SetStretchBltMode, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC,
    HORZRES, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH, SRCCOPY, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Controls::Dialogs::{
    PrintDlgExW, PD_NOCURRENTPAGE, PD_NOPAGENUMS, PD_NOSELECTION, PD_RESULT_PRINT, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE,
    PRINTDLGEXW, START_PAGE_GENERAL,
};

use crate::{Paged, PageSetup, Printed, PRINT_DPI};

/// Shows the print dialog over the window `owner` (an `HWND`), then prints `html` on the
/// printer chosen as the job `title`. `Ok(None)`: the dialog was cancelled. Blocks until the
/// pages are spooled; call it on a thread of its own, not the window's (it sets that thread up
/// for COM, as the dialog needs).
pub fn print(owner: isize, html: &str, title: &str) -> Result<Option<Printed>, String> {
    let apartment = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let printed = match choose_printer(owner) {
        Ok(Some(printer)) => printer.print(html, title).map(Some),
        Ok(None) => Ok(None),
        Err(e) => Err(e),
    };
    if apartment.is_ok() {
        unsafe { CoUninitialize() };
    }
    printed
}

/// The printer the user chose, as a device context (deleted when dropped).
pub struct Printer {
    dc: HDC,
}

// The device context is used by one thread at a time: the one that prints.
unsafe impl Send for Printer {}

impl Drop for Printer {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Shows the system's print dialog over the window `owner` (an `HWND`) and returns the printer
/// chosen, or `None` when the dialog was cancelled. The page range is left out (the pages are
/// known once the mail is laid out on the chosen paper); copies and collation are the
/// driver's. Returns when the dialog closes; see [`print`] for the thread.
pub fn choose_printer(owner: isize) -> Result<Option<Printer>, String> {
    let mut dialog = PRINTDLGEXW {
        lStructSize: std::mem::size_of::<PRINTDLGEXW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION | PD_NOCURRENTPAGE | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        nStartPage: START_PAGE_GENERAL,
        ..Default::default()
    };
    let shown = unsafe { PrintDlgExW(&mut dialog) };
    // The dialog's copies of the printer's settings and names are the caller's to free.
    unsafe {
        if !dialog.hDevMode.is_invalid() {
            let _ = GlobalFree(Some(dialog.hDevMode));
        }
        if !dialog.hDevNames.is_invalid() {
            let _ = GlobalFree(Some(dialog.hDevNames));
        }
    }
    let printer = (!dialog.hDC.is_invalid()).then_some(Printer { dc: dialog.hDC });
    shown.map_err(|e| format!("the print dialog failed: {}", e.message()))?;
    Ok(printer.filter(|_| dialog.dwResultAction == PD_RESULT_PRINT))
}

impl Printer {
    fn caps(&self, index: windows::Win32::Graphics::Gdi::GET_DEVICE_CAPS_INDEX) -> i32 {
        unsafe { GetDeviceCaps(Some(self.dc), index) }
    }

    /// The printer's paper, in points, with [`PageSetup::a4`]'s margins (wider where the
    /// printer can't print as close to the edge).
    pub fn page_setup(&self) -> PageSetup {
        let (dpi_x, dpi_y) = (self.caps(LOGPIXELSX).max(1) as f32, self.caps(LOGPIXELSY).max(1) as f32);
        let (width, height) = (self.caps(PHYSICALWIDTH) as f32, self.caps(PHYSICALHEIGHT) as f32);
        let (left, top) = (self.caps(PHYSICALOFFSETX) as f32, self.caps(PHYSICALOFFSETY) as f32);
        let (right, bottom) = (width - self.caps(HORZRES) as f32 - left, height - self.caps(VERTRES) as f32 - top);
        let pt_x = |v: f32| v / dpi_x * 72.0;
        let pt_y = |v: f32| v / dpi_y * 72.0;
        if width <= 0.0 || height <= 0.0 {
            return PageSetup::a4();
        }
        PageSetup::paper(pt_x(width), pt_y(height), [pt_y(top), pt_x(right), pt_y(bottom), pt_x(left)])
    }

    /// Lays `html` out on the printer's paper and prints it as the job `title`. Takes as long
    /// as laying the mail out plus drawing and spooling its pages; call it off the main thread.
    pub fn print(self, html: &str, title: &str) -> Result<Printed, String> {
        let setup = self.page_setup();
        let paged = Paged::new(html, &setup, crate::Rendering::WEBKIT)?;
        let dpi = (self.caps(LOGPIXELSX).max(72) as f32).min(PRINT_DPI);
        let name: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let doc = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(name.as_ptr()), ..Default::default() };
        if unsafe { StartDocW(self.dc, &doc) } <= 0 {
            return Err("the printer did not take the job".into());
        }
        let printed = self.pages(&paged, &setup, dpi);
        unsafe {
            if printed.is_ok() {
                EndDoc(self.dc);
            } else {
                AbortDoc(self.dc);
            }
        }
        printed.map(|()| paged.printed())
    }

    fn pages(&self, paged: &Paged, setup: &PageSetup, dpi: f32) -> Result<(), String> {
        // The sheet in device units; GDI's origin is the printable area's corner.
        let (sheet_w, sheet_h) = (self.caps(PHYSICALWIDTH), self.caps(PHYSICALHEIGHT));
        let (offset_x, offset_y) = (self.caps(PHYSICALOFFSETX), self.caps(PHYSICALOFFSETY));
        unsafe { SetStretchBltMode(self.dc, HALFTONE) };
        for page in paged.pictures(setup, dpi) {
            let page = page?;
            if unsafe { StartPage(self.dc) } <= 0 {
                return Err("the printer did not take a page".into());
            }
            let (w, h) = (page.width() as i32, page.height() as i32);
            // In bands of rows, which every driver takes.
            const BAND: i32 = 256;
            let mut bgr = Vec::with_capacity(w as usize * BAND as usize * 4);
            let mut y = 0;
            while y < h {
                let rows = BAND.min(h - y);
                bgr.clear();
                let start = (y * w * 4) as usize;
                for p in page.data()[start..start + (rows * w * 4) as usize].chunks_exact(4) {
                    bgr.extend_from_slice(&[p[2], p[1], p[0], 0]);
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        // Top-down rows.
                        biHeight: -rows,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let (top, bottom) = (y as i64 * sheet_h as i64 / h as i64, (y + rows) as i64 * sheet_h as i64 / h as i64);
                let drawn = unsafe {
                    StretchDIBits(
                        self.dc,
                        -offset_x,
                        top as i32 - offset_y,
                        sheet_w,
                        (bottom - top) as i32,
                        0,
                        0,
                        w,
                        rows,
                        Some(bgr.as_ptr() as *const _),
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    )
                };
                if drawn == 0 {
                    return Err("the printer did not take a page's picture".into());
                }
                y += rows;
            }
            if unsafe { EndPage(self.dc) } <= 0 {
                return Err("the printer did not finish a page".into());
            }
        }
        Ok(())
    }
}
