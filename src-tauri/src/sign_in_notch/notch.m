// A sign-in code or link that drops out of the notch at the top of the screen.
//
// A borderless, non-activating panel sits over the menu bar, so Waft stays in the
// background. A black shape grows out of the camera notch on a spring (on screens
// without one, out of the top edge), with concave "ears" where it meets the edge.
// The panel is released once it has folded back.

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

static const CGFloat kMargin = 24;           // room for the spring's overshoot and the shadow
static const CGFloat kContentHeight = 68;    // below the notch
static const CGFloat kMinWidth = 372;
static const CGFloat kEar = 12;              // concave corner where the shape meets the top edge
static const CGFloat kCorner = 24;           // the open shape's bottom corners
static const NSTimeInterval kShownFor = 15;  // without the pointer over it
static const NSTimeInterval kAfterLeave = 4;
static const NSTimeInterval kCopiedFor = 2.1;

@interface WaftNotchPanel : NSPanel
@end

@implementation WaftNotchPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
// The panel overlaps the menu bar on purpose.
- (NSRect)constrainFrameRect:(NSRect)frameRect toScreen:(NSScreen *)screen { return frameRect; }
@end

static NSTextField *label(NSString *text, NSFont *font, CGFloat white) {
    NSTextField *field = [NSTextField labelWithString:text];
    field.font = font;
    field.textColor = [NSColor colorWithWhite:1 alpha:white];
    field.lineBreakMode = NSLineBreakByTruncatingMiddle;
    field.drawsBackground = NO;
    field.bordered = NO;
    field.editable = NO;
    field.selectable = NO;
    return field;
}

static NSImage *symbol(NSString *name, CGFloat size, NSFontWeight weight) {
    if (@available(macOS 11.0, *)) {
        NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
        return [image imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:size weight:weight]];
    }
    return nil;
}

// A capsule with a symbol and a word, centred together.
@interface WaftNotchButton : NSButton
@property (nonatomic) BOOL hovered;
@property (nonatomic, strong) NSImageView *icon;
@property (nonatomic, strong) NSTextField *text;
@end

static const CGFloat kButtonPadding = 16;
static const CGFloat kIconGap = 6;

@implementation WaftNotchButton
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
// The symbol and the word are part of the button: a click on them presses it.
- (NSView *)hitTest:(NSPoint)point { return [super hitTest:point] ? self : nil; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *area in self.trackingAreas) [self removeTrackingArea:area];
    [self addTrackingArea:[[NSTrackingArea alloc]
        initWithRect:NSZeroRect
             options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
               owner:self
            userInfo:nil]];
}
- (void)paint {
    self.layer.backgroundColor = [NSColor colorWithWhite:1 alpha:self.hovered ? 0.26 : 0.16].CGColor;
}
- (void)mouseEntered:(NSEvent *)event { self.hovered = YES; [self paint]; }
- (void)mouseExited:(NSEvent *)event { self.hovered = NO; [self paint]; }

- (void)setWord:(NSString *)word symbol:(NSString *)name {
    if (!self.text) {
        self.title = @"";
        self.text = label(@"", [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold], 1);
        self.text.lineBreakMode = NSLineBreakByClipping;
        [self addSubview:self.text];
        self.icon = [NSImageView new];
        self.icon.imageScaling = NSImageScaleNone;
        if (@available(macOS 10.14, *)) self.icon.contentTintColor = NSColor.whiteColor;
        [self addSubview:self.icon];
    }
    self.text.stringValue = word;
    self.icon.image = symbol(name, 12, NSFontWeightSemibold);
    self.icon.hidden = self.icon.image == nil;
    [self setAccessibilityLabel:word];
    [self place];
}

- (CGFloat)iconWidth { return self.icon.hidden ? 0 : ceil(self.icon.image.size.width) + kIconGap; }

- (CGFloat)fittingWidth {
    return [self iconWidth] + ceil(self.text.intrinsicContentSize.width) + 2 * kButtonPadding;
}

- (void)place {
    NSSize bounds = self.bounds.size, word = self.text.intrinsicContentSize;
    word.width = ceil(word.width);
    CGFloat x = round((bounds.width - [self iconWidth] - word.width) / 2);
    if (!self.icon.hidden) {
        NSSize image = self.icon.image.size;
        self.icon.frame = NSMakeRect(x, round((bounds.height - image.height) / 2), ceil(image.width), ceil(image.height));
        x += [self iconWidth];
    }
    self.text.frame = NSMakeRect(x, round((bounds.height - word.height) / 2), word.width, word.height);
}

- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self place];
}
@end

@interface WaftNotch : NSView
@property (nonatomic, strong) WaftNotchPanel *panel;
@property (nonatomic, strong) CAShapeLayer *shape;
@property (nonatomic, strong) NSView *content;
@property (nonatomic, strong) WaftNotchButton *button;
@property (nonatomic, copy) NSString *payload;
@property (nonatomic, copy) NSString *done;
@property (nonatomic) BOOL opensLink;
@property (nonatomic) BOOL hovered;
@property (nonatomic) BOOL closing;
@property (nonatomic) BOOL copied;
@property (nonatomic, strong) NSDate *hideAt;
@property (nonatomic, strong) NSTimer *timer;
@property (nonatomic) CGPathRef foldedPath;
@property (nonatomic) CGPathRef openPath;
@property (nonatomic) CGPathRef copiedPath;
@property (nonatomic) NSRect copiedButtonFrame;
@end

static WaftNotch *current;

// Told once a code is on the clipboard, if anyone asked (the native client marks its letter read).
static void (*code_copied)(void);

// The shape hanging from the top edge: a body of `width` x `height` centred on `centre`,
// with concave ears where it meets the edge and round bottom corners.
static CGPathRef notch_path(CGFloat centre, CGFloat top, CGFloat width, CGFloat height, CGFloat ear, CGFloat corner) {
    ear = MIN(ear, height);
    corner = MIN(corner, MAX(0, MIN(height - ear, width / 2)));
    CGFloat left = centre - width / 2, right = centre + width / 2, bottom = top - height;
    CGMutablePathRef path = CGPathCreateMutable();
    CGPathMoveToPoint(path, NULL, left - ear, top);
    CGPathAddQuadCurveToPoint(path, NULL, left, top, left, top - ear);
    CGPathAddLineToPoint(path, NULL, left, bottom + corner);
    CGPathAddQuadCurveToPoint(path, NULL, left, bottom, left + corner, bottom);
    CGPathAddLineToPoint(path, NULL, right - corner, bottom);
    CGPathAddQuadCurveToPoint(path, NULL, right, bottom, right, bottom + corner);
    CGPathAddLineToPoint(path, NULL, right, top - ear);
    CGPathAddQuadCurveToPoint(path, NULL, right, top, right + ear, top);
    CGPathCloseSubpath(path);
    return path;
}

static BOOL reduce_motion(void) {
    return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
}

@implementation WaftNotch

- (void)dealloc {
    CGPathRelease(_foldedPath);
    CGPathRelease(_openPath);
    CGPathRelease(_copiedPath);
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *area in self.trackingAreas) [self removeTrackingArea:area];
    [self addTrackingArea:[[NSTrackingArea alloc]
        initWithRect:NSZeroRect
             options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
               owner:self
            userInfo:nil]];
}

- (void)mouseEntered:(NSEvent *)event { self.hovered = YES; }

- (void)mouseExited:(NSEvent *)event {
    self.hovered = NO;
    self.hideAt = [self.hideAt laterDate:[NSDate dateWithTimeIntervalSinceNow:kAfterLeave]];
}

- (void)tick {
    if (!self.hovered && [self.hideAt timeIntervalSinceNow] <= 0) [self fold];
}

- (void)press:(id)sender {
    if (self.closing || self.copied) return;
    if (self.opensLink) {
        NSURL *url = [NSURL URLWithString:self.payload];
        if ([url.scheme.lowercaseString isEqualToString:@"https"]) [NSWorkspace.sharedWorkspace openURL:url];
        [self fold];
        return;
    }
    [self copyCodeTo:NSPasteboard.generalPasteboard];
}

