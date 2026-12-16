// The smallest AppKit app: one window and, with --text-field, a focused text field; no web
// view. nobrowser.py runs it to show what macOS itself loads into, and starts for, any AppKit
// app, so those can be told apart from what the native client does. With --frame it is the
// window that covers the client's in stallwatch.py's cover test (screen coordinates, top left).
//
//   clang -fobjc-arc -O2 -framework AppKit -o appkit-control appkit-control.m
//   appkit-control [--text-field] [--frame x y width height] [seconds]
#import <AppKit/AppKit.h>

int main(int argc, char **argv) {
    @autoreleasepool {
        BOOL field = NO;
        double seconds = 15;
        NSRect frame = NSMakeRect(100, 100, 640, 400);
        BOOL top_left = NO;
        for (int i = 1; i < argc; i++) {
            if (strcmp(argv[i], "--text-field") == 0) {
                field = YES;
            } else if (strcmp(argv[i], "--frame") == 0 && i + 4 < argc) {
                frame = NSMakeRect(atof(argv[i + 1]), atof(argv[i + 2]), atof(argv[i + 3]), atof(argv[i + 4]));
                top_left = YES;
                i += 4;
            } else {
                seconds = atof(argv[i]);
            }
        }
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        if (top_left) {
            // Screen coordinates from the top left, as the window list gives them.
            CGFloat height = NSScreen.screens.firstObject.frame.size.height;
            frame.origin.y = height - frame.origin.y - frame.size.height;
        }
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                                                       styleMask:top_left ? NSWindowStyleMaskBorderless
                                                                          : NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                                                         backing:NSBackingStoreBuffered
                                                           defer:NO];
        if (top_left) {
            window.backgroundColor = NSColor.grayColor;
        }
        NSTextField *text = nil;
        if (field) {
            text = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 20, 300, 24)];
            [window.contentView addSubview:text];
        }
        [window makeKeyAndOrderFront:nil];
        [app activateIgnoringOtherApps:YES];
        if (text) {
            [window makeFirstResponder:text];
        }
        [NSTimer scheduledTimerWithTimeInterval:seconds
                                        repeats:NO
                                          block:^(NSTimer *timer) {
                                            [app terminate:nil];
                                          }];
        fprintf(stderr, "[control] window shown%s at=%.1f\n", field ? ", text field focused" : "",
                [NSDate date].timeIntervalSince1970 * 1000);
        fflush(stderr);
        [app run];
    }
    return 0;
}
