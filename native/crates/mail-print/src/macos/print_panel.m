// The system print panel for a PDF made by this crate, and the page the system prints on.
// Called from Rust on the main thread (src/macos/mod.rs).

#import <AppKit/AppKit.h>
#import <PDFKit/PDFKit.h>

// The shared print info's paper size and margins, in points: width, height, top, right,
// bottom, left.
void waft_print_page_setup(double out[6]) {
    @autoreleasepool {
        NSPrintInfo *info = [NSPrintInfo sharedPrintInfo];
        NSSize paper = info.paperSize;
        out[0] = paper.width;
        out[1] = paper.height;
        out[2] = info.topMargin;
        out[3] = info.rightMargin;
        out[4] = info.bottomMargin;
        out[5] = info.leftMargin;
    }
}

// Shows the print panel for the PDF at `path` (UTF-8), as a sheet on the key (or main) window,
// else as an application-modal panel. Returns 0, or 1 when the file can't be read as a PDF and
// 2 when PDFKit gives no print operation for it.
int waft_print_pdf_panel(const char *path, const char *job_title) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
        PDFDocument *document = [[PDFDocument alloc] initWithURL:url];
        if (document == nil) {
            return 1;
        }
        // Each page of the PDF is a whole sheet with its margins already in it, printed at its
        // own size.
        NSPrintInfo *info = [[NSPrintInfo sharedPrintInfo] copy];
        info.topMargin = 0;
        info.bottomMargin = 0;
        info.leftMargin = 0;
        info.rightMargin = 0;
        NSPrintOperation *operation = [document printOperationForPrintInfo:info
                                                               scalingMode:kPDFPrintPageScaleNone
                                                                autoRotate:YES];
        if (operation == nil) {
            return 2;
        }
        operation.jobTitle = [NSString stringWithUTF8String:job_title];
        operation.showsPrintPanel = YES;
        operation.showsProgressPanel = YES;
        NSWindow *window = NSApp.keyWindow ?: NSApp.mainWindow;
        if (window != nil) {
            [operation runOperationModalForWindow:window delegate:nil didRunSelector:NULL contextInfo:NULL];
        } else {
            [operation runOperation];
        }
        return 0;
    }
}
