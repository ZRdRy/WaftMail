// The calendar WebKit opens under a date field on macOS (WebKit's
// Source/WebKit/UIProcess/mac/WebDateTimePickerMac.mm), built as WebKit builds it: AppKit's
// NSDatePicker in its calendar style (year, month and day), 139 by 148 points, in a borderless
// child window of the page's window whose top left corner is the field's bottom left. The
// window never takes the keyboard (the field keeps it), has the window shadow, draws the
// control background 0.5pt in from its sides, square at the top left where it meets the field
// and rounded 10pt elsewhere, and follows the page's light or dark appearance. Captured beside
// WebKit's own calendar (same value, limit and place) it matches it pixel for pixel. The picker reads and writes wall-clock dates as
// UTC timestamps, as WebKit gives it them, so the time zone plays no part.
//
// Called from src/datetime_popover.rs on the main thread.
#import <Cocoa/Cocoa.h>

static const CGFloat kCalendarWidth = 139;
static const CGFloat kCalendarHeight = 148;
static const CGFloat kCalendarCornerRadius = 10;
static const CGFloat kWindowBorderSize = 0.5;

typedef void (*WaftDateChosen)(double ms);

@interface WaftDatePickerWindow : NSWindow
#ifdef WAFT_CALENDAR_TEST
@property (nonatomic, strong) NSEvent *testPress;
@property (nonatomic) NSTimeInterval testReadySince;
@property (nonatomic) BOOL testWindowDown;
@property (nonatomic) BOOL testDown;
@property (nonatomic) BOOL testAction;
#endif
@end

@implementation WaftDatePickerWindow
- (instancetype)initWithContentRect:(NSRect)rect styleMask:(NSWindowStyleMask)style backing:(NSBackingStoreType)backing defer:(BOOL)defer
{
    self = [super initWithContentRect:rect styleMask:NSWindowStyleMaskBorderless backing:backing defer:defer];
    if (!self)
        return nil;
    [self setAllowsToolTipsWhenApplicationIsInactive:NO];
    [self setHasShadow:YES];
    [self setMovable:NO];
    [self setBackgroundColor:[NSColor clearColor]];
    [self setOpaque:NO];
    [self setTitleVisibility:NSWindowTitleHidden];
    [self setTitlebarAppearsTransparent:YES];
    [self setReleasedWhenClosed:NO];
    return self;
}

- (BOOL)canBecomeKeyWindow
{
    return NO;
}

- (BOOL)hasKeyAppearance
{
    return YES;
}

#ifdef WAFT_CALENDAR_TEST
- (void)sendEvent:(NSEvent *)event
{
    if (event.type == NSEventTypeLeftMouseDown && self.testPress && event.eventNumber == self.testPress.eventNumber)
        self.testWindowDown = YES;
    [super sendEvent:event];
}

// AppKit can poll the pointer between mouseDown and mouseUp while tracking a day.
// The test posts window events without moving the system cursor. Keep polls in
// this window consistent with those events for the duration of that press.
- (NSPoint)mouseLocationOutsideOfEventStream
{
    return self.testPress ? self.testPress.locationInWindow : [super mouseLocationOutsideOfEventStream];
}
#endif
@end

@interface WaftDatePickerBackdrop : NSView
@end

@implementation WaftDatePickerBackdrop
- (void)drawRect:(NSRect)dirtyRect
{
    [NSGraphicsContext saveGraphicsState];
    [[NSColor controlBackgroundColor] setFill];

    NSRect rect = NSInsetRect(self.bounds, kWindowBorderSize, 0);
    NSPoint topLeft = NSMakePoint(NSMinX(rect), NSMaxY(rect));
    NSPoint topRight = NSMakePoint(NSMaxX(rect), NSMaxY(rect));
    NSPoint bottomRight = NSMakePoint(NSMaxX(rect), NSMinY(rect));
    NSPoint bottomLeft = NSMakePoint(NSMinX(rect), NSMinY(rect));

    NSBezierPath *path = [NSBezierPath bezierPath];
    [path moveToPoint:topLeft];
    [path lineToPoint:NSMakePoint(topRight.x - kCalendarCornerRadius, topRight.y)];
    [path curveToPoint:NSMakePoint(topRight.x, topRight.y - kCalendarCornerRadius) controlPoint1:topRight controlPoint2:topRight];
    [path lineToPoint:NSMakePoint(bottomRight.x, bottomRight.y + kCalendarCornerRadius)];
    [path curveToPoint:NSMakePoint(bottomRight.x - kCalendarCornerRadius, bottomRight.y) controlPoint1:bottomRight controlPoint2:bottomRight];
    [path lineToPoint:NSMakePoint(bottomLeft.x + kCalendarCornerRadius, bottomLeft.y)];
    [path curveToPoint:NSMakePoint(bottomLeft.x, bottomLeft.y + kCalendarCornerRadius) controlPoint1:bottomLeft controlPoint2:bottomLeft];
    [path lineToPoint:topLeft];
    [path fill];

    [NSGraphicsContext restoreGraphicsState];
}
@end

