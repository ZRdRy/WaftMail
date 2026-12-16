//! The HTML flavour of the macOS general pasteboard. GPUI's clipboard only carries plain text
//! (with private metadata) and images, but rich paste needs the `public.html` other apps write,
//! and copied text should paste with its formatting into other apps.

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSData, NSString};

    const HTML_TYPE: &str = "public.html";

    fn general() -> Option<Retained<AnyObject>> {
        unsafe { msg_send![class!(NSPasteboard), generalPasteboard] }
    }

    /// The pasteboard's HTML, if it has any.
    pub fn read_html() -> Option<String> {
        let pasteboard = general()?;
        let kind = NSString::from_str(HTML_TYPE);
        let data: Option<Retained<NSData>> = unsafe { msg_send![&*pasteboard, dataForType: &*kind] };
        let bytes = data?.to_vec();
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Adds an HTML flavour to what is on the pasteboard (call right after writing the text).
    pub fn add_html(html: &str) {
        let Some(pasteboard) = general() else { return };
        let kind = NSString::from_str(HTML_TYPE);
        let data = NSData::with_bytes(html.as_bytes());
        let _: bool = unsafe { msg_send![&*pasteboard, setData: &*data, forType: &*kind] };
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn read_html() -> Option<String> {
        None
    }

    pub fn add_html(_html: &str) {}
}

pub use imp::{add_html, read_html};
