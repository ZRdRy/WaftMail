// Only linked with the e2e drivers. Exercise the real AppKit input context of the GPUI
// view, then replay the marked-text callbacks of a Chinese IME. We never post events,
// switch input sources or write to the pasteboard.
#import <AppKit/AppKit.h>

static NSEvent *key(NSWindow *window, NSString *text, unsigned short code, NSEventModifierFlags flags) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber
        context:nil characters:text charactersIgnoringModifiers:text isARepeat:NO keyCode:code];
}

// No user-supplied strings or keys. Verify ownership on each call, including the commit.
const char *waft_compose_ime_step(uintptr_t expected, int step) {
    @autoreleasepool {
        NSWindow *window = NSApp.keyWindow;
        if (!NSThread.isMainThread || !NSApp.active || !expected ||
            (uintptr_t)(__bridge void *)window.firstResponder != expected) return "compose window lost input focus";
        NSView<NSTextInputClient> *view = (NSView<NSTextInputClient> *)window.firstResponder;
        NSTextInputContext *context = view.inputContext;
        if (!context || context != NSTextInputContext.currentInputContext || context.client != view)
            return "compose view is not the active input client";
        NSRange unspecified = NSMakeRange(NSNotFound, 0);
        if (step == 0) {
            // Send one ordinary letter through the currently active system input source.
            if (![context handleEvent:key(window, @"l", 37, 0)]) return "NSTextInputContext did not handle L";
            if (view.hasMarkedText) [context discardMarkedText];
            NSRange entered = view.selectedRange;
            if (entered.location != 1 || entered.length) return "unexpected selection after L";
            [view setMarkedText:@"lin" selectedRange:NSMakeRange(3, 0) replacementRange:NSMakeRange(0, 1)];
            if (!view.hasMarkedText || !NSEqualRanges(view.markedRange, NSMakeRange(0, 3)))
                return "first marked range missing";
            [view setMarkedText:[[NSAttributedString alloc] initWithString:@"林xiao"]
                  selectedRange:NSMakeRange(5, 0) replacementRange:unspecified];
        } else if (step == 1) {
            NSRange marked = view.markedRange;
            if (!NSEqualRanges(marked, NSMakeRange(0, 5))) return "updated marked range missing";
            NSRect caret = [view firstRectForCharacterRange:marked actualRange:NULL];
            if (caret.size.height < 1 || !NSPointInRect(caret.origin, window.frame))
                return "candidate anchor outside the compose window";
            [view keyDown:key(window, @"\r", 36, NSEventModifierFlagCommand)];
            if (!view.hasMarkedText) return "Command-Return lost marked text";
        } else if (step == 2) {
            [view insertText:@"林晓" replacementRange:unspecified];
            if (view.hasMarkedText || !NSEqualRanges(view.selectedRange, NSMakeRange(2, 0)))
                return "Chinese commit did not replace the marked range";
        } else return "unknown input step";
        return NULL;
    }
}
