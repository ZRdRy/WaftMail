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
int waft_date_picker_click(void *handle, double x, double y)
{
    WaftDatePicker *picker = (__bridge WaftDatePicker *)handle;
    NSWindow *window = picker.window;
    NSPoint point = NSMakePoint(x, NSHeight(window.frame) - y);
    NSTimeInterval now = [[NSProcessInfo processInfo] systemUptime];
    NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:point modifierFlags:0 timestamp:now
                                   windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
    NSEvent *up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp location:point modifierFlags:0 timestamp:now
                                 windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:0];
    // The picker follows the press in a loop of its own that waits for the release, as AppKit
    // controls do: the release is queued first, for that loop to find, or the press never
    // returns (where the system reports no button down, as on CI's machines, the loop waits).
    [NSApp postEvent:up atStart:YES];
    [window sendEvent:down];
    // Where the press was taken without such a loop (a click recogniser, which waits for the
    // release through the window), the release is still queued: it goes the same way now.
    // 1: the press's loop took the release; 2: it was handed over here.
    NSEvent *left = [NSApp nextEventMatchingMask:NSEventMaskLeftMouseUp untilDate:[NSDate distantPast] inMode:NSDefaultRunLoopMode dequeue:YES];
    if (!left)
        return 1;
    [window sendEvent:left];
    return 2;
}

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
    return picker.window.isVisible && picker.window.parentWindow != nil;
}
