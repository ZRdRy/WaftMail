// Prime the hosted Intel desktop's sharing session through LaunchServices.
// No GPUI, account data, sharing destination or clipboard is involved. This
// gate cannot replace the client's selection, presentation and dismissal test.
#import <AppKit/AppKit.h>
#import <CoreServices/CoreServices.h>
#include <dispatch/dispatch.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static NSWindow *window;
static NSSharingServicePicker *picker;
static NSURL *progress;

static void stage(NSString *name)
{
    if (![name writeToURL:progress atomically:YES encoding:NSUTF8StringEncoding error:nil])
        _exit(1);
}

static NSArray<NSWindow *> *popovers(void)
{
    NSMutableArray *shown = [NSMutableArray array];
    for (NSWindow *w in NSApp.windows)
        if (w.isVisible && [NSStringFromClass(w.class) containsString:@"Popover"])
            [shown addObject:w];
    return shown;
}

static void present(void)
{
    if (!window.isKeyWindow || popovers().count != 0) {
        stage(@"no-clean-anchor");
        exit(1);
    }
    picker = [[NSSharingServicePicker alloc] initWithItems:@[ @"HELLOworld" ]];
    stage(@"presenting");
    [picker showRelativeToRect:NSMakeRect(20, 50, 110, 24) ofView:window.contentView preferredEdge:NSRectEdgeMinY];
    stage(@"returned");

    __block BOOL closing = NO;
    __block NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 10;
    [NSTimer scheduledTimerWithTimeInterval:0.1 repeats:YES block:^(NSTimer *timer) {
        NSArray<NSWindow *> *shown = popovers();
        if (closing && shown.count == 0) {
            stage(@"shown-and-dismissed");
            exit(0);
        }
        if (NSProcessInfo.processInfo.systemUptime >= deadline) {
            stage(closing ? @"did-not-dismiss" : @"not-visible");
            exit(1);
        }
        if (!closing && shown.count > 0) {
            stage(@"visible");
            closing = YES;
            deadline = NSProcessInfo.processInfo.systemUptime + 3;
            for (NSWindow *popover in shown)
                [popover close];
        }
    }];
}

int main(int argc, const char **argv)
{
    @autoreleasepool {
        // The Rust harness still owns and waits for the real client process.
        // Register its freshly signed temporary bundle before executing it.
        if (argc == 3 && strcmp(argv[1], "--register") == 0) {
            NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:argv[2]] isDirectory:YES];
            return LSRegisterURL((__bridge CFURLRef)url, true) == noErr ? 0 : 1;
        }
        NSURL *root = NSBundle.mainBundle.bundleURL.URLByDeletingLastPathComponent;
        progress = [root URLByAppendingPathComponent:@"stage"];
        stage(@"launch");
        // The session request can block the main thread itself. Keep the last
        // stage for the caller and bound this process independently of AppKit.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 90 * NSEC_PER_SEC),
                       dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            // Only this watchdog writes the timeout flag. A crash or a launch
            // failure must not be mistaken for a service that timed out.
            [@"timeout" writeToURL:[root URLByAppendingPathComponent:@"timeout"]
                       atomically:YES encoding:NSUTF8StringEncoding error:nil];
            _exit(1);
        });
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 440, 180)
                                            styleMask:NSWindowStyleMaskTitled
                                              backing:NSBackingStoreBuffered defer:NO];
        [window center];
        window.title = @"Waft Share";
        [window makeKeyAndOrderFront:nil];
        [NSApp activate];
        stage(@"waiting-for-focus");
        [NSTimer scheduledTimerWithTimeInterval:0.1 repeats:YES block:^(NSTimer *timer) {
            if (window.isKeyWindow && NSApp.isActive) {
                [timer invalidate];
                stage(@"initializing");
                present();
            }
        }];
        [NSApp run];
        return 1;
    }
}
