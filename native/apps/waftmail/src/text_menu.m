// The menu a secondary click opens on a text field (src/text_menu.rs builds its items as
// WebKit's WKWebView builds them): an NSMenu at the pointer, and the system services its
// items call as WebKit calls them (Source/WebKit/UIProcess/mac/WebPageProxyMac.mm): Look Up,
// Search with … (NSPerformService on a private pasteboard), Share… (AppKit's sharing
// picker), speech (NSApp's), the spelling, substitutions, font and colour panels.
//
// Called from src/text_menu.rs on the main thread.
#import <Cocoa/Cocoa.h>
#include <stdio.h>

typedef void (*WaftTextMenuChosen)(int tag);
void waft_text_menu_services_open(bool open);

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

// On Intel macOS 26 the standard item can wait for a ShareKit session while
// NSMenu is still tracking. Let GPUI present the same system picker at the
// selection after the menu returns, through its existing Command::Share.
static BOOL shareAtSelection(void)
{
#if defined(__x86_64__)
    return NSProcessInfo.processInfo.operatingSystemVersion.majorVersion == 26;
#else
    return NO;
#endif
}

static BOOL traceShareAction;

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
            BOOL anchoredShare = tag == kShareTag && shareText.length && shareAtSelection();
            if (tag == kShareTag && shareText.length && !anchoredShare) {
                if (@available(macOS 13.0, *))
                    item = [[[NSSharingServicePicker alloc] initWithItems:@[ shareText ]] standardShareMenuItem];
            }
            if (!item) {
                NSString *title = fields[4];
                if (anchoredShare) {
                    NSBundle *appKit = [NSBundle bundleForClass:NSMenu.class];
                    title = [appKit localizedStringForKey:title value:title table:nil];
                }
                item = [[NSMenuItem alloc] initWithTitle:title action:@selector(choose:) keyEquivalent:@""];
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
        BOOL anchoredShare = item.tag == kShareTag && shareAtSelection();
        if (item && item.isEnabled && item.action == @selector(choose:) && !anchoredShare) {
            [gTarget choose:item];
        } else if (item && item.isEnabled && item.tag == kShareTag && view.window) {
            // Open the actual menu for both routes. Only the standard item
            // needs to perform inside the loop to anchor to the open menu.
            NSPoint at = [view convertPoint:viewPoint(view, x, y) toView:nil];
            NSInteger windowNumber = view.window.windowNumber;
            NSMenu *owner = item.menu;
            NSInteger index = [owner indexOfItem:item];
            dispatch_async(dispatch_get_main_queue(), ^{
                // The menu's loop holds the main queue, and so the app, until it ends; a
                // timer that never fires in it leaves the menu open for good. So the timer runs
                // in the common modes, the event tracking mode and whatever mode the loop
                // reports when tracking begins. It cancels tracking 0.3 s after that (or
                // closes a menu that never reports it after 2 s), and repeats `cancelTracking`
                // until the loop ends, since a menu still opening may ignore it.
                __block BOOL tracking = NO, performed = NO;
                __block CFAbsoluteTime began = 0;
                CFAbsoluteTime started = CFAbsoluteTimeGetCurrent();
                NSTimer *timer = [NSTimer timerWithTimeInterval:0.1
                                                        repeats:YES
                                                          block:^(NSTimer *_) {
                                                              CFAbsoluteTime now = CFAbsoluteTimeGetCurrent();
                                                              if (tracking ? now - began < 0.3 : now - started < 2)
                                                                  return;
                                                              [menu cancelTracking];
                                                              if (!anchoredShare && !performed) {
                                                                  performed = YES;
                                                                  [owner performActionForItemAtIndex:index];
                                                              }
                                                          }];
                NSRunLoop *loop = NSRunLoop.mainRunLoop;
                [loop addTimer:timer forMode:NSRunLoopCommonModes];
                [loop addTimer:timer forMode:NSEventTrackingRunLoopMode];
                NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
                id observer = [center addObserverForName:NSMenuDidBeginTrackingNotification
                                                  object:menu
                                                   queue:nil
                                              usingBlock:^(NSNotification *_) {
                                                  tracking = YES;
                                                  began = CFAbsoluteTimeGetCurrent();
                                                  NSRunLoopMode mode = NSRunLoop.currentRunLoop.currentMode;
                                                  if (mode)
                                                      [loop addTimer:timer forMode:mode];
                                                  fprintf(stderr, "[text-menu] share menu tracking in %s\n",
                                                          mode ? mode.UTF8String : "no mode");
                                              }];
                NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                                    location:at
                                               modifierFlags:0
                                                   timestamp:NSProcessInfo.processInfo.systemUptime
                                                windowNumber:windowNumber
                                                     context:nil
                                                 eventNumber:0
                                                  clickCount:1
                                                    pressure:1];
                // If the loop runs in a mode the timer isn't in, an Escape posted to the app's
                // own queue (thread-safe, and only this app's) closes the menu: from 2.5 s,
                // every half second while it is still tracking. Only here, where the e2e
                // drivers choose in the menu (`choose`, text_menu.rs's CHOOSE); a menu a
                // person opens never closes on its own.
                __block BOOL closed = NO;
                for (int k = 0; k < 40; k++) {
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)((2.5 + 0.5 * k) * NSEC_PER_SEC)),
                                   dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                                       if (closed || !tracking)
                                           return;
                                       fprintf(stderr, "[text-menu] share menu still open: posting Escape\n");
                                       NSEvent *escape = [NSEvent keyEventWithType:NSEventTypeKeyDown
                                                                          location:NSZeroPoint
                                                                     modifierFlags:0
                                                                         timestamp:NSProcessInfo.processInfo.systemUptime
                                                                      windowNumber:windowNumber
                                                                           context:nil
                                                                        characters:@"\e"
                                                       charactersIgnoringModifiers:@"\e"
                                                                         isARepeat:NO
                                                                           keyCode:53];
                                       [NSApp postEvent:escape atStart:YES];
                                   });
                }
                [NSMenu popUpContextMenu:menu withEvent:event forView:view];
                closed = YES;
                [timer invalidate];
                [center removeObserver:observer];
                fprintf(stderr, "[text-menu] share menu closed after %.1f s%s\n", CFAbsoluteTimeGetCurrent() - started,
                        tracking ? "" : ", never tracked");
                if (anchoredShare) {
                    // AppKit may insert services while showing a context menu.
                    NSInteger currentIndex = [owner indexOfItem:item];
                    if (!tracking || currentIndex < 0 || !item.isEnabled || !view.window)
                        return;
                    traceShareAction = YES;
                    fprintf(stderr, "[text-menu] share action after tracking\n");
                    [owner performActionForItemAtIndex:currentIndex];
                    return;
                }
                if (!performed)
                    [owner performActionForItemAtIndex:index];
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
        // AppKit's Services for the selection (text_menu_services.m).
        waft_text_menu_services_open(true);
        [NSMenu popUpContextMenu:menu withEvent:event forView:view];
        waft_text_menu_services_open(false);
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

