// The sign-in notch: the desktop's own panel (src-tauri/src/sign_in_notch/notch.m), compiled
// in place so its shape, words, timing and dismissal are the desktop's. `waft_notch_show` is
// what src/system/notch.rs calls. Added here: the panel built for a screen of any size, with
// or without a camera notch, drawn into a PNG, so both layouts can be checked on a Mac
// without a notch.
#include "sign_in_notch/notch.m"

// Builds the open panel as `show_notch` would on a screen `screen_w` x `screen_h` points
// with a notch `notch_w` x `notch_h` (0 x 0: none) and a menu bar `menu_bar` high, and draws
// it at `scale` into `path` (nothing is put on screen). `geometry` receives the panel's frame
// in screen points (x, y, width, height), the action button's frame in panel points, and the
// drawn shape's width and height. Returns false when the PNG could not be written.
bool waft_native_notch_render(const char *path, double screen_w, double screen_h, double notch_w, double notch_h,
                              double menu_bar, double scale, const char *sender, const char *caption,
                              const char *value, const char *payload, const char *action, const char *done,
                              bool opens_link, double *geometry) {
    @autoreleasepool {
        NSRect screen = NSMakeRect(0, 0, screen_w, screen_h);
        WaftNotch *notch = make_notch(screen, notch_w, notch_h, menu_bar, text(sender), text(caption), text(value),
                                      text(payload), text(action), text(done), opens_link);
        WaftNotchPanel *panel = notch.panel;
        // As it is once the spring has settled and the words have faded in.
        notch.content.alphaValue = 1;
        NSRect frame = panel.frame, button = notch.button.frame, box = CGPathGetPathBoundingBox(notch.openPath);
        double out[8] = {NSMinX(frame), NSMinY(frame), NSWidth(frame), NSHeight(frame),
                         NSMinX(button), NSMinY(button), NSWidth(button), NSHeight(button)};
        for (int i = 0; i < 8; i++) geometry[i] = out[i];
        geometry[8] = NSWidth(box);
        geometry[9] = NSHeight(box);

        NSInteger width = (NSInteger)ceil(NSWidth(frame) * scale), height = (NSInteger)ceil(NSHeight(frame) * scale);
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef context = CGBitmapContextCreate(NULL, width, height, 8, 0, space,
                                                     kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(space);
        if (!context) return false;
        // A light screen behind it, and the camera housing itself where there is one.
        CGContextSetRGBFillColor(context, 0.93, 0.93, 0.95, 1);
        CGContextFillRect(context, CGRectMake(0, 0, width, height));
        CGContextScaleCTM(context, scale, scale);
        if (notch_w > 0) {
            CGContextSetRGBFillColor(context, 0, 0, 0, 1);
            CGContextFillRect(context, CGRectMake(NSWidth(frame) / 2 - notch_w / 2, NSHeight(frame) - notch_h, notch_w, notch_h));
        }
        // The layer tree as Core Animation shows it: the shape, then the badge, words and button.
        for (NSView *view in @[notch, notch.content]) {
            view.layer.contentsScale = scale;
            for (NSView *sub in view.subviews) sub.layer.contentsScale = scale;
        }
        [notch layoutSubtreeIfNeeded];
        [notch displayIfNeeded];
        [notch.layer renderInContext:context];
        // Text fields draw into their own context, not their layer: draw the content view's
        // subviews through AppKit on top, where the layer drawing left them out.
        NSGraphicsContext *graphics = [NSGraphicsContext graphicsContextWithCGContext:context flipped:NO];
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = graphics;
        for (NSView *sub in notch.content.subviews) {
            if (![sub isKindOfClass:NSTextField.class]) continue;
            CGContextSaveGState(context);
            CGContextTranslateCTM(context, NSMinX(sub.frame), NSMinY(sub.frame));
            [sub displayRectIgnoringOpacity:sub.bounds inContext:graphics];
            CGContextRestoreGState(context);
        }
        [NSGraphicsContext restoreGraphicsState];
        CGImageRef image = CGBitmapContextCreateImage(context);
        CGContextRelease(context);
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
        CGImageRelease(image);
        NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        panel.contentView = nil;
        return [png writeToFile:[NSString stringWithUTF8String:path] atomically:YES];
    }
}

// Whether a notch panel is on screen now (the demo and its test watch it fold away).
bool waft_native_notch_showing(void) {
    return current != nil && current.panel.isVisible;
}
