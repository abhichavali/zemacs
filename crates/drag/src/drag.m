// Files carried out of a window by the pointer: AppKit's dragging session, the
// picture of what is in hand, and the light on what is under it.
//
// Everything that moves is AppKit's. It carries the pictures, gathers several
// into a stack with a count on it, puts the green plus on the pointer when the
// drop would copy, and flies them back when nobody takes them. What is here is
// what it cannot know: which files, what they look like, and what a drop on one
// of our own windows would mean.
//
// Main thread only, as all of AppKit is.

#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <stdbool.h>
#include <sys/stat.h>

// --- what `lib.rs` hands over; the two must match ---------------------------

// Points from the top left corner of a window's content.
typedef struct { double x, y, w, h; } ZRect;
// `row` is what the file lifts off, from its name on; no width is not on screen.
typedef struct { const char *path; bool directory; ZRect row; } ZFile;
typedef struct { size_t window; ZRect rect; int takes; } ZSpot;
typedef struct { float paper[3], ink[3], edge[3], accent[3]; } ZLook;
typedef struct { unsigned long operation; long spot; bool copy; } ZEnd;

enum { TAKES_NOTHING, TAKES_FILES, TAKES_NAMES };

static NSColor *color(const float c[3], double alpha) {
    return [NSColor colorWithSRGBRed:c[0] green:c[1] blue:c[2] alpha:alpha];
}

static NSRect rect(ZRect r) { return NSMakeRect(r.x, r.y, r.w, r.h); }

// --- the picture --------------------------------------------------------------

static const double MARGIN = 14; // around the card, for its shadow
static const double HEIGHT = 44, PADDING = 7, GAP = 9, NAME = 230;
// Pictures drawn. A stack shows a few at its edges, and a thousand files are a
// thousand icons to find.
static const size_t PICTURED = 12;

// A small one of an image file, or nil. The size is limited because this is the
// main thread: a scan of a hundred megabytes is seconds. So is one that iCloud
// has not fetched, which reading would.
static NSImage *thumbnail(NSURL *url) {
    struct stat st;
    if (stat(url.fileSystemRepresentation, &st) != 0 || !S_ISREG(st.st_mode)) return nil;
    if (st.st_size > 32 << 20 || (st.st_flags & SF_DATALESS)) return nil;
    UTType *type = nil;
    [url getResourceValue:&type forKey:NSURLContentTypeKey error:nil];
    if (![type conformsToType:UTTypeImage]) return nil;
    CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
    if (!source) return nil;
    NSDictionary *how = @{
        (id)kCGImageSourceCreateThumbnailFromImageIfAbsent : @YES,
        (id)kCGImageSourceCreateThumbnailWithTransform : @YES,
        (id)kCGImageSourceThumbnailMaxPixelSize : @128,
    };
    CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)how);
    CFRelease(source);
    if (!image) return nil;
    NSImage *out = [[NSImage alloc] initWithCGImage:image size:NSZeroSize];
    CGImageRelease(image);
    return out;
}

static NSDictionary *type(const ZLook *look) {
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    // The end of a name says what it is as much as the start does.
    style.lineBreakMode = NSLineBreakByTruncatingMiddle;
    return @{
        NSFontAttributeName : [NSFont systemFontOfSize:13 weight:NSFontWeightMedium],
        NSForegroundColorAttributeName : color(look->ink, 1),
        NSParagraphStyleAttributeName : style,
    };
}

static NSSize picture_box(NSImage *icon, bool thumb) {
    double box = HEIGHT - 2 * PADDING;
    NSSize size = icon.size;
    if (!thumb || size.width <= 0 || size.height <= 0) return NSMakeSize(box, box);
    // As tall as the card allows, and never a panorama that is all of it.
    double scale = MIN(box / size.height, 1.6 * box / size.width);
    return NSMakeSize(round(size.width * scale), round(size.height * scale));
}

static NSString *name_of(NSURL *url) {
    // As the listing spells it. Finder's own would hide an extension, and shows
    // a `:` in a name as a `/`.
    return url.lastPathComponent ?: @"";
}

