// The smallest AppKit app: one window and, with --text-field, a focused text field; no web
// view. nobrowser.py runs it to show what macOS itself loads into, and starts for, any AppKit
// app, so those can be told apart from what the native client does.
//
//   clang -fobjc-arc -O2 -framework AppKit -o appkit-control appkit-control.m
//   appkit-control [--text-field] [seconds]
#import <AppKit/AppKit.h>

int main(int argc, char **argv) {
    @autoreleasepool {
        BOOL field = NO;
        double seconds = 15;
        for (int i = 1; i < argc; i++) {
            if (strcmp(argv[i], "--text-field") == 0) {
                field = YES;
            } else {
                seconds = atof(argv[i]);
            }
        }
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 640, 400)
                                                       styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                                                         backing:NSBackingStoreBuffered
                                                           defer:NO];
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
        fprintf(stderr, "[control] window shown%s\n", field ? ", text field focused" : "");
        [app run];
    }
    return 0;
}