// WebKit's WKEscapeHandlingDatePicker takes the first responder only when the calendar was
// opened from the keyboard; opened by a click (the only way here) it never does, so AppKit
// doesn't make it the first responder as its window comes on screen, and the chosen day is
// drawn on a grey square rather than in the accent colour.
@interface WaftCalendarView : NSDatePicker
@end

@implementation WaftCalendarView
#ifdef WAFT_CALENDAR_TEST
- (void)mouseDown:(NSEvent *)event
{
    WaftDatePickerWindow *window = (WaftDatePickerWindow *)self.window;
    if (!window.testPress || event.eventNumber != window.testPress.eventNumber) {
        [super mouseDown:event];
        return;
    }
    window.testDown = YES;
    @try {
        [super mouseDown:event];
    } @finally {
        window.testPress = nil;
    }
}
#endif
- (BOOL)acceptsFirstResponder
{
    return NO;
}
@end

@interface WaftDatePicker : NSObject
@property (nonatomic, strong) WaftDatePickerWindow *window;
@property (nonatomic, strong) NSDatePicker *picker;
@property (nonatomic, weak) NSView *view;
@property (nonatomic) WaftDateChosen chosen;
@property (nonatomic) double minimum;
@property (nonatomic) double maximum;
@end

@implementation WaftDatePicker
/// The field's rectangle (in the view's top-left coordinates) on the screen.
- (NSRect)screenRectOf:(NSRect)anchor
{
    NSView *view = self.view;
    if (![view isFlipped])
        anchor.origin.y = NSHeight(view.bounds) - NSMaxY(anchor);
    NSRect inWindow = [view convertRect:anchor toView:nil];
    return [view.window convertRectToScreen:inWindow];
}

- (void)placeUnder:(NSRect)anchor
{
    NSRect field = [self screenRectOf:anchor];
    NSRect frame = NSMakeRect(NSMinX(field), NSMinY(field) - kCalendarHeight, kCalendarWidth, kCalendarHeight);
    if (!NSEqualRects(frame, self.window.frame))
        [self.window setFrame:frame display:YES];
}

/// An empty value shows now, inside the limits (`initialDateForEmptyValue`).
- (NSDate *)initialDateForEmptyValue
{
    NSDate *now = [NSDate date];
    now = [now dateByAddingTimeInterval:[[NSTimeZone defaultTimeZone] secondsFromGMTForDate:now]];
    NSDate *minDate = [NSDate dateWithTimeIntervalSince1970:self.minimum / 1000.0];
    NSDate *maxDate = [NSDate dateWithTimeIntervalSince1970:self.maximum / 1000.0];
    if ([now compare:minDate] == NSOrderedAscending)
        return minDate;
    if ([now compare:maxDate] == NSOrderedDescending)
        return maxDate;
    return now;
}

- (void)updateValue:(double)value minimum:(double)minimum maximum:(double)maximum dark:(bool)dark
{
    self.minimum = minimum;
    self.maximum = maximum;
    // Dark Aqua is macOS 10.14's; 10.13 has only the light appearance.
    NSAppearanceName name = NSAppearanceNameAqua;
    if (@available(macOS 10.14, *)) {
        if (dark)
            name = NSAppearanceNameDarkAqua;
    }
    [self.window setAppearance:[NSAppearance appearanceNamed:name]];
    if (isnan(value))
        [self.picker setDateValue:[self initialDateForEmptyValue]];
    else
        [self.picker setDateValue:[NSDate dateWithTimeIntervalSince1970:value / 1000.0]];
    [self.picker setMinDate:[NSDate dateWithTimeIntervalSince1970:minimum / 1000.0]];
    [self.picker setMaxDate:[NSDate dateWithTimeIntervalSince1970:maximum / 1000.0]];
}