static double name_width(NSString *name, NSDictionary *as) {
    return MIN(NAME, ceil([name sizeWithAttributes:as].width) + 1);
}

// Of the picture, shadow and all, before anything is read from the disk.
static NSSize card_size(NSURL *url, const ZLook *look) {
    double w = PADDING + 1.6 * (HEIGHT - 2 * PADDING) + GAP + name_width(name_of(url), type(look)) + PADDING + 5;
    return NSMakeSize(ceil(w) + 2 * MARGIN, HEIGHT + 2 * MARGIN);
}

// The file's icon, or the picture itself if it is one, and its name, on a card.
// Drawn by a block, so it is as sharp on whatever screen it is carried to.
static NSImage *card(NSURL *url, const ZLook *look) {
    NSImage *thumb = thumbnail(url);
    NSImage *icon = thumb ?: [NSWorkspace.sharedWorkspace iconForFile:url.path];
    NSString *name = name_of(url);
    NSDictionary *as = type(look);
    NSColor *paper = color(look->paper, 0.97), *edge = color(look->edge, 1);
    NSSize size = card_size(url, look), pic = picture_box(icon, thumb != nil);
    double wide = PADDING + pic.width + GAP + name_width(name, as) + PADDING + 5;
    return [NSImage imageWithSize:size flipped:NO drawingHandler:^BOOL(NSRect all) {
        NSRect body = NSMakeRect(MARGIN, MARGIN, wide, HEIGHT);
        // A shadow of rings, each fainter further out. `NSShadow` is offset the way
        // up of the context underneath, and AppKit draws this block into one of
        // either kind: it came out above the card.
        for (double out = 10; out > 0; out -= 1) {
            [[NSColor colorWithWhite:0 alpha:0.005 * (11 - out)] setFill];
            NSRect ring = NSOffsetRect(NSInsetRect(body, -out, -out), 0, -3);
            [[NSBezierPath bezierPathWithRoundedRect:ring xRadius:10 + out yRadius:10 + out] fill];
        }
        NSBezierPath *shape = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(body, 0.5, 0.5)
                                                              xRadius:10
                                                              yRadius:10];
        [paper setFill];
        [shape fill];
        [edge setStroke];
        shape.lineWidth = 1;
        [shape stroke];

        NSRect at = NSMakeRect(NSMinX(body) + PADDING, NSMidY(body) - pic.height / 2, pic.width, pic.height);
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext.imageInterpolation = NSImageInterpolationHigh;
        if (thumb) [[NSBezierPath bezierPathWithRoundedRect:at xRadius:4 yRadius:4] addClip];
        [icon drawInRect:at fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1];
        [NSGraphicsContext restoreGraphicsState];

        double tall = ceil([name sizeWithAttributes:as].height);
        [name drawInRect:NSMakeRect(NSMaxX(at) + GAP, NSMidY(body) - tall / 2, name_width(name, as), tall)
            withAttributes:as];
        return YES;
    }];
}

// --- the glass ----------------------------------------------------------------

// Laid over a window's content while there is something to say about it: it lights
// what a drop would land on and, for a drag of our own, it is what is dropped on.
//
// A view of its own because the editor cannot draw then. AppKit runs a drag in a
// loop of its own, inside the one call that asks for the next event.
@interface ZemacsGlass : NSView <NSDraggingDestination>
@property(nonatomic) const ZSpot *spots;
@property(nonatomic) size_t count, number;
@property(nonatomic) ZEnd *end;
@property(nonatomic, strong) NSView *lamp;
@end

@implementation ZemacsGlass

// The editor counts from the top.
- (BOOL)isFlipped { return YES; }