- (void)copyCodeTo:(NSPasteboard *)board {
    [board clearContents];
    // Clipboard managers leave concealed items out of their history.
    [board declareTypes:@[NSPasteboardTypeString, @"org.nspasteboard.ConcealedType"] owner:nil];
    if (![board setString:self.payload forType:NSPasteboardTypeString]) return;
    [board setString:@"" forType:@"org.nspasteboard.ConcealedType"];
    self.copied = YES;
    if (code_copied) code_copied();
    // The confirmation has its own deadline. Hovering or leaving cannot extend it.
    [self.timer invalidate];
    self.timer = [NSTimer timerWithTimeInterval:kCopiedFor target:self selector:@selector(fold) userInfo:nil repeats:NO];
    [NSRunLoop.mainRunLoop addTimer:self.timer forMode:NSRunLoopCommonModes];
    self.panel.ignoresMouseEvents = YES;
    for (NSView *view in self.content.subviews) {
        if (view != self.button) view.hidden = YES;
    }
    [self.button setWord:self.done symbol:@"checkmark"];
    self.button.layer.backgroundColor = NSColor.clearColor.CGColor;
    BOOL reduce = reduce_motion();
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
        context.duration = reduce ? 0 : 0.24;
        context.timingFunction = [CAMediaTimingFunction functionWithControlPoints:0.22 :1 :0.36 :1];
        self.button.animator.frame = self.copiedButtonFrame;
        CABasicAnimation *compact = [CABasicAnimation animationWithKeyPath:@"path"];
        compact.fromValue = (__bridge id)(self.shape.presentationLayer.path ?: self.shape.path);
        compact.toValue = (__bridge id)self.copiedPath;
        compact.duration = context.duration;
        compact.timingFunction = context.timingFunction;
        [self.shape removeAnimationForKey:@"grow"];
        self.shape.path = self.copiedPath;
        if (!reduce) [self.shape addAnimation:compact forKey:@"compact"];
    } completionHandler:nil];
}

- (void)fold {
    if (self.closing) return;
    self.closing = YES;
    [self.timer invalidate];
    self.timer = nil;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
        context.duration = 0.14;
        self.content.animator.alphaValue = 0;
    } completionHandler:nil];
    WaftNotch *notch = self;
    [CATransaction begin];
    [CATransaction setCompletionBlock:^{
        [notch.panel orderOut:nil];
        notch.panel.contentView = nil;
        if (current == notch) current = nil;
    }];
    if (reduce_motion()) {
        CABasicAnimation *fade = [CABasicAnimation animationWithKeyPath:@"opacity"];
        fade.fromValue = @1;
        fade.toValue = @0;
        fade.duration = 0.2;
        self.shape.opacity = 0;
        [self.shape addAnimation:fade forKey:@"fade"];
    } else {
        CABasicAnimation *shrink = [CABasicAnimation animationWithKeyPath:@"path"];
        shrink.fromValue = (__bridge id)self.shape.path;
        shrink.toValue = (__bridge id)self.foldedPath;
        shrink.duration = 0.24;
        shrink.beginTime = CACurrentMediaTime() + 0.04;
        shrink.fillMode = kCAFillModeBackwards;
        shrink.timingFunction = [CAMediaTimingFunction functionWithControlPoints:0.4 :0 :0.2 :1];
        self.shape.path = self.foldedPath;
        [self.shape addAnimation:shrink forKey:@"fold"];
        // The folded shape is the notch itself, or nothing; hide what remains of the shadow.
        CABasicAnimation *shadow = [CABasicAnimation animationWithKeyPath:@"shadowOpacity"];
        shadow.fromValue = @(self.shape.shadowOpacity);
        shadow.toValue = @0;
        shadow.duration = 0.28;
        self.shape.shadowOpacity = 0;
        [self.shape addAnimation:shadow forKey:@"shadow"];
    }
    [CATransaction commit];
}

@end

