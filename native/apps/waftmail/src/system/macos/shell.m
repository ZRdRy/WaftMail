// The AppKit side of src/system: hiding and showing the main window, the Dock icon, the
// main menu's AppKit items and About panel, and new-mail notifications. The notification
// centre code is the desktop's (src-tauri/src/mail_notifications/permission.m), compiled in
// place; this adds a notification that remembers its conversation and the click on it.
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include "mail_notifications/permission.m"

static NSString *utf8(const char *value) {
    return value ? ([NSString stringWithUTF8String:value] ?: @"") : @"";
}

static NSWindow *window_of(void *view) {
    return view ? ((__bridge NSView *)view).window : nil;
}

// ---- The menu bar item -----------------------------------------------------------------

/// Where the menu bar item is, in points from the top left of the main screen (x, y, width,
/// height), for the demo's picture of it and its bubble.
void waft_native_item_frame(void *item, double *out) {
    NSWindow *window = ((__bridge NSStatusItem *)item).button.window;
    NSRect frame = window ? window.frame : NSZeroRect;
    CGFloat top = NSMaxY(NSScreen.screens.firstObject.frame);
    out[0] = NSMinX(frame);
    out[1] = top - NSMaxY(frame);
    out[2] = NSWidth(frame);
    out[3] = NSHeight(frame);
}

// ---- The main window -------------------------------------------------------------------

// One material per window, below the Metal view. Like the desktop's window-vibrancy
// implementation, leave AppKit's tint intact and follow window activation and resizing.
@interface WaftSidebarMaterial : NSVisualEffectView
@end
@implementation WaftSidebarMaterial
@end

bool waft_native_sidebar_material(void *view, bool followSystem, bool dark) {
    NSView *surface = (__bridge NSView *)view;
    NSView *container = surface.superview;
    if (!container) return false;
    WaftSidebarMaterial *material = nil;
    for (NSView *child in container.subviews) {
        if ([child isKindOfClass:WaftSidebarMaterial.class]) {
            material = (WaftSidebarMaterial *)child;
            break;
        }
    }
    if (!material) {
        material = [[WaftSidebarMaterial alloc] initWithFrame:container.bounds];
        material.material = NSVisualEffectMaterialSidebar;
        material.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        material.state = NSVisualEffectStateFollowsWindowActiveState;
        material.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [container addSubview:material positioned:NSWindowBelow relativeTo:surface];
    }
    // Leave the window itself on the system appearance so GPUI can still observe
    // system changes while the user has selected an explicit light or dark theme.
    material.appearance = followSystem ? nil :
        [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    return material.superview == container;
}

void waft_native_window_hide(void *view) {
    [window_of(view) orderOut:nil];
}

void waft_native_window_show(void *view) {
    NSWindow *window = window_of(view);
    if (!window) return;
    if (window.miniaturized) [window deminiaturize:nil];
    [NSApp activateIgnoringOtherApps:YES];
    [window makeKeyAndOrderFront:nil];
}

bool waft_native_window_visible(void *view) {
    return window_of(view).isVisible;
}

bool waft_native_window_minimized(void *view) {
    return window_of(view).miniaturized;
}

bool waft_native_window_fullscreen(void *view) {
    return (window_of(view).styleMask & NSWindowStyleMaskFullScreen) != 0;
}

void waft_native_window_leave_fullscreen(void *view) {
    NSWindow *window = window_of(view);
    if (window.styleMask & NSWindowStyleMaskFullScreen) [window toggleFullScreen:nil];
}

// The window server's number for the window (screencapture -l), for the tests.
long waft_native_window_number(void *view) {
    return (long)window_of(view).windowNumber;
}

// ---- The Dock --------------------------------------------------------------------------

// Shows `label` on the Dock icon, or nothing for NULL.
void waft_native_dock_badge(const char *label) {
    NSApp.dockTile.badgeLabel = label ? utf8(label) : nil;
}

// Whether macOS shows that label. It does only for an app allowed to send notifications whose
// 标记应用程序图标 is on in System Settings: 0 can't be read, 1 the user hasn't been asked,
// 2 turned off there, 3 shown. Up to 0.5.9 Waft was allowed without the badge, and System
// Settings then has no switch for it: asking again adds the switch, with no prompt, turned off.
void waft_native_badge_state(void *context, void (*complete)(void *, int)) {
    if (NSBundle.mainBundle.bundleIdentifier == nil) {
        complete(context, 0);
        return;
    }
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    int (^state)(UNNotificationSettings *) = ^int(UNNotificationSettings *settings) {
        switch (settings.authorizationStatus) {
            case UNAuthorizationStatusNotDetermined: return 1;
            case UNAuthorizationStatusDenied: return 2;
            default: return settings.badgeSetting == UNNotificationSettingEnabled ? 3 : 2;
        }
    };
    [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
        if (settings.authorizationStatus != UNAuthorizationStatusAuthorized
            || settings.badgeSetting != UNNotificationSettingNotSupported) {
            complete(context, state(settings));
            return;
        }
        [center requestAuthorizationWithOptions:(UNAuthorizationOptionAlert | UNAuthorizationOptionSound
                                                 | UNAuthorizationOptionBadge)
                              completionHandler:^(BOOL granted __attribute__((unused)),
                                                  NSError *error __attribute__((unused))) {
            [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *now) {
                complete(context, state(now));
            }];
        }];
    }];
}