+ (ZemacsGlass *)over:(NSWindow *)window accent:(const float *)accent {
    for (NSView *view in window.contentView.subviews)
        if ([view isKindOfClass:ZemacsGlass.class]) return (ZemacsGlass *)view;
    ZemacsGlass *glass = [[ZemacsGlass alloc] initWithFrame:window.contentView.bounds];
    glass.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    glass.wantsLayer = YES;
    glass.lamp = [NSView new];
    glass.lamp.wantsLayer = YES;
    glass.lamp.layer.cornerRadius = 6;
    glass.lamp.layer.borderWidth = 1.5;
    glass.lamp.layer.backgroundColor = color(accent, 0.20).CGColor;
    glass.lamp.layer.borderColor = color(accent, 0.90).CGColor;
    glass.lamp.alphaValue = 0;
    [glass addSubview:glass.lamp];
    [window.contentView addSubview:glass positioned:NSWindowAbove relativeTo:nil];
    return glass;
}

// It fades, and does not slide from one row to the next: it says which one, and a
// light on its way between two says neither.
- (void)light:(NSRect)where {
    BOOL on = !NSIsEmptyRect(where);
    if (on) self.lamp.frame = where;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
        context.duration = 0.12;
        self.lamp.animator.alphaValue = on;
    }];
}

// The first that holds the point, so the caller puts what is on top first.
- (long)spotAt:(NSPoint)at {
    for (size_t i = 0; i < self.count; i++)
        if (self.spots[i].window == self.number && NSPointInRect(at, rect(self.spots[i].rect))) return (long)i;
    return -1;
}

- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)info { return [self draggingUpdated:info]; }

- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)info {
    long at = [self spotAt:[self convertPoint:info.draggingLocation fromView:nil]];
    // What is left of what we offered once the keys held down have been counted.
    NSDragOperation offered = info.draggingSourceOperationMask, will = NSDragOperationNone;
    if (at >= 0 && self.spots[at].takes == TAKES_FILES)
        will = offered & NSDragOperationMove      ? NSDragOperationMove
             : offered & NSDragOperationGeneric ? NSDragOperationGeneric
                                                : offered & NSDragOperationCopy;
    if (at >= 0 && self.spots[at].takes == TAKES_NAMES)
        will = offered & NSDragOperationGeneric ? NSDragOperationGeneric : offered & NSDragOperationCopy;
    [self light:will ? rect(self.spots[at].rect) : NSZeroRect];
    return will;
}

- (void)draggingExited:(id<NSDraggingInfo>)info { [self light:NSZeroRect]; }

- (BOOL)performDragOperation:(id<NSDraggingInfo>)info {
    NSDragOperation will = [self draggingUpdated:info];
    [self light:NSZeroRect];
    if (!will) return NO;
    long at = [self spotAt:[self convertPoint:info.draggingLocation fromView:nil]];
    self.end->spot = at;
    self.end->copy = will == NSDragOperationCopy;
    // The cards go into the directory they were let go on.
    if (self.spots[at].takes == TAKES_FILES) {
        NSRect into = rect(self.spots[at].rect);
        info.animatesToDestination = YES;
        [info enumerateDraggingItemsWithOptions:0
                                        forView:self
                                        classes:@[ NSURL.class ]
                                  searchOptions:@{}
                                     usingBlock:^(NSDraggingItem *item, NSInteger i, BOOL *stop) {
                                         NSRect now = item.draggingFrame;
                                         now.origin = NSMakePoint(NSMinX(into), NSMidY(into) - NSHeight(now) / 2);
                                         item.draggingFrame = now;
                                     }];
    }
    return YES;
}

@end

void zemacs_drag_light(void *window, ZRect where, const float *accent) {
    @autoreleasepool {
        [[ZemacsGlass over:(__bridge NSWindow *)window accent:accent] light:rect(where)];
    }
}

void zemacs_drag_unlight(void *window) {
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)window;
        for (NSView *view in win.contentView.subviews.copy)
            if ([view isKindOfClass:ZemacsGlass.class]) [view removeFromSuperview];
    }
}

// --- the drag -----------------------------------------------------------------

// A test's: nothing may take what is dropped, and there is nothing to see.
static bool rehearsing;

@interface ZemacsCarrier : NSObject <NSDraggingSource>
@property(nonatomic) BOOL began, over;
@property(nonatomic) ZEnd *end;
@end