static void presentSharePicker(NSView *view, NSRect rect, NSString *selection, BOOL trace)
{
    NSSharingServicePicker *picker = [[NSSharingServicePicker alloc] initWithItems:@[ selection ]];
    if (trace)
        fprintf(stderr, "[text-menu] share picker initialized; presenting\n");
    [picker showRelativeToRect:rect ofView:view preferredEdge:NSRectEdgeMinY];
    if (trace)
        fprintf(stderr, "[text-menu] share picker presentation returned\n");
}

void waft_text_menu_share(void *viewPointer, double x, double y, double w, double h, const char *text)
{
    NSView *view = (__bridge NSView *)viewPointer;
    BOOL trace = traceShareAction;
    traceShareAction = NO;
    if (trace)
        fprintf(stderr, "[text-menu] share picker requested at selection\n");
    NSRect rect = viewRect(view, x, y, w, h);
    NSString *selection = string(text);
    if (!shareAtSelection()) {
        presentSharePicker(view, rect, selection, trace);
        return;
    }

    // GPUI polls the command on the main dispatch queue. ShareKit can wait
    // synchronously for a session. Return that queue to AppKit before opening
    // the picker so a nested run loop can service main-queue callbacks.
    // Capture the NSString because the Rust buffer expires on return.
    __weak NSView *weakView = view;
    __weak NSWindow *weakWindow = view.window;
    CFRunLoopRef loop = CFRunLoopGetMain();
    CFRunLoopPerformBlock(loop, kCFRunLoopDefaultMode, ^{
        NSView *anchor = weakView;
        NSWindow *window = weakWindow;
        if (!window.isVisible || anchor.window != window) {
            if (trace)
                fprintf(stderr, "[text-menu] share picker lost its window\n");
            return;
        }
        if (trace)
            fprintf(stderr, "[text-menu] share picker on main run loop\n");
        presentSharePicker(anchor, rect, selection, trace);
    });
    CFRunLoopWakeUp(loop);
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

// Spelling and substitutions (src/spelling.rs), through NSSpellChecker as WebKit's
// TextCheckerMac.mm calls it.

/// A spelling document of its own (one per window, as WebKit keeps one per page).
long long waft_spell_tag(void)
{
    return (long long)[NSSpellChecker uniqueSpellDocumentTag];
}

/// What NSSpellChecker finds in `text` of the kinds asked for (1 spelling, 2 grammar, 4 quotes,
/// 8 dashes, 16 text replacement, 32 corrections): `<S|G|Q|D|R|C>\t<start>\t<length>\t<text>`
/// a line, in UTF-16 units; a grammar finding gives a line per detail.
char *waft_spell_check(const char *text, unsigned kinds, long long tag)
{
    NSString *s = string(text);
    NSTextCheckingTypes types = 0;
    if (kinds & 1) types |= NSTextCheckingTypeSpelling;
    if (kinds & 2) types |= NSTextCheckingTypeGrammar;
    if (kinds & 4) types |= NSTextCheckingTypeQuote;
    if (kinds & 8) types |= NSTextCheckingTypeDash;
    if (kinds & 16) types |= NSTextCheckingTypeReplacement;
    if (kinds & 32) types |= NSTextCheckingTypeCorrection;
    NSArray<NSTextCheckingResult *> *results = [[NSSpellChecker sharedSpellChecker] checkString:s
                                                                                          range:NSMakeRange(0, s.length)
                                                                                          types:types | NSTextCheckingTypeOrthography
                                                                                        options:nil
                                                                         inSpellDocumentWithTag:(NSInteger)tag
                                                                                    orthography:NULL
                                                                                      wordCount:NULL];
    NSMutableString *out = [NSMutableString string];
    for (NSTextCheckingResult *r in results) {
        NSString *replacement = [r.replacementString stringByReplacingOccurrencesOfString:@"\n" withString:@" "] ?: @"";
        switch (r.resultType) {
        case NSTextCheckingTypeSpelling:
            [out appendFormat:@"S\t%lu\t%lu\t\n", (unsigned long)r.range.location, (unsigned long)r.range.length];
            break;
        case NSTextCheckingTypeGrammar:
            for (NSDictionary *detail in r.grammarDetails) {
                NSRange range = [detail[NSGrammarRange] rangeValue];
                [out appendFormat:@"G\t%lu\t%lu\t\n", (unsigned long)(r.range.location + range.location), (unsigned long)range.length];
            }
            break;
        case NSTextCheckingTypeQuote:
            [out appendFormat:@"Q\t%lu\t%lu\t%@\n", (unsigned long)r.range.location, (unsigned long)r.range.length, replacement];
            break;
        case NSTextCheckingTypeDash:
            [out appendFormat:@"D\t%lu\t%lu\t%@\n", (unsigned long)r.range.location, (unsigned long)r.range.length, replacement];
            break;
        case NSTextCheckingTypeReplacement:
            [out appendFormat:@"R\t%lu\t%lu\t%@\n", (unsigned long)r.range.location, (unsigned long)r.range.length, replacement];
            break;
        case NSTextCheckingTypeCorrection:
            [out appendFormat:@"C\t%lu\t%lu\t%@\n", (unsigned long)r.range.location, (unsigned long)r.range.length, replacement];
            break;
        default:
            break;
        }
    }
    return strdup(out.UTF8String);
}

/// Whether `word` is one misspelt word (`TextChecker::checkSpellingOfString`, as WebKit asks
/// before offering guesses in the menu).
bool waft_spell_misspelled(const char *word, long long tag)
{
    NSString *s = string(word);
    NSRange range = [[NSSpellChecker sharedSpellChecker] checkSpellingOfString:s startingAt:0 language:nil wrap:NO inSpellDocumentWithTag:(NSInteger)tag wordCount:NULL];
    return range.location == 0 && range.length == s.length;
}

/// The guesses for `word`, a line each, in the language of `context` (`getGuessesForWord`).
char *waft_spell_guesses(const char *word, const char *context, long long tag)
{
    NSString *w = string(word), *c = string(context);
    NSSpellChecker *checker = [NSSpellChecker sharedSpellChecker];
    NSString *language = nil;
    if (c.length) {
        NSOrthography *orthography = nil;
        [checker checkString:c range:NSMakeRange(0, c.length) types:NSTextCheckingTypeOrthography options:nil inSpellDocumentWithTag:(NSInteger)tag orthography:&orthography wordCount:NULL];
        language = [checker languageForWordRange:NSMakeRange(0, c.length) inString:c orthography:orthography];
    }
    NSRange range = NSMakeRange(0, w.length);
    NSArray<NSString *> *guesses = [checker guessesForWordRange:range inString:w language:language inSpellDocumentWithTag:(NSInteger)tag];
    // A spelling service timeout can return nil. Try the system language used
    // by waft_spell_misspelled once, keeping an actual empty list as-is.
    if (!guesses && language.length)
        guesses = [checker guessesForWordRange:range inString:w language:nil inSpellDocumentWithTag:(NSInteger)tag];
    // Rust accepts NULL as no guesses. Never pass a null C string to strdup.
    const char *utf8 = [guesses componentsJoinedByString:@"\n"].UTF8String;
    return utf8 ? strdup(utf8) : NULL;
}

void waft_spell_ignore(const char *word, long long tag)
{
    [[NSSpellChecker sharedSpellChecker] ignoreWord:string(word) inSpellDocumentWithTag:(NSInteger)tag];
}

void waft_spell_learn(const char *word)
{
    [[NSSpellChecker sharedSpellChecker] learnWord:string(word)];
}

/// A check as the app's defaults keep it: 0 or 1, -1 when never set.
int waft_spell_default(const char *key)
{
    id value = [[NSUserDefaults standardUserDefaults] objectForKey:string(key)];
    if (!value)
        return -1;
    return [value boolValue] ? 1 : 0;
}

void waft_spell_set_default(const char *key, bool on)
{
    [[NSUserDefaults standardUserDefaults] setBool:on forKey:string(key)];
}