- (void)didChooseDate:(id)sender
{
    if (sender != self.picker || !self.chosen)
        return;
#ifdef WAFT_CALENDAR_TEST
    if (self.window.testDown)
        self.window.testAction = YES;
#endif
    self.chosen([[self.picker dateValue] timeIntervalSince1970] * 1000.0);
}
@end

void *waft_date_picker_show(void *ns_view, double x, double y, double w, double h, double value, double minimum, double maximum, bool dark,
                            WaftDateChosen chosen)
{
    NSView *view = (__bridge NSView *)ns_view;
    if (!view.window)
        return NULL;
    WaftDatePicker *picker = [[WaftDatePicker alloc] init];
    picker.view = view;
    picker.chosen = chosen;
    picker.window = [[WaftDatePickerWindow alloc] initWithContentRect:NSZeroRect styleMask:NSWindowStyleMaskBorderless
                                                              backing:NSBackingStoreBuffered defer:NO];
    [picker placeUnder:NSMakeRect(x, y, w, h)];

    NSTimeZone *utc = [NSTimeZone timeZoneWithName:@"UTC"];
    picker.picker = [[WaftCalendarView alloc] initWithFrame:NSMakeRect(0, 0, kCalendarWidth, kCalendarHeight)];
    [picker.picker setBezeled:NO];
    [picker.picker setDrawsBackground:NO];
    [picker.picker setDatePickerStyle:NSDatePickerStyleClockAndCalendar];
    [picker.picker setDatePickerElements:NSDatePickerElementFlagYearMonthDay];
    [picker.picker setTimeZone:utc];
    [picker.picker setTarget:picker];
    [picker.picker setAction:@selector(didChooseDate:)];
    [picker.picker setFocusRingType:NSFocusRingTypeNone];

    WaftDatePickerBackdrop *backdrop = [[WaftDatePickerBackdrop alloc] initWithFrame:NSMakeRect(0, 0, kCalendarWidth, kCalendarHeight)];
    [picker.window setContentView:backdrop];
    [backdrop addSubview:picker.picker];

    [picker updateValue:value minimum:minimum maximum:maximum dark:dark];
    [view.window addChildWindow:picker.window ordered:NSWindowAbove];
    return (__bridge_retained void *)picker;
}

void waft_date_picker_update(void *handle, double x, double y, double w, double h, double value, double minimum, double maximum, bool dark)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    if (picker.view.window)
        [picker placeUnder:NSMakeRect(x, y, w, h)];
    [picker updateValue:value minimum:minimum maximum:maximum dark:dark];
}

void waft_date_picker_close(void *handle)
{
    WaftDatePicker *picker = (__bridge_transfer WaftDatePicker *)handle;
    [picker.picker setTarget:nil];
    [picker.picker setAction:nil];
    picker.chosen = NULL;
    [picker.window.parentWindow removeChildWindow:picker.window];
    [picker.window orderOut:nil];
    [picker.window close];
}

// For tests/calendar_e2e.rs: a click at (x, y) points from the calendar's top left, sent to its
// window as a person's would arrive; the picker's date; whether the window is on screen.
static const NSTimeInterval kPressDuration = 0.04;

void waft_date_picker_click(void *handle, double x, double y)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    WaftDatePickerWindow *window = picker.window;
    NSPoint point = NSMakePoint(x, NSHeight(window.frame) - y);
    [window displayIfNeeded];
    NSTimeInterval now = [[NSProcessInfo processInfo] systemUptime];
    static NSInteger pressNumber = 0;
    NSInteger number = ++pressNumber;
    NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:point modifierFlags:0 timestamp:now - kPressDuration
                                   windowNumber:window.windowNumber context:nil eventNumber:number clickCount:1 pressure:1];
    NSEvent *held = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDragged location:point modifierFlags:0 timestamp:now - kPressDuration / 2
                                   windowNumber:window.windowNumber context:nil eventNumber:number clickCount:1 pressure:1];
    NSEvent *up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:point modifierFlags:0 timestamp:now
                                 windowNumber:window.windowNumber context:nil eventNumber:number clickCount:1 pressure:0];
