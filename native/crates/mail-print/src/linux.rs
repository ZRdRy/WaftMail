//! Linux: the print portal (`org.freedesktop.portal.Print`), as WebKitGTK's print dialog is
//! GTK's: `PreparePrint` shows the system's print dialog and gives back the chosen paper and
//! margins, the mail is laid out on that paper and written as a PDF of page pictures
//! (`image_pdf.rs`, at [`crate::PRINT_DPI`]), and `Print` hands that file to the printer chosen.
//! The portal runs outside the app (the desktop's portal service), so a sandboxed app prints
//! the same way.

use std::path::Path;

use ashpd::desktop::print::{PageSetup as PortalPage, PreparePrintOptions, PrintOptions, PrintProxy, Settings};

use crate::{PageSetup, Printed};

/// What [`print`] did.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Handed to the printer.
    Printed(Printed),
    /// The dialog was cancelled.
    Cancelled,
    /// There is no print portal to show a dialog (why): nothing was written.
    NoPortal(String),
}

/// Shows the print dialog (over the X11 window `parent`, when there is one; on Wayland it is not
/// attached to the app's window), then prints `html` with `title` as the job's name, through
/// the file `pdf` (written here, and left for the portal to read; the caller removes it later).
/// [`Outcome::NoPortal`] when no dialog could be shown.
pub async fn print(html: &str, title: &str, pdf: &Path, parent: Option<u64>) -> Result<Outcome, String> {
    let failed = |e: ashpd::Error| format!("the print portal: {e}");
    let parent = parent.map(|xid| ashpd::WindowIdentifier::from_xid(xid as std::os::raw::c_ulong));
    let proxy = match PrintProxy::new().await {
        Ok(proxy) => proxy,
        Err(e) => return Ok(Outcome::NoPortal(failed(e))),
    };
    let options = PreparePrintOptions::default().set_modal(true);
    let request = match proxy.prepare_print(parent.as_ref(), title, Settings::default(), PortalPage::default(), options).await {
        Ok(request) => request,
        Err(e) => return Ok(Outcome::NoPortal(failed(e))),
    };
    let prepared = match request.response() {
        Ok(prepared) => prepared,
        Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => return Ok(Outcome::Cancelled),
        Err(e) => return Err(failed(e)),
    };
    let setup = page_setup(&prepared.page_setup);
    let printed = crate::write_image_pdf(html, &setup, title, pdf, crate::PRINT_DPI)?;
    let file = std::fs::File::open(pdf).map_err(|e| format!("{}: {e}", pdf.display()))?;
    proxy
        .print(parent.as_ref(), title, &file, PrintOptions::default().set_token(prepared.token).set_modal(true))
        .await
        .map_err(failed)?
        .response()
        .map_err(failed)?;
    Ok(Outcome::Printed(printed))
}

/// The portal's paper (millimetres; turned when landscape) as a [`PageSetup`]; the margins it
/// gives, else [`PageSetup::a4`]'s.
fn page_setup(page: &PortalPage) -> PageSetup {
    let pt = |mm: f64| (mm * 72.0 / 25.4) as f32;
    let a4 = PageSetup::a4();
    let (Some(w), Some(h)) = (page.width.filter(|w| *w > 0.0), page.height.filter(|h| *h > 0.0)) else { return a4 };
    let landscape = matches!(
        page.orientation,
        Some(ashpd::desktop::print::Orientation::Landscape | ashpd::desktop::print::Orientation::ReverseLandscape)
    );
    let (width, height) = if landscape { (pt(h.max(w)), pt(h.min(w))) } else { (pt(w), pt(h)) };
    let margin = |m: Option<f64>, fallback: f32| m.filter(|m| *m >= 0.0).map(pt).unwrap_or(fallback);
    PageSetup {
        width,
        height,
        top: margin(page.margin_top, a4.top),
        right: margin(page.margin_right, a4.right),
        bottom: margin(page.margin_bottom, a4.bottom),
        left: margin(page.margin_left, a4.left),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portals_paper_becomes_points() {
        let a4 = PortalPage::default().set_width(210.0).set_height(297.0).set_margin_top(6.35).set_margin_left(6.35);
        let setup = page_setup(&a4);
        assert!((setup.width - 595.28).abs() < 0.1 && (setup.height - 841.89).abs() < 0.1, "{setup:?}");
        assert!((setup.top - 18.0).abs() < 0.01 && (setup.left - 18.0).abs() < 0.01, "{setup:?}");
        assert_eq!((setup.right, setup.bottom), (PageSetup::a4().right, PageSetup::a4().bottom));
        let turned = page_setup(&a4.set_orientation(ashpd::desktop::print::Orientation::Landscape));
        assert!(turned.width > turned.height, "{turned:?}");
        assert_eq!(page_setup(&PortalPage::default()), PageSetup::a4());
    }
}
