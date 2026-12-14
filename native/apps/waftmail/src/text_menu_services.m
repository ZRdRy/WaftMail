// The Services submenu of a text field's menu (src/text_menu.m), as AppKit adds it to
// WKWebView's: when a context menu opens, AppKit asks the responder chain from the view for a
// requestor of the selection (validRequestorForSendType:returnType:) and lists the services
// that take it. GPUI's view answers none of that, so the view's class gets the three requestor
// methods here, answering with the selection the open menu was made for. A service that
// returns text (Make Upper Case and the like) puts it in place of the selection, through the
// menu's chosen callback (text_menu.rs, services.rs).
//
// WAFT_TEXT_MENU_DUMP=1 writes every context menu as it is shown to stdout and closes it
// (WAFT_TEXT_MENU_DUMP=3: after 3 s, to photograph it), so a capture can set it against WebKit's.
//
// Called from src/text_menu.m and src/text_menu/services.rs on the main thread.
#import <Cocoa/Cocoa.h>
#import <objc/runtime.h>
#include <stdio.h>
#include <stdlib.h>

/// The selection the open menu offers (nil when there's none, or it is a password).
static NSString *gText;
/// Whether a service may put text in place of it.
static BOOL gEditable;
/// While the menu is open: only then is the view a requestor (the app menu's Services stay
/// as they were).
static BOOL gOffering;
/// What the last service gave back.
static NSString *gReturned;
static void (*gReturnedTo)(int tag);
static int gReturnedTag;

static BOOL takesString(NSPasteboardType type)
{
    return [type isEqualToString:NSPasteboardTypeString];
}

static id validRequestor(id self, SEL cmd, NSPasteboardType send, NSPasteboardType back)
{
    if (gOffering && (send || back) && (!send || (takesString(send) && gText.length))
        && (!back || (gEditable && takesString(back))))
        return self;
    IMP inherited = class_getMethodImplementation(NSView.class, cmd);
    return ((id(*)(id, SEL, NSPasteboardType, NSPasteboardType))inherited)(self, cmd, send, back);
}

static BOOL writeSelection(id self, SEL cmd, NSPasteboard *pasteboard, NSArray<NSPasteboardType> *types)
{
    (void)self, (void)cmd;
    if (!gText.length || ![types containsObject:NSPasteboardTypeString])
        return NO;
    [pasteboard clearContents];
    return [pasteboard setString:gText forType:NSPasteboardTypeString];
}

static BOOL readSelection(id self, SEL cmd, NSPasteboard *pasteboard)
{
    (void)self, (void)cmd;
    NSString *text = [pasteboard stringForType:NSPasteboardTypeString];
    if (!gEditable || !text || !gReturnedTo)
        return NO;
    gReturned = [text copy];
    gReturnedTo(gReturnedTag);
    return YES;
}

static void describe(NSMenu *menu, int depth, NSMutableString *out)
{
    for (NSMenuItem *item in menu.itemArray) {
        if (item.isHidden)
            continue;
        for (int i = 0; i < depth; i++)
            [out appendString:@"  "];
        if (item.isSeparatorItem) {
            [out appendString:@"----\n"];
            continue;
        }
        [out appendString:item.title];
        if (!item.isEnabled)
            [out appendString:@" [disabled]"];
        [out appendString:@"\n"];
        // Only the system's own submenus: the rest are the menu as text_menu.rs made it.
        if (item.submenu && depth == 0 && ([item.title isEqualToString:@"Services"] || [item.title isEqualToString:@"AutoFill"])) {
            [item.submenu update];
            describe(item.submenu, depth + 1, out);
        }
    }
}

static void dumpShownMenus(void)
{
    static BOOL watching;
    if (watching || !getenv("WAFT_TEXT_MENU_DUMP"))
        return;
    watching = YES;
    [NSNotificationCenter.defaultCenter addObserverForName:NSMenuDidBeginTrackingNotification
                                                    object:nil
                                                     queue:nil
                                                usingBlock:^(NSNotification *note) {
                                                    NSMenu *menu = note.object;
                                                    if (![menu isKindOfClass:NSMenu.class] || menu.supermenu)
                                                        return;
                                                    NSMutableString *out = [NSMutableString string];
                                                    describe(menu, 0, out);
                                                    printf("[shown-menu] begin\n%s[shown-menu] end\n", out.UTF8String);
                                                    fflush(stdout);
                                                    double open = atof(getenv("WAFT_TEXT_MENU_DUMP"));
                                                    NSTimer *timer = [NSTimer timerWithTimeInterval:open > 0.3 ? open : 0.3
                                                                                            repeats:NO
                                                                                              block:^(NSTimer *_) {
                                                                                                  [menu cancelTracking];
                                                                                              }];
                                                    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
                                                    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSEventTrackingRunLoopMode];
                                                }];
}

/// Before the menu for a selection opens in `view`: `text` (empty: none) goes to the
/// services that take text; with `editable`, what one returns comes back as `tag` through
/// `returned`.
void waft_text_menu_services_offer(void *viewPointer, const char *text, bool editable, int tag, void (*returned)(int tag))
{
    NSView *view = (__bridge NSView *)viewPointer;
    Class cls = object_getClass(view);
    static Class added;
    if (cls && cls != added) {
        class_addMethod(cls, @selector(validRequestorForSendType:returnType:), (IMP)validRequestor, "@@:@@");
        class_addMethod(cls, @selector(writeSelectionToPasteboard:types:), (IMP)writeSelection, "c@:@@");
        class_addMethod(cls, @selector(readSelectionFromPasteboard:), (IMP)readSelection, "c@:@");
        added = cls;
        [NSApp registerServicesMenuSendTypes:@[ NSPasteboardTypeString ] returnTypes:@[ NSPasteboardTypeString ]];
    }
    dumpShownMenus();
    NSString *selection = text ? [NSString stringWithUTF8String:text] : nil;
    gText = selection.length ? selection : nil;
    gEditable = editable;
    gReturnedTo = returned;
    gReturnedTag = tag;
}

/// Around the menu's own loop (text_menu.m): the view is a requestor only while it is open.
void waft_text_menu_services_open(bool open)
{
    gOffering = open;
}

/// The text the last service returned, once (NULL: none); free it with waft_text_menu_free.
char *waft_text_menu_services_returned(void)
{
    NSString *text = gReturned;
    gReturned = nil;
    return text ? strdup(text.UTF8String) : NULL;
}