@implementation ZemacsCarrier

// What each of these means is for whoever takes the files, with the keys AppKit
// has already read: ⌥ leaves only the copy, ⌘ only the plain. A browser copies.
// Finder moves within a disk and copies to another, as it does from a window of
// its own, and does the moving itself.
//
// Not `Delete`, which the bin in the dock would answer by telling us to: nothing
// here ever removes a file because of where it was dropped.
- (NSDragOperation)draggingSession:(NSDraggingSession *)session
    sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    if (rehearsing) return NSDragOperationNone;
    return NSDragOperationCopy | NSDragOperationMove | NSDragOperationGeneric
         | (context == NSDraggingContextOutsideApplication ? NSDragOperationLink : 0);
}

- (void)draggingSession:(NSDraggingSession *)session willBeginAtPoint:(NSPoint)at { self.began = YES; }

- (void)draggingSession:(NSDraggingSession *)session
           endedAtPoint:(NSPoint)at
              operation:(NSDragOperation)operation {
    self.end->operation = operation;
    self.over = YES;
}

@end

static NSURL *url_of(const ZFile *file) {
    // The bytes the disk has. A name need not be UTF-8, and one that is not is
    // still a file somebody may want to give away.
    return [NSURL fileURLWithFileSystemRepresentation:file->path isDirectory:file->directory relativeToURL:nil];
}

static NSArray<NSDraggingItem *> *items(NSView *view, const ZFile *files, size_t count, size_t leader,
                                        const ZLook *look, NSPoint pointer) {
    ZLook wears = *look;
    NSMutableArray<NSDraggingItem *> *out = [NSMutableArray arrayWithCapacity:count];
    size_t pictured = 0;
    for (size_t i = 0; i < count; i++) {
        NSURL *url = url_of(&files[i]);
        NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:url];
        const ZFile *from = files[i].row.w > 0 ? &files[i] : &files[leader];
        NSSize size = card_size(url, look);
        // On its row, its name over the row's own. Then along until the pointer is
        // on it: a row taken hold of by its date is still held, and not followed
        // from the other end of the window.
        double x = from->row.x - MARGIN - PADDING - (HEIGHT - 2 * PADDING) - GAP;
        x = MAX(x, pointer.x - size.width + MARGIN + 24);
        x = MIN(x, pointer.x - MARGIN - 12);
        NSRect frame = NSMakeRect(x, from->row.y + from->row.h / 2 - size.height / 2, size.width, size.height);
        // Counted from the bottom, as the content view is.
        if (!view.isFlipped) frame.origin.y = NSHeight(view.bounds) - NSMaxY(frame);
        item.draggingFrame = frame;
        if (!rehearsing && (i == leader || (from == &files[i] && pictured < PICTURED))) {
            pictured++;
            // Asked for as they are shown, so nothing is read for one that is not.
            item.imageComponentsProvider = ^NSArray<NSDraggingImageComponent *> * {
                NSDraggingImageComponent *part =
                    [NSDraggingImageComponent draggingImageComponentWithKey:NSDraggingImageComponentIconKey];
                NSImage *image = card(url, &wears);
                part.contents = image;
                part.frame = NSMakeRect(0, 0, image.size.width, image.size.height);
                return @[ part ];
            };
        }
        [out addObject:item];
    }
    return out;
}