#ifdef WAFT_CALENDAR_TEST
    window.testWindowDown = NO;
    window.testDown = NO;
    window.testAction = NO;
    window.testPress = down;
#endif
    // Let NSApplication dispatch the press after the GPUI update returns.
    // Sending it directly to NSWindow leaves NSApp.currentEvent unrelated
    // to the press. Queue in reverse order so the cell's tracking loop has
    // both a held sample at the same point and its release. Only this app's
    // event queue is involved. Never move the pointer or the child window.
    [NSApp postEvent:up atStart:YES];
    [NSApp postEvent:held atStart:YES];
    [NSApp postEvent:down atStart:YES];
}

#ifdef WAFT_CALENDAR_TEST
bool waft_date_picker_click_completed(void *handle)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    return picker.window.testWindowDown && picker.window.testDown && picker.window.testAction;
}
#endif

// The class of the view under `x`, `y` (from the calendar's top left), for the test's log.
void waft_date_picker_hit(void *handle, double x, double y, char *out, unsigned long size)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    NSView *content = picker.window.contentView;
    NSPoint point = [content convertPoint:NSMakePoint(x, NSHeight(picker.window.frame) - y) fromView:nil];
    NSView *hit = [content hitTest:point];
    strlcpy(out, hit ? NSStringFromClass([hit class]).UTF8String : "none", size);
}

// Where a day of the month the calendar shows is drawn, from its top left: the grid starts
// with the week of the 1st, on the calendar's first weekday (Sunday or Monday by the region),
// in cells 18pt square from 15, 47 (measured on AppKit's calendar). False for another month.
bool waft_date_picker_day_point(void *handle, int year, int month, int day, double *x, double *y)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    NSCalendar *calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    calendar.timeZone = picker.picker.timeZone;
    calendar.firstWeekday = (picker.picker.calendar ?: [NSCalendar currentCalendar]).firstWeekday;
    NSDateComponents *shown = [calendar components:NSCalendarUnitYear | NSCalendarUnitMonth fromDate:picker.picker.dateValue];
    if (shown.year != year || shown.month != month)
        return false;
    NSDateComponents *first = [[NSDateComponents alloc] init];
    first.year = year;
    first.month = month;
    first.day = 1;
    NSInteger weekday = [calendar component:NSCalendarUnitWeekday fromDate:[calendar dateFromComponents:first]];
    NSInteger index = (weekday - (NSInteger)calendar.firstWeekday + 7) % 7 + day - 1;
    *x = 15 + 18 * (index % 7);
    *y = 47 + 18 * (index / 7);
    // AppKit's calendar is laid out differently on other releases. To locate
    // the day as AppKit draws it, draw a separate control with
    // the day chosen and with the same weekday two weeks off, and the day is the middle of the
    // pixels that differ in the first group of rows (or the second, for the later day).
    // Never change the live picker's selection, min/max or target while
    // locating a cell. That could perturb tracking or deliver a stale action.
    NSDatePicker *live = picker.picker;
    NSDatePicker *view = [[WaftCalendarView alloc] initWithFrame:live.frame];
    view.bezeled = live.isBezeled;
    view.drawsBackground = live.drawsBackground;
    view.datePickerStyle = live.datePickerStyle;
    view.datePickerElements = live.datePickerElements;
    view.locale = live.locale;
    view.calendar = live.calendar;
    view.timeZone = live.timeZone;
    view.focusRingType = live.focusRingType;
    NSDateComponents *at = [calendar components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay | NSCalendarUnitHour | NSCalendarUnitMinute
                                       fromDate:live.dateValue];
    at.year = year;
    at.month = month;
    NSInteger other = day <= 14 ? day + 14 : day - 14;
    NSBitmapImageRep * (^drawn)(NSInteger) = ^NSBitmapImageRep *(NSInteger d) {
        at.day = d;
        view.dateValue = [calendar dateFromComponents:at];
        [view layoutSubtreeIfNeeded];
        NSBitmapImageRep *rep = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
        [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
        return rep;
    };
    NSBitmapImageRep *a, *b;
    [live.superview addSubview:view positioned:NSWindowBelow relativeTo:live];
    @try {
        a = drawn(day);
        b = drawn(other);
    } @finally {
        [view removeFromSuperview];
    }
    if (a.pixelsWide != b.pixelsWide || a.pixelsHigh != b.pixelsHigh || a.bitsPerPixel != b.bitsPerPixel || a.bitsPerPixel < 24)
        return true;
    NSInteger w = a.pixelsWide, h = a.pixelsHigh, bpp = a.bitsPerPixel / 8;
    NSInteger rowFirst[2] = {-1, -1}, rowLast[2] = {-1, -1}, colFirst[2] = {w, w}, colLast[2] = {-1, -1};
    int group = -1;
    NSInteger lastRow = -10;
    for (NSInteger r = 0; r < h; r++) {
        unsigned char *pa = a.bitmapData + r * a.bytesPerRow, *pb = b.bitmapData + r * b.bytesPerRow;
        BOOL any = NO;
        for (NSInteger c = 0; c < w; c++) {
            BOOL differs = NO;
            for (NSInteger k = 0; k < 3; k++)
                differs |= abs((int)pa[c * bpp + k] - (int)pb[c * bpp + k]) > 24;
            if (!differs)
                continue;
            if (!any) {
                any = YES;
                if (r > lastRow + 1) {
                    if (++group > 1)
                        return true;
                    rowFirst[group] = r;
                }
            }
            colFirst[group] = MIN(colFirst[group], c);
            colLast[group] = MAX(colLast[group], c);
        }
        if (any) {
            rowLast[group] = r;
            lastRow = r;
        }
    }
    if (group != 1)
        return true;
    int mine = day < other ? 0 : 1;
    CGFloat scale = (CGFloat)w / NSWidth(view.bounds);
    NSPoint origin = [live convertPoint:NSMakePoint(0, live.isFlipped ? 0 : NSHeight(live.bounds)) toView:nil];
    *x = origin.x + (colFirst[mine] + colLast[mine] + 1) / 2.0 / scale;
    *y = NSHeight(picker.window.frame) - origin.y + (rowFirst[mine] + rowLast[mine] + 1) / 2.0 / scale;
    return true;
}

