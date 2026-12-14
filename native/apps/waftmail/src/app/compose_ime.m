// Only linked with the e2e drivers. Exercise the real AppKit input context of the GPUI
// view, then replay the marked-text callbacks of a Chinese IME. We never post events,
// switch input sources or write to the pasteboard.
#import <AppKit/AppKit.h>

static NSEvent *key(NSWindow *window, NSString *text, unsigned short code, NSEventModifierFlags flags) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags
        timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber
        context:nil characters:text charactersIgnoringModifiers:text isARepeat:NO keyCode:code];
}

// AppKit keyEventWithType: supplies a precomposed character. Apple's Pinyin engine
// needs a keyboard event with the hardware key code. Give it straight to the verified
// input context, never to the global event stream.
static BOOL liveKey(NSTextInputContext *context, CGKeyCode code) {
    CGEventRef event = CGEventCreateKeyboardEvent(NULL, code, true);
    if (!event) return NO;
    CGEventSetFlags(event, 0);
    NSEvent *native = [NSEvent eventWithCGEvent:event];
    CFRelease(event);
    return native && [context handleEvent:native];
}

// Live input only. There is no setMarkedText/insertText fallback here. An unavailable
// or inactive Pinyin engine must not produce a passing result.
static const char *pinyin(NSView<NSTextInputClient> *view, NSTextInputContext *context, int step) {
    if (![context.selectedKeyboardInputSource isEqualToString:@"com.apple.inputmethod.SCIM.ITABC"])
        return "Apple Pinyin – Simplified is not active (no input source was changed)";
    const unsigned short codes[] = {45, 34, 4, 0, 31};
    if (step >= 0 && step < 5) {
        if (step == 0 && (view.hasMarkedText || !NSEqualRanges(view.selectedRange, NSMakeRange(0, 0))))
            return "Pinyin expected an empty field";
        if (!liveKey(context, codes[step]))
            return "Pinyin did not accept a letter";
    } else if (step == 5) {
        NSRange range = view.markedRange;
        if (!view.hasMarkedText || range.location != 0 || range.length == 0)
            return "Pinyin did not start a real composition";
        NSRect rect = [view firstRectForCharacterRange:range actualRange:NULL];
        if (rect.size.height < 1 || !NSPointInRect(rect.origin, view.window.frame))
            return "Pinyin candidate anchor outside the compose window";
        if (!liveKey(context, 49))
            return "Pinyin did not accept Space to select a candidate";
    } else if (step == 6) {
        if (view.hasMarkedText || !view.selectedRange.location || view.selectedRange.location == NSNotFound)
            return "Pinyin did not finish the composition";
    } else return "unknown Pinyin step";
    return NULL;
}

// No user-supplied strings or keys. Verify ownership on each call, including the commit.
const char *waft_compose_ime_step(uintptr_t expected, int step, int live) {
    @autoreleasepool {
        NSWindow *window = NSApp.keyWindow;
        if (!NSThread.isMainThread || !NSApp.active || !expected ||
            (uintptr_t)(__bridge void *)window.firstResponder != expected) return "compose window lost input focus";
        NSView<NSTextInputClient> *view = (NSView<NSTextInputClient> *)window.firstResponder;
        NSTextInputContext *context = view.inputContext;
        if (!context || context != NSTextInputContext.currentInputContext || context.client != view)
            return "compose view is not the active input client";
        if (live) return pinyin(view, context, step);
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
