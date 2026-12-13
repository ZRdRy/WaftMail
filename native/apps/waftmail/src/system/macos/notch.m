// The sign-in notch: the desktop's own panel (src-tauri/src/sign_in_notch/notch.m), compiled
// in place so its shape, words, timing and dismissal are the desktop's. `waft_notch_show` is
// what src/system calls. Added here: the panel built for a screen of any size, with or
// without a camera notch, measured, or put on this screen as it would be under a notch, so
// both layouts can be checked on a Mac without one.
#include "sign_in_notch/notch.m"

// Builds the open panel as `show_notch` would on a screen `screen_w` x `screen_h` points
// with a notch `notch_w` x `notch_h` (0 x 0: none) and a menu bar `menu_bar` high, without
// showing it, and writes where its pieces fall to `geometry`: the panel's frame in screen
// points (x, y, width, height), the action button's frame in panel points, and the open
// shape's width and height.
void waft_native_notch_measure(double screen_w, double screen_h, double notch_w, double notch_h, double menu_bar,
                               const char *sender, const char *caption, const char *value, const char *payload,
                               const char *action, const char *done, bool opens_link, double *geometry) {
    @autoreleasepool {
        WaftNotch *notch = make_notch(NSMakeRect(0, 0, screen_w, screen_h), notch_w, notch_h, menu_bar, text(sender),
                                      text(caption), text(value), text(payload), text(action), text(done), opens_link);
        NSRect frame = notch.panel.frame, button = notch.button.frame, box = CGPathGetPathBoundingBox(notch.openPath);
        double out[10] = {NSMinX(frame), NSMinY(frame), NSWidth(frame), NSHeight(frame), NSMinX(button),
                          NSMinY(button), NSWidth(button), NSHeight(button), NSWidth(box), NSHeight(box)};
        for (int i = 0; i < 10; i++) geometry[i] = out[i];
        notch.panel.contentView = nil;
    }
}

static WaftNotch *pinned;

// Puts the open panel on this Mac's main screen as it would be on a screen with a notch
// `notch_w` x `notch_h` (0 x 0: this screen as it is), settled, without timers, for a
// screenshot. Returns its window number; `waft_native_notch_unpin` takes it away.
long waft_native_notch_pin(double notch_w, double notch_h, const char *sender, const char *caption, const char *value,
                           const char *payload, const char *action, const char *done, bool opens_link) {
    @autoreleasepool {
        NSScreen *screen = NSScreen.mainScreen;
        if (!screen) return 0;
        NSRect frame = screen.frame;
        [pinned.panel orderOut:nil];
        pinned = make_notch(frame, notch_w, notch_h, NSMaxY(frame) - NSMaxY(screen.visibleFrame), text(sender),
                            text(caption), text(value), text(payload), text(action), text(done), opens_link);
        pinned.content.alphaValue = 1;
        [pinned.panel orderFrontRegardless];
        return pinned.panel.windowNumber;
    }
}

void waft_native_notch_unpin(void) {
    [pinned.panel orderOut:nil];
    pinned.panel.contentView = nil;
    pinned = nil;
}

// Whether a notch panel is on screen now (the demo and its test watch it fold away).
bool waft_native_notch_showing(void) {
    return current != nil && current.panel.isVisible;
}
