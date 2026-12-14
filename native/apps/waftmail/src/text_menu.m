// The menu a secondary click opens on a text field (src/text_menu.rs builds its items as
// WebKit's WKWebView builds them): an NSMenu at the pointer, and the system services its
// items call as WebKit calls them (Source/WebKit/UIProcess/mac/WebPageProxyMac.mm): Look Up,
// Search with … (NSPerformService on a private pasteboard), Share… (AppKit's standard share
// item), speech (NSApp's), the spelling, substitutions, font and colour panels.
//
// Called from src/text_menu.rs on the main thread.
#import <Cocoa/Cocoa.h>

typedef void (*WaftTextMenuChosen)(int tag);

@interface WaftTextMenuTarget : NSObject
@property (nonatomic) WaftTextMenuChosen chosen;
@end

@implementation WaftTextMenuTarget
- (void)choose:(NSMenuItem *)item
{
    if (self.chosen)
        self.chosen((int)item.tag);
}
@end

/// The tag text_menu.rs gives Share… (`Command::Share`).
static const NSInteger kShareTag = 36;

static WaftTextMenuTarget *gTarget;

static NSPoint viewPoint(NSView *view, double x, double y)
{
    return NSMakePoint(x, [view isFlipped] ? y : NSHeight(view.bounds) - y);
}

static NSRect viewRect(NSView *view, double x, double y, double w, double h)
{
    return NSMakeRect(x, [view isFlipped] ? y : NSHeight(view.bounds) - y - h, w, h);
}

static NSString *string(const char *text)
{
    return text ? ([NSString stringWithUTF8String:text] ?: @"") : @"";
}

/// The menu from the spec text_menu.rs writes: `I tag enabled on title`, `S`, `M title` … `E`.
static NSMenu *buildMenu(NSString *spec, NSString *shareText, WaftTextMenuTarget *target)
{
    NSMenu *root = [[NSMenu alloc] initWithTitle:@""];
    root.autoenablesItems = NO;
    NSMutableArray<NSMenu *> *stack = [NSMutableArray arrayWithObject:root];
    for (NSString *line in [spec componentsSeparatedByString:@"\n"]) {
        if (line.length == 0)
            continue;
        NSArray<NSString *> *fields = [line componentsSeparatedByString:@"\t"];
        NSMenu *menu = stack.lastObject;
        unichar kind = [line characterAtIndex:0];
        if (kind == 'S') {
            [menu addItem:[NSMenuItem separatorItem]];
        } else if (kind == 'I' && fields.count >= 5) {
            NSInteger tag = fields[1].integerValue;
            NSMenuItem *item = nil;
            if (tag == kShareTag && shareText.length) {
                if (@available(macOS 13.0, *))
                    item = [[[NSSharingServicePicker alloc] initWithItems:@[ shareText ]] standardShareMenuItem];
            }
            if (!item) {
                item = [[NSMenuItem alloc] initWithTitle:fields[4] action:@selector(choose:) keyEquivalent:@""];
                item.target = target;
            }
            item.tag = tag;
            item.enabled = fields[2].intValue != 0;
            item.state = fields[3].intValue ? NSControlStateValueOn : NSControlStateValueOff;
            [menu addItem:item];
        } else if (kind == 'M' && fields.count >= 2) {
            NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:fields[1] action:nil keyEquivalent:@""];
            NSMenu *submenu = [[NSMenu alloc] initWithTitle:fields[1]];
            submenu.autoenablesItems = NO;
            item.submenu = submenu;
            [menu addItem:item];
            [stack addObject:submenu];
        } else if (kind == 'E' && stack.count > 1) {
            [stack removeLastObject];
        }
    }
    return root;
}