// The calendar's region and first weekday, and whether the app is active, for the test's log.
void waft_date_picker_describe(void *handle, char *out, unsigned long size)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    NSCalendar *calendar = picker.picker.calendar ?: [NSCalendar currentCalendar];
    NSLocale *locale = picker.picker.locale ?: [NSLocale currentLocale];
    NSRect frame = picker.window.frame;
    NSString *text = [NSString stringWithFormat:@"locale %@, first weekday %lu, app active %d, window %.0fx%.0f, scale %.0f",
                                                locale.localeIdentifier, (unsigned long)calendar.firstWeekday, (int)NSApp.isActive,
                                                NSWidth(frame), NSHeight(frame), picker.window.backingScaleFactor];
#ifdef WAFT_CALENDAR_TEST
    text = [text stringByAppendingFormat:@", parent key %d, visible %d, window down %d, picker down %d, action %d",
            (int)picker.window.parentWindow.isKeyWindow, (int)picker.window.isVisible,
            (int)picker.window.testWindowDown, (int)picker.window.testDown, (int)picker.window.testAction];
#endif
    strlcpy(out, text.UTF8String, size);
}

double waft_date_picker_value(void *handle)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    return [[picker.picker dateValue] timeIntervalSince1970] * 1000.0;
}

bool waft_date_picker_shown(void *handle)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
#ifdef WAFT_CALENDAR_TEST
    // The borderless child never becomes key. Keep the entire synthetic press,
    // including its backdated mouseDown, after the parent has gained focus.
    WaftDatePickerWindow *window = picker.window;
    if (!NSApp.isActive || !window.parentWindow.isKeyWindow || !window.isVisible || window.windowNumber <= 0) {
        window.testReadySince = 0;
        return false;
    }
    NSTimeInterval now = [[NSProcessInfo processInfo] systemUptime];
    if (!window.testReadySince)
        window.testReadySince = now;
    return now - window.testReadySince >= kPressDuration;
#else
    return picker.window.isVisible && picker.window.parentWindow != nil;
#endif
}