// The label on the Dock icon now (the badge test reads it back), or "" for none.
const char *waft_native_dock_badge_label(void) {
    NSString *label = NSApp.dockTile.badgeLabel;
    return label ? strdup(label.UTF8String) : strdup("");
}

// A program run outside an app bundle has no icon of its own: give it Waft's.
void waft_native_use_icon(const unsigned char *png, size_t length) {
    if (NSBundle.mainBundle.bundleIdentifier != nil || !png || !length) return;
    NSImage *image = [[NSImage alloc] initWithData:[NSData dataWithBytes:png length:length]];
    if (image) NSApp.applicationIconImage = image;
}

// ---- The main menu ---------------------------------------------------------------------

static NSString *aboutName, *aboutVersion;

@interface WaftAbout : NSObject
@end

@implementation WaftAbout
// The standard panel with the app's name and version, as the desktop's menu shows it
// (muda's About item with Tauri's package name and version).
- (void)showAbout:(id)sender {
    NSMutableDictionary *options = [NSMutableDictionary dictionary];
    options[NSAboutPanelOptionApplicationName] = aboutName;
    options[NSAboutPanelOptionApplicationVersion] = aboutVersion;
    [NSApp orderFrontStandardAboutPanelWithOptions:options];
}
@end

static WaftAbout *about;

// What the GPUI menu (src/system/menu.rs) leaves to AppKit, as the desktop's menu has it:
// the items AppKit itself carries out (hide, minimize, zoom, full screen, close) get their
// AppKit actions, every item gets the desktop's key equivalent, and the Help menu is the
// app's help menu. Items are found by their (English) titles.
void waft_native_dress_main_menu(const char *name, const char *version) {
    aboutName = utf8(name);
    aboutVersion = utf8(version);
    if (!about) about = [WaftAbout new];
    struct Entry { NSString *title; SEL action; NSString *key; NSEventModifierFlags mask; };
    NSEventModifierFlags cmd = NSEventModifierFlagCommand;
    struct Entry entries[] = {
        {[NSString stringWithFormat:@"About %@", aboutName], @selector(showAbout:), @"", 0},
        {[NSString stringWithFormat:@"Hide %@", aboutName], @selector(hide:), @"h", cmd},
        {@"Hide Others", @selector(hideOtherApplications:), @"h", cmd | NSEventModifierFlagOption},
        {[NSString stringWithFormat:@"Quit %@", aboutName], NULL, @"q", cmd},
        {@"Close Window", @selector(performClose:), @"w", cmd},
        {@"Undo", NULL, @"z", cmd},
        {@"Redo", NULL, @"z", cmd | NSEventModifierFlagShift},
        {@"Cut", NULL, @"x", cmd},
        {@"Copy", NULL, @"c", cmd},
        {@"Paste", NULL, @"v", cmd},
        {@"Select All", NULL, @"a", cmd},
        {@"Toggle Full Screen", @selector(toggleFullScreen:), @"f", cmd | NSEventModifierFlagControl},
        {@"Minimize", @selector(performMiniaturize:), @"m", cmd},
        {@"Zoom", @selector(performZoom:), @"", 0},
    };
    for (NSMenuItem *top in NSApp.mainMenu.itemArray) {
        NSMenu *menu = top.submenu;
        if ([menu.title isEqualToString:@"Help"]) NSApp.helpMenu = menu;
        for (NSMenuItem *item in menu.itemArray) {
            for (size_t i = 0; i < sizeof entries / sizeof entries[0]; i++) {
                if (![item.title isEqualToString:entries[i].title]) continue;
                if (entries[i].action == @selector(showAbout:)) {
                    item.target = about;
                    item.action = entries[i].action;
                } else if (entries[i].action) {
                    // Sent along the responder chain, as AppKit's own items are.
                    item.target = nil;
                    item.action = entries[i].action;
                }
                item.keyEquivalent = entries[i].key;
                item.keyEquivalentModifierMask = entries[i].mask;
                break;
            }
        }
    }
}

// Each menu's items as "title|key|modifiers|action|enabled" lines, for the menu's test.
const char *waft_native_describe_main_menu(void) {
    NSMutableString *out = [NSMutableString string];
    for (NSMenuItem *top in NSApp.mainMenu.itemArray) {
        [out appendFormat:@"# %@%@\n", top.submenu.title, NSApp.helpMenu == top.submenu ? @" (help)" : (NSApp.windowsMenu == top.submenu ? @" (window)" : @"")];
        for (NSMenuItem *item in top.submenu.itemArray) {
            if (item.isSeparatorItem) { [out appendString:@"---\n"]; continue; }
            NSEventModifierFlags m = item.keyEquivalentModifierMask;
            NSString *mods = [NSString stringWithFormat:@"%@%@%@%@", (m & NSEventModifierFlagControl) ? @"⌃" : @"",
                              (m & NSEventModifierFlagOption) ? @"⌥" : @"", (m & NSEventModifierFlagShift) ? @"⇧" : @"",
                              (m & NSEventModifierFlagCommand) ? @"⌘" : @""];
            [out appendFormat:@"%@|%@|%@|%@\n", item.title, item.keyEquivalent.length ? mods : @"",
                              item.keyEquivalent.uppercaseString, item.action ? NSStringFromSelector(item.action) : @""];
        }
    }
    return strdup(out.UTF8String);
}