static void describeMenu(NSMenu *menu, NSUInteger depth, NSMutableString *out)
{
    for (NSMenuItem *item in menu.itemArray) {
        for (NSUInteger i = 0; i < depth; i++)
            [out appendString:@"  "];
        if (item.isSeparatorItem) {
            [out appendString:@"----\n"];
            continue;
        }
        [out appendString:item.title];
        if (!item.isEnabled)
            [out appendString:@" [disabled]"];
        if (item.state == NSControlStateValueOn)
            [out appendString:@" [on]"];
        [out appendString:@"\n"];
        if (item.submenu)
            describeMenu(item.submenu, depth + 1, out);
    }
}

static NSMenuItem *itemAtPath(NSMenu *menu, NSString *path)
{
    NSArray<NSString *> *parts = [path componentsSeparatedByString:@"/"];
    NSMenuItem *found = nil;
    for (NSString *part in parts) {
        found = nil;
        for (NSMenuItem *item in menu.itemArray) {
            if ([item.title isEqualToString:part]) {
                found = item;
                break;
            }
        }
        if (!found)
            return nil;
        menu = found.submenu;
    }
    return found;
}

/// Opens the menu at (x, y) in the view's top-left points. With `choose`, makes it without
/// showing it, chooses the item at that title path and returns the menu written out.
char *waft_text_menu_show(void *viewPointer, double x, double y, const char *spec, const char *shareText, const char *choose, WaftTextMenuChosen chosen)
{
    NSView *view = (__bridge NSView *)viewPointer;
    if (!gTarget)
        gTarget = [WaftTextMenuTarget new];
    gTarget.chosen = chosen;
    NSMenu *menu = buildMenu(string(spec), string(shareText), gTarget);
    if (choose) {
        NSMutableString *out = [NSMutableString string];
        describeMenu(menu, 0, out);
        NSMenuItem *item = itemAtPath(menu, string(choose));
        if (item && item.isEnabled && item.action == @selector(choose:)) {
            [gTarget choose:item];
        } else if (item && item.isEnabled && item.tag == kShareTag && view.window) {
            // AppKit's own Share… item, which places its picker by the open menu: open the
            // menu for real and, from inside its loop, close it and perform the item, as a
            // click on it does (waft_text_menu_popovers then finds the picker).
            NSPoint at = [view convertPoint:viewPoint(view, x, y) toView:nil];
            NSInteger windowNumber = view.window.windowNumber;
            NSMenu *owner = item.menu;
            NSInteger index = [owner indexOfItem:item];
            dispatch_async(dispatch_get_main_queue(), ^{
                NSTimer *timer = [NSTimer timerWithTimeInterval:0.3
                                                        repeats:NO
                                                          block:^(NSTimer *_) {
                                                              [menu cancelTracking];
                                                              [owner performActionForItemAtIndex:index];
                                                          }];
                [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSEventTrackingRunLoopMode];
                NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                                    location:at
                                               modifierFlags:0
                                                   timestamp:NSProcessInfo.processInfo.systemUptime
                                                windowNumber:windowNumber
                                                     context:nil
                                                 eventNumber:0
                                                  clickCount:1
                                                    pressure:1];
                [NSMenu popUpContextMenu:menu withEvent:event forView:view];
            });
        } else {
            [out appendFormat:@"(not chosen: %s)\n", choose];
        }
        return strdup(out.UTF8String);
    }
    if (!view.window)
        return NULL;
    NSPoint at = [view convertPoint:viewPoint(view, x, y) toView:nil];
    NSInteger windowNumber = view.window.windowNumber;
    // After the click's handling has returned: the menu runs its own loop.
    dispatch_async(dispatch_get_main_queue(), ^{
        NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                            location:at
                                       modifierFlags:0
                                           timestamp:NSProcessInfo.processInfo.systemUptime
                                        windowNumber:windowNumber
                                             context:nil
                                         eventNumber:0
                                          clickCount:1
                                            pressure:1];
        [NSMenu popUpContextMenu:menu withEvent:event forView:view];
    });
    return NULL;
}

void waft_text_menu_free(char *text)
{
    free(text);
}