// The drag from start to finish: true when there was one, and `end` is how it
// went. False, and nothing done, when the button is up already: AppKit would take
// that for a drop, on whatever the pointer happens to be over.
bool zemacs_drag_carry(void *const *windows, size_t windowed, size_t from, const ZFile *files, size_t count,
                       size_t leader, const ZSpot *spots, size_t spotted, const ZLook *look, double x, double y,
                       ZEnd *end) {
    @autoreleasepool {
        *end = (ZEnd){.operation = NSDragOperationNone, .spot = -1, .copy = false};
        NSWindow *window = (__bridge NSWindow *)windows[from];
        NSView *view = window.contentView;
        if (!view || count == 0 || (!rehearsing && !(NSEvent.pressedMouseButtons & 1))) return false;

        for (size_t i = 0; i < windowed; i++) {
            ZemacsGlass *glass = [ZemacsGlass over:(__bridge NSWindow *)windows[i] accent:look->accent];
            glass.spots = spots;
            glass.count = spotted;
            glass.number = i;
            glass.end = end;
            [glass registerForDraggedTypes:@[ NSPasteboardTypeFileURL ]];
        }

        ZemacsCarrier *carrier = [ZemacsCarrier new];
        carrier.end = end;
        // Made and not `NSApp.currentEvent`: SDL has read past the press by now, and
        // where it was is what the pictures are held by.
        NSPoint press = NSMakePoint(x, NSHeight(view.bounds) - y);
        NSEvent *(^event)(NSEventType, NSPoint) = ^(NSEventType kind, NSPoint at) {
            return [NSEvent mouseEventWithType:kind
                                      location:at
                                 modifierFlags:NSEvent.modifierFlags
                                     timestamp:NSProcessInfo.processInfo.systemUptime
                                  windowNumber:window.windowNumber
                                       context:nil
                                   eventNumber:0
                                    clickCount:1
                                      pressure:1];
        };
        NSDraggingSession *session =
            [view beginDraggingSessionWithItems:items(view, files, count, leader, look, NSMakePoint(x, y))
                                          event:event(NSEventTypeLeftMouseDragged, press)
                                         source:carrier];
        session.animatesToStartingPositionsOnCancelOrFail = YES;
        session.draggingLeaderIndex = (NSInteger)leader;
        session.draggingFormation = count > 1 ? NSDraggingFormationStack : NSDraggingFormationNone;

        // Until it is over. AppKit begins it at the next event asked for and is
        // inside that one call for as long as it lasts, so this goes round a few
        // times and does not spin. Nothing promises an end, though, so a button
        // that has been up for this long is one.
        NSDate *up = nil;
        while (!carrier.over && (!up || -up.timeIntervalSinceNow < 3)) {
            @autoreleasepool {
                NSEvent *next = [NSApp nextEventMatchingMask:NSEventMaskAny
                                                   untilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]
                                                      inMode:NSDefaultRunLoopMode
                                                     dequeue:YES];
                if (next) [NSApp sendEvent:next];
                if (NSEvent.pressedMouseButtons & 1) up = nil;
                else if (!up) up = [NSDate date];
            }
        }
        for (size_t i = 0; i < windowed; i++) zemacs_drag_unlight(windows[i]);
        // The button came up in AppKit's loop and SDL never heard, so it would take
        // every move from here on for a drag with the button down.
        [view mouseUp:event(NSEventTypeLeftMouseUp, [window convertPointFromScreen:NSEvent.mouseLocation])];
        return carrier.began;
    }
}

// ⌥ is down now: what is let go is a copy. For a drop of somebody else's files,
// whose events say nothing of the keys.
bool zemacs_drag_copying(void) { return (NSEvent.modifierFlags & NSEventModifierFlagOption) != 0; }

#ifdef ZEMACS_DRAG_PROBE
// --- for the tests, which have no hand to drag with ------------------------------
//
// Compiled for them alone: see `probe` in `Cargo.toml`.

void zemacs_drag_test_rehearse(bool on) { rehearsing = on; }

// What the session would put on the pasteboard, on one of its own.
bool zemacs_drag_test_write(const char *pasteboard, const ZFile *files, size_t count) {
    @autoreleasepool {
        NSPasteboard *board = [NSPasteboard pasteboardWithName:@(pasteboard)];
        [board clearContents];
        NSMutableArray *urls = [NSMutableArray array];
        for (size_t i = 0; i < count; i++) [urls addObject:url_of(&files[i])];
        return [board writeObjects:urls];
    }
}

