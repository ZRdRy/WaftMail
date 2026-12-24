// The sign-in notch: the desktop's own panel (src-tauri/src/sign_in_notch/notch.m), compiled
// in place so its shape, words, timing and dismissal are the desktop's. `waft_notch_show` is
// what src/system calls. Added here: the panel built for a screen of any size, with or
// without a camera notch, measured, or put on this screen as it would be under a notch, so
// both layouts can be checked on a Mac without one.
#include "sign_in_notch/notch.m"

#import <objc/runtime.h>

// `told` runs on the main thread each time 复制 has put a code on the clipboard.
void waft_native_notch_on_copied(void (*told)(void)) {
    code_copied = told;
}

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

bool waft_native_notch_hovered(void) {
    return current.hovered;
}

// ---- For tests/system_e2e.rs: the live panel's button pressed as a click presses it --------

// Clicks the open panel's button (复制 or 打开链接): NSButton's own `performClick:`, which
// sends the button's action to the panel as a mouse click does. False with no panel open.
bool waft_native_notch_click(void) {
    if (current == nil || current.closing || !current.panel.isVisible) return false;
    [current.button performClick:nil];
    return true;
}

// The pointer coming onto the open panel (`inside`) or leaving it, as its tracking area tells
// it: after 复制 neither keeps it any longer (notch.m's kCopiedFor), which the test checks.
void waft_native_notch_hover(bool inside) {
    if (current) {
        NSEvent *e = [NSEvent new];
        inside ? [current mouseEntered:e] : [current mouseExited:e];
    }
}

// The word on the open panel's button (复制, then 已复制), "" with no panel.
const char *waft_native_notch_button_word(void) {
    NSString *word = current.button.text.stringValue;
    return strdup(word ? word.UTF8String : "");
}

// Links the panel opens are written down instead of opened while `capture` is on, so a test
// can press 打开链接 without a browser coming up: NSWorkspace's `openURL:` is swapped for
// one that records, and swapped back when capturing stops.
static NSMutableArray<NSString *> *opened;
static IMP original_open;

static BOOL record_open(id self, SEL _cmd, NSURL *url) {
    (void)self;
    (void)_cmd;
    [opened addObject:url.absoluteString ?: @""];
    return YES;
}

void waft_native_capture_opened_links(bool capture) {
    Method method = class_getInstanceMethod(NSWorkspace.class, @selector(openURL:));
    if (capture && !original_open) {
        opened = [NSMutableArray array];
        original_open = method_setImplementation(method, (IMP)record_open);
    } else if (!capture && original_open) {
        method_setImplementation(method, original_open);
        original_open = NULL;
    }
}

// The links recorded so far, one per line.
const char *waft_native_opened_links(void) {
    return strdup([opened componentsJoinedByString:@"\n"].UTF8String ?: "");
}

// ---- The clipboard, kept around a test that copies -------------------------------------

static NSArray<NSPasteboardItem *> *saved_clipboard;

// Keeps a copy of everything on the general pasteboard, every type of every item.
void waft_native_clipboard_save(void) {
    NSMutableArray<NSPasteboardItem *> *items = [NSMutableArray array];
    for (NSPasteboardItem *item in NSPasteboard.generalPasteboard.pasteboardItems) {
        NSPasteboardItem *copy = [NSPasteboardItem new];
        for (NSPasteboardType type in item.types) {
            NSData *data = [item dataForType:type];
            if (data) [copy setData:data forType:type];
        }
        [items addObject:copy];
    }
    saved_clipboard = items;
}

// Puts back what `waft_native_clipboard_save` kept.
void waft_native_clipboard_restore(void) {
    if (!saved_clipboard) return;
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    [board clearContents];
    if (saved_clipboard.count) [board writeObjects:saved_clipboard];
    saved_clipboard = nil;
}

// The clipboard's text, and " (concealed)" when it is marked for clipboard managers to skip.
const char *waft_native_clipboard_text(void) {
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    NSString *text = [board stringForType:NSPasteboardTypeString] ?: @"";
    BOOL concealed = [board.types containsObject:@"org.nspasteboard.ConcealedType"];
    return strdup([text stringByAppendingString:concealed ? @" (concealed)" : @""].UTF8String);
}