/// How many popovers (the share picker is one) the app shows; with `close`, closes them.
int waft_text_menu_popovers(int close)
{
    int shown = 0;
    for (NSWindow *window in NSApp.windows) {
        if (!window.isVisible || ![NSStringFromClass([window class]) containsString:@"Popover"])
            continue;
        shown++;
        if (close)
            [window close];
    }
    return shown;
}

/// The search engine WebKit names in Search with … : the one AppKit's text menu searches with.
char *waft_text_menu_search_engine(void)
{
    static NSString *engine;
    if (!engine) {
        engine = @"Google";
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(-10000, -10000, 200, 40)
                                                       styleMask:NSWindowStyleMaskBorderless
                                                         backing:NSBackingStoreBuffered
                                                           defer:YES];
        window.releasedWhenClosed = NO;
        NSTextView *probe = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 200, 40)];
        window.contentView = probe;
        probe.string = @"waft";
        [probe setSelectedRange:NSMakeRange(0, 4)];
        NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                            location:NSMakePoint(5, 20)
                                       modifierFlags:0
                                           timestamp:0
                                        windowNumber:window.windowNumber
                                             context:nil
                                         eventNumber:0
                                          clickCount:1
                                            pressure:1];
        for (NSMenuItem *item in [probe menuForEvent:event].itemArray) {
            if (![NSStringFromSelector(item.action) hasPrefix:@"_searchWith"])
                continue;
            NSString *title = item.title;
            NSRange open = [title rangeOfString:@"“"];
            NSRange close = [title rangeOfString:@"”" options:NSBackwardsSearch];
            if (open.location != NSNotFound && close.location != NSNotFound && close.location > NSMaxRange(open)) {
                engine = [title substringWithRange:NSMakeRange(NSMaxRange(open), close.location - NSMaxRange(open))];
            } else {
                for (NSString *prefix in @[ @"Search With ", @"Search with " ]) {
                    if ([title hasPrefix:prefix])
                        engine = [title substringFromIndex:prefix.length];
                }
            }
            break;
        }
        [window close];
    }
    return strdup(engine.UTF8String);
}

bool waft_text_menu_speaking(void)
{
    SEL isSpeaking = NSSelectorFromString(@"isSpeaking");
    if (![NSApp respondsToSelector:isSpeaking])
        return false;
    return ((BOOL(*)(id, SEL))[NSApp methodForSelector:isSpeaking])(NSApp, isSpeaking);
}

void waft_text_menu_speak(const char *text)
{
    SEL speak = NSSelectorFromString(@"speakString:");
    if ([NSApp respondsToSelector:speak])
        ((void (*)(id, SEL, NSString *))[NSApp methodForSelector:speak])(NSApp, speak, string(text));
}

void waft_text_menu_stop_speaking(void)
{
    SEL stop = NSSelectorFromString(@"stopSpeaking:");
    if ([NSApp respondsToSelector:stop])
        ((void (*)(id, SEL, id))[NSApp methodForSelector:stop])(NSApp, stop, nil);
}

/// `searchTheWeb`: the text on a pasteboard of its own, handed to the search service.
bool waft_text_menu_search(const char *text)
{
    NSPasteboard *pasteboard = [NSPasteboard pasteboardWithUniqueName];
    [pasteboard declareTypes:@[ NSPasteboardTypeString ] owner:nil];
    [pasteboard setString:string(text) forType:NSPasteboardTypeString];
    BOOL done = NSPerformService(@"Search With %WebSearchProvider@", pasteboard);
    [pasteboard releaseGlobally];
    return done;
}

/// A text view laid over the selection for Translate's popover to point at; it draws nothing
/// and takes no clicks, and the next one replaces it.
@interface WaftSelectionStandIn : NSTextView
@end

@implementation WaftSelectionStandIn
- (NSView *)hitTest:(NSPoint)point
{
    return nil;
}
- (BOOL)acceptsFirstResponder
{
    return NO;
}
@end

static WaftSelectionStandIn *gStandIn;