// Builds the panel for `frame`, open and ready to show; nothing is on screen yet.
static WaftNotch *make_notch(NSRect frame, CGFloat notchWidth, CGFloat notchHeight, CGFloat menuBar,
                             NSString *sender, NSString *caption, NSString *value, NSString *payload,
                             NSString *action, NSString *done, BOOL opensLink) {
    BOOL hasNotch = notchWidth > 0;
    // Without a camera notch, the shape grows out of the top edge, clear of the menu bar.
    CGFloat band = hasNotch ? notchHeight : MAX(menuBar, 24);
    if (!hasNotch) band = MIN(band, 30);
    CGFloat width = MAX(kMinWidth, notchWidth + 64);
    CGFloat height = band + kContentHeight;

    NSRect panelFrame = NSMakeRect(NSMidX(frame) - width / 2 - kEar - kMargin, NSMaxY(frame) - height - kMargin,
                                   width + 2 * (kEar + kMargin), height + kMargin);
    WaftNotchPanel *panel = [[WaftNotchPanel alloc]
        initWithContentRect:panelFrame
                  styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                    backing:NSBackingStoreBuffered
                      defer:NO];
    panel.releasedWhenClosed = NO;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = NO;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary
        | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    panel.hidesOnDeactivate = NO;
    panel.floatingPanel = YES;
    // After floatingPanel, which resets the level. Above the menu bar, which the shape overlaps.
    panel.level = NSScreenSaverWindowLevel;
    panel.becomesKeyOnlyIfNeeded = YES;
    panel.movable = NO;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    if (@available(macOS 10.14, *)) panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    [panel setFrame:panelFrame display:NO];

    NSRect bounds = NSMakeRect(0, 0, panelFrame.size.width, panelFrame.size.height);
    WaftNotch *notch = [[WaftNotch alloc] initWithFrame:bounds];
    notch.wantsLayer = YES;
    notch.panel = panel;
    notch.payload = payload;
    notch.done = done;
    notch.opensLink = opensLink;
    panel.contentView = notch;

    CGFloat centre = NSMidX(bounds), top = NSMaxY(bounds);
    notch.openPath = notch_path(centre, top, width, height, kEar, kCorner);
    notch.foldedPath = hasNotch ? notch_path(centre, top, notchWidth, notchHeight, 6, 10)
                            : notch_path(centre, top, width * 0.5, 0, 0, 0);

    CAShapeLayer *shape = [CAShapeLayer layer];
    shape.frame = bounds;
    shape.fillColor = NSColor.blackColor.CGColor;
    shape.path = notch.openPath;
    shape.shadowColor = NSColor.blackColor.CGColor;
    shape.shadowOpacity = 0.35;
    shape.shadowRadius = 12;
    shape.shadowOffset = CGSizeMake(0, -3);
    [notch.layer addSublayer:shape];
    notch.shape = shape;

    // What the letter holds, below the notch.
    CGFloat left = centre - width / 2 + 20, right = centre + width / 2 - 20;
    CGFloat middle = top - band - kContentHeight / 2 + 4;
    NSView *content = [[NSView alloc] initWithFrame:bounds];
    content.wantsLayer = YES;
    content.alphaValue = 0;
    [notch addSubview:content];
    notch.content = content;

    NSView *badge = [[NSView alloc] initWithFrame:NSMakeRect(left, middle - 17, 34, 34)];
    badge.wantsLayer = YES;
    badge.layer.cornerRadius = 17;
    badge.layer.backgroundColor = [NSColor colorWithWhite:1 alpha:0.13].CGColor;
    NSImage *glyph = symbol(opensLink ? @"link" : @"key.fill", 15, NSFontWeightSemibold);
    if (glyph) {
        NSImageView *icon = [NSImageView imageViewWithImage:glyph];
        icon.frame = badge.bounds;
        icon.imageScaling = NSImageScaleNone;
        if (@available(macOS 10.14, *)) icon.contentTintColor = NSColor.whiteColor;
        [badge addSubview:icon];
    }
    [content addSubview:badge];

    WaftNotchButton *button = [[WaftNotchButton alloc] initWithFrame:NSZeroRect];
    button.bordered = NO;
    button.wantsLayer = YES;
    button.layer.cornerRadius = 15;
    button.target = notch;
    button.action = @selector(press:);
    notch.button = button;
    [button setWord:action symbol:opensLink ? @"arrow.up.right" : @"doc.on.doc"];
    [button paint];
    // Wide enough for either word, so the capsule keeps its size when Copy becomes Copied.
    CGFloat buttonWidth = [button fittingWidth];
    [button setWord:done symbol:opensLink ? @"arrow.up.right" : @"checkmark"];
    buttonWidth = MAX(84, MAX(buttonWidth, [button fittingWidth]));
    [button setWord:action symbol:opensLink ? @"arrow.up.right" : @"doc.on.doc"];
    button.frame = NSMakeRect(right - buttonWidth, middle - 15, buttonWidth, 30);
    CGFloat compactWidth = MAX(notchWidth + 24, buttonWidth + 32);
    notch.copiedPath = notch_path(centre, top, compactWidth, band + 38, kEar, 18);
    notch.copiedButtonFrame = NSMakeRect(centre - buttonWidth / 2, top - band - 32, buttonWidth, 30);
    [content addSubview:button];

    CGFloat textLeft = left + 34 + 12, textWidth = right - buttonWidth - 14 - textLeft;
    NSString *heading = sender.length ? [NSString stringWithFormat:@"%@ · %@", sender, caption] : caption;
    NSTextField *from = label(heading, [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium], 0.6);
    from.frame = NSMakeRect(textLeft, middle + 6, textWidth, 16);
    [content addSubview:from];
    NSTextField *shown = label(value,
        opensLink ? [NSFont systemFontOfSize:16 weight:NSFontWeightSemibold]
                  : [NSFont monospacedDigitSystemFontOfSize:24 weight:NSFontWeightSemibold], 1);
    if (!opensLink) {
        NSMutableAttributedString *spaced = [shown.attributedStringValue mutableCopy];
        [spaced addAttribute:NSKernAttributeName value:@1.2 range:NSMakeRange(0, spaced.length)];
        shown.attributedStringValue = spaced;
    }
    shown.frame = NSMakeRect(textLeft, opensLink ? middle - 18 : middle - 24, textWidth, opensLink ? 22 : 30);
    [content addSubview:shown];

    return notch;
}

