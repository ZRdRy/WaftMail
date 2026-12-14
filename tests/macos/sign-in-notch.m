#import "../../src-tauri/src/sign_in_notch/notch.m"

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        WaftNotch *notch = make_notch(NSMakeRect(0, 0, 1280, 800), 180, 32, 32,
                                      @"Fixture", @"Code", @"123 456", @"123456", @"Copy", @"Copied", NO);
        notch.hideAt = [NSDate dateWithTimeIntervalSinceNow:kShownFor];
        notch.timer = [NSTimer scheduledTimerWithTimeInterval:0.25 target:notch selector:@selector(tick)
                                                    userInfo:nil repeats:YES];
        NSEvent *event = [NSEvent new];
        [notch mouseEntered:event];
        NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
        [notch copyCodeTo:board];
        NSTimeInterval start = CACurrentMediaTime();
        assert(CGPathEqualToPath(notch.shape.path, notch.copiedPath));
        assert(notch.panel.ignoresMouseEvents);
        assert([[board stringForType:NSPasteboardTypeString] isEqualToString:@"123456"]);
        assert([board.types containsObject:@"org.nspasteboard.ConcealedType"]);
        [board releaseGlobally];
        [notch mouseExited:event];
        [notch mouseEntered:event];
        while (notch.panel.contentView && CACurrentMediaTime() - start < 3.1) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        }
        NSTimeInterval elapsed = CACurrentMediaTime() - start;
        printf("Copied panel visible: %d, elapsed: %.2f seconds\n", notch.panel.contentView != nil, elapsed);
        return notch.panel.contentView || elapsed < 2.0 || elapsed > 3.0;
    }
}
