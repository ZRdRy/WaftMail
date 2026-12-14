//! The Quartz, CoreText and AppKit calls the bindings crates don't have.

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{c_char, c_int, c_void};

use core_foundation::array::CFArrayRef;
use core_foundation::base::CFRange;
use core_foundation::data::CFDataRef;
use core_foundation::dictionary::CFDictionaryRef;
use core_foundation::string::CFStringRef;
use core_foundation::url::CFURLRef;
use core_graphics::base::CGFloat;
use core_graphics::geometry::{CGPoint, CGRect};
use core_graphics::sys::{CGColorRef, CGColorSpaceRef, CGContextRef};
use core_text::font::CTFontRef;

/// `CGPDFDocumentRef`.
pub type CGPDFDocumentRef = *mut c_void;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub static kCGPDFContextTitle: CFStringRef;

    pub fn CGPDFContextCreateWithURL(url: CFURLRef, media_box: *const CGRect, auxiliary_info: CFDictionaryRef) -> CGContextRef;
    pub fn CGPDFContextBeginPage(context: CGContextRef, page_info: CFDictionaryRef);
    pub fn CGPDFContextEndPage(context: CGContextRef);
    pub fn CGPDFContextClose(context: CGContextRef);

    pub fn CGPDFDocumentCreateWithURL(url: CFURLRef) -> CGPDFDocumentRef;
    pub fn CGPDFDocumentGetNumberOfPages(document: CGPDFDocumentRef) -> usize;
    pub fn CGPDFDocumentRelease(document: CGPDFDocumentRef);

    pub fn CGContextBeginTransparencyLayer(context: CGContextRef, auxiliary_info: CFDictionaryRef);
    pub fn CGContextEndTransparencyLayer(context: CGContextRef);
    pub fn CGContextSetFillColorWithColor(context: CGContextRef, color: CGColorRef);
    pub fn CGContextSetStrokeColorWithColor(context: CGContextRef, color: CGColorRef);

    /// Not `CGColorCreateSRGB`, which is macOS 10.15's: with the sRGB space it makes the same colour.
    pub fn CGColorCreate(space: CGColorSpaceRef, components: *const CGFloat) -> CGColorRef;
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    /// One descriptor per face of a font file or collection.
    pub fn CTFontManagerCreateFontDescriptorsFromData(data: CFDataRef) -> CFArrayRef;
    pub fn CTFontManagerCreateFontDescriptorsFromURL(url: CFURLRef) -> CFArrayRef;
    /// The font of `current`'s cascade that draws `string` in `range`, for `language` (may be
    /// null).
    pub fn CTFontCreateForStringWithLanguage(current: CTFontRef, string: CFStringRef, range: CFRange, language: CFStringRef) -> CTFontRef;
    pub fn CTFontDrawGlyphs(font: CTFontRef, glyphs: *const u16, positions: *const CGPoint, count: usize, context: CGContextRef);
}

extern "C" {
    pub fn pthread_main_np() -> c_int;

    // src/macos/print_panel.m
    pub fn waft_print_page_setup(out: *mut f64);
    pub fn waft_print_pdf_panel(path: *const c_char, job_title: *const c_char) -> c_int;
}