static void show_notch(NSString *sender, NSString *caption, NSString *value, NSString *payload,
                       NSString *action, NSString *done, BOOL opensLink) {
    if (current) {
        [current.timer invalidate];
        [current.panel orderOut:nil];
        current.panel.contentView = nil;
        current = nil;
    }

    // The screen the reader is looking at: the one with the pointer.
    NSScreen *screen = NSScreen.mainScreen;
    NSPoint pointer = NSEvent.mouseLocation;
    for (NSScreen *candidate in NSScreen.screens) {
        if (NSMouseInRect(pointer, candidate.frame, NO)) { screen = candidate; break; }
    }
    if (!screen) return;
    NSRect frame = screen.frame;

    CGFloat notchWidth = 0, notchHeight = 0;
    if (@available(macOS 12.0, *)) {
        NSRect left = screen.auxiliaryTopLeftArea, right = screen.auxiliaryTopRightArea;
        if (screen.safeAreaInsets.top > 0 && left.size.width > 0 && right.size.width > 0) {
            notchWidth = frame.size.width - left.size.width - right.size.width;
            notchHeight = screen.safeAreaInsets.top;
        }
    }
    WaftNotch *notch = make_notch(frame, notchWidth, notchHeight, NSMaxY(frame) - NSMaxY(screen.visibleFrame),
                                  sender, caption, value, payload, action, done, opensLink);
    WaftNotchPanel *panel = notch.panel;
    CAShapeLayer *shape = notch.shape;

    current = notch;
    [panel orderFrontRegardless];

    if (reduce_motion()) {
        CABasicAnimation *fade = [CABasicAnimation animationWithKeyPath:@"opacity"];
        fade.fromValue = @0;
        fade.toValue = @1;
        fade.duration = 0.2;
        [shape addAnimation:fade forKey:@"fade"];
    } else {
        CASpringAnimation *grow = [CASpringAnimation animationWithKeyPath:@"path"];
        grow.fromValue = (__bridge id)notch.foldedPath;
        grow.toValue = (__bridge id)notch.openPath;
        grow.mass = 1;
        grow.stiffness = 240;
        grow.damping = 21;
        grow.initialVelocity = 0;
        grow.duration = grow.settlingDuration;
        [shape addAnimation:grow forKey:@"grow"];
        CABasicAnimation *shadow = [CABasicAnimation animationWithKeyPath:@"shadowOpacity"];
        shadow.fromValue = @0;
        shadow.toValue = @(shape.shadowOpacity);
        shadow.duration = 0.4;
        [shape addAnimation:shadow forKey:@"shadow"];
    }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.14 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        if (notch.closing) return;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.26;
            context.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
            notch.content.animator.alphaValue = 1;
        } completionHandler:nil];
    });

    notch.hideAt = [NSDate dateWithTimeIntervalSinceNow:kShownFor];
    notch.timer = [NSTimer scheduledTimerWithTimeInterval:0.25 target:notch selector:@selector(tick) userInfo:nil repeats:YES];
    // Keep counting down while a menu is open or the pointer is dragging.
    [NSRunLoop.mainRunLoop addTimer:notch.timer forMode:NSRunLoopCommonModes];
}

static NSString *text(const char *value) {
    return value ? ([NSString stringWithUTF8String:value] ?: @"") : @"";
}

void waft_notch_show(const char *sender, const char *caption, const char *value, const char *payload,
                     const char *action, const char *done, bool opens_link) {
    @autoreleasepool {
        show_notch(text(sender), text(caption), text(value), text(payload), text(action), text(done), opens_link);
    }
}