static bool save(NSImage *image, const char *png) {
    NSBitmapImageRep *rep =
        [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                                                pixelsWide:(NSInteger)image.size.width * 2
                                                pixelsHigh:(NSInteger)image.size.height * 2
                                             bitsPerSample:8
                                           samplesPerPixel:4
                                                  hasAlpha:YES
                                                  isPlanar:NO
                                            colorSpaceName:NSDeviceRGBColorSpace
                                               bytesPerRow:0
                                              bitsPerPixel:0];
    rep.size = image.size;
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
    [image drawInRect:NSMakeRect(0, 0, image.size.width, image.size.height)];
    [NSGraphicsContext restoreGraphicsState];
    NSData *data = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    return [data writeToFile:@(png) atomically:YES];
}

// The picture of one file, at twice its size, as a PNG.
bool zemacs_drag_test_picture(const ZFile *file, const ZLook *look, const char *png) {
    @autoreleasepool {
        return save(card(url_of(file), look), png);
    }
}

// What is offered to another application, and to a window of our own.
unsigned long zemacs_drag_test_offers(bool outside) {
    return [[ZemacsCarrier new] draggingSession:(id _Nonnull)nil
          sourceOperationMaskForDraggingContext:outside ? NSDraggingContextOutsideApplication
                                                        : NSDraggingContextWithinApplication];
}

// A drag as a destination sees one, there being no other way to make one.
@interface ZemacsPretend : NSObject
@property(nonatomic) NSPoint draggingLocation;
@property(nonatomic) NSDragOperation draggingSourceOperationMask;
@property(nonatomic) BOOL animatesToDestination;
@end

@implementation ZemacsPretend
- (void)enumerateDraggingItemsWithOptions:(NSDraggingItemEnumerationOptions)options
                                  forView:(NSView *)view
                                  classes:(NSArray *)classes
                            searchOptions:(NSDictionary *)search
                               usingBlock:(void (^)(NSDraggingItem *, NSInteger, BOOL *))block {}
@end

// Hold a drag that offers `offered` over a point of `windows[0]`, then let go: what
// it was answered there, and where it landed. `png` is the glass as it was lit.
unsigned long zemacs_drag_test_drop(void *window, const ZSpot *spots, size_t count, const float *accent,
                                    unsigned long offered, double x, double y, const char *png, ZEnd *end) {
    @autoreleasepool {
        *end = (ZEnd){.operation = NSDragOperationNone, .spot = -1, .copy = false};
        ZemacsGlass *glass = [ZemacsGlass over:(__bridge NSWindow *)window accent:accent];
        glass.spots = spots;
        glass.count = count;
        glass.number = 0;
        glass.end = end;
        ZemacsPretend *info = [ZemacsPretend new];
        info.draggingLocation = NSMakePoint(x, NSHeight(glass.bounds) - y);
        info.draggingSourceOperationMask = offered;
        NSDragOperation said = [glass draggingEntered:(id)info];
        if (png) {
            glass.lamp.alphaValue = 1;
            NSBitmapImageRep *rep = [glass bitmapImageRepForCachingDisplayInRect:glass.bounds];
            [glass cacheDisplayInRect:glass.bounds toBitmapImageRep:rep];
            [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:@(png) atomically:YES];
        }
        if ([glass performDragOperation:(id)info]) end->operation = said;
        zemacs_drag_unlight(window);
        return said;
    }
}

// Press or let go of the left button as far as the window's own code can tell. The
// methods are called: no event is posted anywhere.
void zemacs_drag_test_button(void *window, bool down) {
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)window;
        NSEvent *event = [NSEvent mouseEventWithType:down ? NSEventTypeLeftMouseDown : NSEventTypeLeftMouseUp
                                            location:NSMakePoint(50, 50)
                                       modifierFlags:0
                                           timestamp:NSProcessInfo.processInfo.systemUptime
                                        windowNumber:win.windowNumber
                                             context:nil
                                         eventNumber:0
                                          clickCount:1
                                            pressure:down];
        if (down) [win.contentView mouseDown:event];
        else [win.contentView mouseUp:event];
    }
}

// Somebody's hand is on the mouse, or was a moment ago.
bool zemacs_drag_test_in_use(void) {
    return NSEvent.pressedMouseButtons != 0
        || CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType) < 2;
}
#endif