// The Edit menu's items and whether each is enabled now, as AppKit validates them when the
// menu opens (`update`): "Undo=0 Redo=0 Cut=0 Copy=1 Paste=0 Select All=1". Called outside
// any GPUI update, as AppKit itself calls it.
const char *waft_native_edit_menu_state(void) {
    NSMenu *edit = nil;
    for (NSMenuItem *top in NSApp.mainMenu.itemArray) {
        if ([top.submenu.title isEqualToString:@"Edit"]) edit = top.submenu;
    }
    if (!edit) return strdup("");
    [edit update];
    NSMutableArray<NSString *> *states = [NSMutableArray array];
    for (NSMenuItem *item in edit.itemArray) {
        if (item.isSeparatorItem || item.isHidden || item.submenu) continue;
        // AppKit adds AutoFill, Dictation and Emoji & Symbols; only the app's own are read.
        if (![@[@"Undo", @"Redo", @"Cut", @"Copy", @"Paste", @"Select All"] containsObject:item.title]) continue;
        [states addObject:[NSString stringWithFormat:@"%@=%d", item.title, item.isEnabled ? 1 : 0]];
    }
    return strdup([states componentsJoinedByString:@" "].UTF8String);
}

// Chooses the item titled `title` in `menu` (an NSMenu, as muda hands it out) as a click
// would: its action goes to its target. False when there is no such enabled item.
bool waft_native_menu_choose(void *menu, const char *title) {
    NSMenu *m = (__bridge NSMenu *)menu;
    NSString *wanted = [NSString stringWithUTF8String:title ?: ""];
    [m update];
    NSInteger index = [m indexOfItemWithTitle:wanted];
    if (index < 0 || ![m itemAtIndex:index].isEnabled) return false;
    [m performActionForItemAtIndex:index];
    return true;
}

// The app in front, "Name (bundle id)", for a test to say who kept the focus.
const char *waft_native_frontmost_app(void) {
    NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
    NSString *text = [NSString stringWithFormat:@"%@ (%@)", app.localizedName ?: @"?", app.bundleIdentifier ?: @"?"];
    return strdup(text.UTF8String);
}

// ---- Notifications ---------------------------------------------------------------------

typedef void (*WaftClicked)(const char *thread);
static WaftClicked clicked;

API_AVAILABLE(macos(10.14))
@interface WaftNativeNotificationDelegate : WaftNotificationDelegate
@end

@implementation WaftNativeNotificationDelegate
// A click on the notification opens the conversation it was about.
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
    didReceiveNotificationResponse:(UNNotificationResponse *)response
             withCompletionHandler:(void (^)(void))complete {
    NSString *thread = response.notification.request.content.userInfo[@"thread"];
    if (clicked && [response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier]) {
        const char *value = thread.length ? thread.UTF8String : "";
        clicked(value);
    }
    complete();
}
@end

static id nativeDelegate;

// Listens for clicks. Only in an app bundle: without one there is no notification centre
// (`currentNotificationCenter` raises), and nothing is asked of the system here.
bool waft_native_notifications_listen(WaftClicked on_click) {
    clicked = on_click;
    if (NSBundle.mainBundle.bundleIdentifier == nil) return false;
    if (@available(macOS 10.14, *)) {
        if (!nativeDelegate) {
            nativeDelegate = [WaftNativeNotificationDelegate new];
            UNUserNotificationCenter.currentNotificationCenter.delegate = nativeDelegate;
        }
        return true;
    }
    return false;
}

// The desktop's notification (title, body, default sound), carrying the conversation to
// open. Calls `complete` with NULL once delivered, or with the reason it was not.
void waft_native_deliver_notification(const char *title, const char *body, const char *thread,
                                      void (*complete)(void *, const char *), void *context) {
    if (NSBundle.mainBundle.bundleIdentifier == nil) {
        complete(context, "no app bundle, so no notification centre");
        return;
    }
    if (@available(macOS 10.14, *)) {
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = utf8(title);
        content.body = utf8(body);
        content.sound = UNNotificationSound.defaultSound;
        if (thread && *thread) content.userInfo = @{@"thread": utf8(thread)};
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString
                                                                              content:content trigger:nil];
        [center addNotificationRequest:request withCompletionHandler:^(NSError *error) {
            complete(context, error ? error.localizedDescription.UTF8String : NULL);
        }];
    } else {
        complete(context, "UserNotifications requires macOS 10.14");
    }
}

// The bundle identifier for the system settings link, or "".
const char *waft_native_bundle_identifier(void) {
    NSString *identifier = NSBundle.mainBundle.bundleIdentifier;
    return strdup(identifier ? identifier.UTF8String : "");
}
