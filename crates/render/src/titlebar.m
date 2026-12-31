// The AppKit half of titlebar.rs, which says what each of these is for.
//
// SDL has no word for any of this: it makes an ordinary titled window, and puts its
// own style back on it when it comes out of full screen. So what is asked for here is
// asked for again every frame, and each step looks before it writes.

#import <AppKit/AppKit.h>
#import <objc/runtime.h>

@interface ZemacsTitlebar : NSObject {
@public
    __weak NSWindow *window;
    // How tall the strip is, and the stretches of it that are something to click:
    // pairs of x. All in points from the top left corner.
    double height;
    NSData *taken;
    // The lights being watched, and what is watching each.
    NSMapTable *watching;
    BOOL again;
}
@end

static const void *kTitlebar = &kTitlebar;
// Where the first light goes. AppKit's own for a title bar about this tall.
static const CGFloat kLead = 12;

static BOOL full(NSWindow *w) { return (w.styleMask & NSWindowStyleMaskFullScreen) != 0; }

@implementation ZemacsTitlebar

/// The three lights, in the middle of the strip.
///
/// AppKit puts them back in the middle of a bar 28 points tall whenever it lays that
/// bar out: at every step of a resize, when the title changes, after we have drawn.
/// So each says when it has been moved, and is moved again before it is seen.
- (void)place {
    NSWindow *w = window;
    if (!w || full(w)) return;
    CGFloat x = kLead;
    for (NSWindowButton which = NSWindowCloseButton; which <= NSWindowZoomButton; which++) {
        NSButton *b = [w standardWindowButton:which];
        NSView *bar = b.superview;
        if (!bar) continue;
        if (![watching objectForKey:b]) {
            __weak ZemacsTitlebar *weak = self;
            b.postsFrameChangedNotifications = YES;
            id o = [NSNotificationCenter.defaultCenter addObserverForName:NSViewFrameDidChangeNotification object:b queue:nil usingBlock:^(NSNotification *_) { [weak moved]; }];
            [watching setObject:o forKey:b];
        }
        CGFloat h = b.frame.size.height;
        // No lower than the bar they are in reaches, which would cut them off.
        CGFloat top = MAX(0, MIN((height - h) / 2, bar.frame.size.height - h));
        NSPoint to = { x, bar.isFlipped ? top : bar.frame.size.height - top - h };
        if (!NSEqualPoints(b.frame.origin, to)) [b setFrameOrigin:to];
        x += 20;
    }
}

/// A light has been moved. The last of the three is still being laid out when it says
/// so, and what we do then is written over: hence the second time.
- (void)moved {
    [self place];
    if (again) return;
    again = YES;
    __weak ZemacsTitlebar *weak = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        ZemacsTitlebar *t = weak;
        [t place];
        if (t) t->again = NO;
    });
}

/// Whether a click at `at`, in the window's coordinates, is on the strip and on
/// nothing in it.
- (BOOL)bare:(NSPoint)at {
    NSWindow *w = window;
    NSView *content = w.contentView;
    double y = NSMaxY(content.frame) - at.y;
    if (full(w) || y < 0 || y >= height) return NO;
    // The lights are over the content, and are their own business.
    if (![[content.superview hitTest:[content.superview convertPoint:at fromView:nil]] isDescendantOf:content]) return NO;
    const double *x = taken.bytes;
    for (NSUInteger i = 0; i + 1 < taken.length / sizeof(double); i += 2)
        if (at.x >= x[i] && at.x < x[i + 1]) return NO;
    return YES;
}

/// What a double click on a title bar does here: a choice in System Settings.
- (void)twice {
    NSString *does = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"];
    if ([does isEqualToString:@"None"]) return;
    if ([does isEqualToString:@"Minimize"]) [window miniaturize:nil];
    else [window zoom:nil];
}

@end

static BOOL no(id self, SEL sel) { return NO; }

/// The mouse going down, before SDL hears of it. On the bare strip it is the
/// window's, and SDL would have no way to give the event back.
static NSEvent *pressed(NSEvent *e) {
    NSWindow *w = e.window;
    ZemacsTitlebar *t = w ? objc_getAssociatedObject(w, kTitlebar) : nil;
    if (!t || ![t bare:e.locationInWindow]) return e;
    if (e.clickCount == 2) [t twice];
    else {
        // ⌘ moves a window without bringing it forward, everywhere on a Mac.
        if (!w.isKeyWindow && !(e.modifierFlags & NSEventModifierFlagCommand)) [w makeKeyAndOrderFront:nil];
        [w performWindowDragWithEvent:e];
    }
    return nil;
}

/// Keep W as titlebar.rs wants it. Answers how far in from the left its lights reach,
/// which is nowhere in full screen, where there are none.
double zemacs_titlebar_keep(void *win, double height, const double *taken, size_t n, const double ground[3], bool dark) {
    NSWindow *w = (__bridge NSWindow *)win;
    ZemacsTitlebar *t = objc_getAssociatedObject(w, kTitlebar);
    if (!t) {
        t = [ZemacsTitlebar new];
        t->window = w;
        objc_setAssociatedObject(w, kTitlebar, t, OBJC_ASSOCIATION_RETAIN);
        w.titlebarAppearsTransparent = YES;
        w.titleVisibility = NSWindowTitleHidden;
        w.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            // SDL's view says a drag on it may move the window, which is true of the
            // part of it under the title bar: a tab dragged would take the window
            // along. `pressed` says where a window is taken hold of.
            class_replaceMethod([w.contentView class], @selector(mouseDownCanMoveWindow), (IMP)no, "c@:");
            [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown handler:^(NSEvent *e) { return pressed(e); }];
        });
        t->watching = [NSMapTable weakToStrongObjectsMapTable];
    }
    t->height = height;
    t->taken = [NSData dataWithBytes:taken length:n * sizeof(double)];
    // Not while it is full, when the style is SDL's and the change of screens' own.
    if (!full(w) && !(w.styleMask & NSWindowStyleMaskFullSizeContentView)) w.styleMask |= NSWindowStyleMaskFullSizeContentView;
    // The lights of a window that is not in front are grey, and which grey is a
    // question of light or dark. The colour is what a resize shows before we draw.
    NSAppearanceName name = dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua;
    if (![w.appearance.name isEqualToString:name]) w.appearance = [NSAppearance appearanceNamed:name];
    NSColor *c = [NSColor colorWithSRGBRed:ground[0] green:ground[1] blue:ground[2] alpha:1];
    if (![w.backgroundColor isEqual:c]) w.backgroundColor = c;
    [t place];
    return full(w) ? 0 : kLead + 2 * 20 + 14;
}

/// The window is going away, and its observers with it.
void zemacs_titlebar_drop(void *win) {
    NSWindow *w = (__bridge NSWindow *)win;
    ZemacsTitlebar *t = objc_getAssociatedObject(w, kTitlebar);
    for (id o in t->watching.objectEnumerator) [NSNotificationCenter.defaultCenter removeObserver:o];
    objc_setAssociatedObject(w, kTitlebar, nil, OBJC_ASSOCIATION_RETAIN);
}