/// Look Up shows the dictionary for the selection drawn at (x, y, w, h) in `size`pt text, at
/// its baseline, as WebKit's `showDefinitionForAttributedString:atPoint:` does; Translate opens
/// the system's translation popover over it (the item AppKit's own text menu offers).
bool waft_text_menu_look_up(void *viewPointer, double x, double y, double w, double h, double size, const char *text, bool translate)
{
    NSView *view = (__bridge NSView *)viewPointer;
    NSString *selection = string(text);
    NSFont *font = [NSFont systemFontOfSize:size];
    if (!translate) {
        NSAttributedString *attributed = [[NSAttributedString alloc] initWithString:selection attributes:@{ NSFontAttributeName : font }];
        double lineHeight = font.ascender - font.descender;
        double baseline = y + (h - lineHeight) / 2 + font.ascender;
        [view showDefinitionForAttributedString:attributed atPoint:viewPoint(view, x, baseline)];
        return true;
    }
    [gStandIn removeFromSuperview];
    gStandIn = [[WaftSelectionStandIn alloc] initWithFrame:viewRect(view, x, y, MAX(w, 1), MAX(h, 1))];
    gStandIn.drawsBackground = NO;
    gStandIn.editable = NO;
    gStandIn.selectable = YES;
    gStandIn.font = font;
    gStandIn.textColor = NSColor.clearColor;
    gStandIn.textContainerInset = NSZeroSize;
    gStandIn.textContainer.lineFragmentPadding = 0;
    gStandIn.string = selection;
    [view addSubview:gStandIn];
    [gStandIn setSelectedRange:NSMakeRange(0, selection.length)];
    NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                        location:[gStandIn convertPoint:NSMakePoint(1, 1) toView:nil]
                                   modifierFlags:0
                                       timestamp:NSProcessInfo.processInfo.systemUptime
                                    windowNumber:view.window.windowNumber
                                         context:nil
                                     eventNumber:0
                                      clickCount:1
                                        pressure:1];
    for (NSMenuItem *item in [gStandIn menuForEvent:event].itemArray) {
        if (item.target && [NSStringFromClass([item.target class]) isEqualToString:@"RVTranslateMenuItem"] && item.action) {
            [NSApp sendAction:item.action to:item.target from:item];
            return true;
        }
    }
    return false;
}

void waft_text_menu_share(void *viewPointer, double x, double y, double w, double h, const char *text)
{
    NSView *view = (__bridge NSView *)viewPointer;
    NSSharingServicePicker *picker = [[NSSharingServicePicker alloc] initWithItems:@[ string(text) ]];
    [picker showRelativeToRect:viewRect(view, x, y, w, h) ofView:view preferredEdge:NSRectEdgeMinY];
}

/// 0 the spelling panel, 1 substitutions, 2 fonts, 3 styles, 4 colours.
void waft_text_menu_panel(int which)
{
    switch (which) {
    case 0:
        [[[NSSpellChecker sharedSpellChecker] spellingPanel] orderFront:nil];
        break;
    case 1:
        [[[NSSpellChecker sharedSpellChecker] substitutionsPanel] orderFront:nil];
        break;
    case 2:
        [[NSFontManager sharedFontManager] orderFrontFontPanel:nil];
        break;
    case 3:
        [[NSFontManager sharedFontManager] orderFrontStylesPanel:nil];
        break;
    case 4:
        [NSApp orderFrontColorPanel:nil];
        break;
    }
}

/// The checks WebKit starts with from the system's Keyboard settings: smart quotes, smart
/// dashes, text replacement, automatic spelling correction.
void waft_text_menu_initial_checks(bool *out)
{
    out[0] = NSSpellChecker.isAutomaticQuoteSubstitutionEnabled;
    out[1] = NSSpellChecker.isAutomaticDashSubstitutionEnabled;
    out[2] = NSSpellChecker.isAutomaticTextReplacementEnabled;
    out[3] = NSSpellChecker.isAutomaticSpellingCorrectionEnabled;
}
