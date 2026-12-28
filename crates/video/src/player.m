// The half of a player that has to be Objective-C: one AVPlayer, which decodes
// in its own threads, plays the sound and keeps the clock, and one
// AVPlayerItemVideoOutput, which hands over the picture due at a given moment.
//
// Which thread may call what: `zv_take` and the `zv_buffer_*` functions, any;
// everything else, the main one. AVPlayer reports through the main thread's run
// loop, so nothing here happens at all in a process that never runs it: see
// `zv_pump`.

#import <AVFoundation/AVFoundation.h>
#include <mach/mach_time.h>
#include <math.h>

// Mirrored in `mac.rs`.
typedef struct {
    double position, duration; // seconds; 0 while unknown
    double fps;
    int width, height; // as it is to be shown, turned and with square pixels
    int degrees;       // clockwise, from the pixels to the picture
    int ready, failed, ended, seeking;
} zv_state;

@interface ZVPlayer : NSObject
@end

@implementation ZVPlayer {
@public
    AVPlayer *player;
    AVPlayerItem *item;
    AVPlayerItemVideoOutput *output;
    void (*woke)(void);
    zv_state now;
    int seeks; // asked for and not finished
    NSString *why;
}

- (instancetype)initWithPath:(NSString *)path woke:(void (*)(void))callback {
    if (!(self = [super init])) return nil;
    woke = callback;
    // A QuickTime film may name other files, and other machines', to take its
    // pictures from. One that somebody else wrote does not get to.
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:path]
                                            options:@{
                                                AVURLAssetReferenceRestrictionsKey :
                                                    @(AVAssetReferenceRestrictionForbidAll)
                                            }];
    item = [AVPlayerItem playerItemWithAsset:asset];
    // One known kind of picture whatever the file holds: 8 bits, 4:2:0, BT.709.
    // That is a third of the bytes RGB would be to upload, and it leaves the
    // decoder to bring an HDR film from a phone into the range a window has.
    output = [[AVPlayerItemVideoOutput alloc] initWithOutputSettings:@{
        (id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
        AVVideoColorPropertiesKey : @{
            AVVideoColorPrimariesKey : AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey : AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey : AVVideoYCbCrMatrix_ITU_R_709_2,
        },
    }];
    [item addOutput:output];
    player = [AVPlayer playerWithPlayerItem:item];
    // The editor lets the display sleep; a film somebody is watching does not.
    player.preventsDisplaySleepDuringVideoPlayback = YES;
    [item addObserver:self forKeyPath:@"status" options:0 context:NULL];
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    [center addObserver:self selector:@selector(ended:) name:AVPlayerItemDidPlayToEndTimeNotification object:item];
    [center addObserver:self selector:@selector(broke:) name:AVPlayerItemFailedToPlayToEndTimeNotification object:item];
    return self;
}

- (void)failedWith:(NSError *)error {
    now.failed = 1;
    // The description is "Cannot Open"; the reason, when there is one, says more.
    why = error.localizedFailureReason ?: error.localizedDescription ?: @"the system does not say why";
}

- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    if (item.status == AVPlayerItemStatusFailed) {
        [self failedWith:item.error];
    } else if (item.status == AVPlayerItemStatusReadyToPlay) {
        double seconds = CMTimeGetSeconds(item.duration);
        now.duration = isfinite(seconds) ? seconds : 0;
        now.width = (int)lround(item.presentationSize.width);
        now.height = (int)lround(item.presentationSize.height);
        for (AVPlayerItemTrack *track in item.tracks) {
            AVAssetTrack *asset = track.assetTrack;
            if (![asset.mediaType isEqualToString:AVMediaTypeVideo]) continue;
            now.fps = asset.nominalFrameRate;
            // A phone held upright writes a film lying on its side and says so.
            // ponytail: the turn only, so one that is also mirrored, which no
            // camera writes, is shown unmirrored.
            CGAffineTransform t = asset.preferredTransform;
            now.degrees = ((int)lround(atan2(t.b, t.a) * 180 / M_PI) + 360) % 360;
            break;
        }
        now.ready = 1;
    }
    woke();
}

- (void)ended:(NSNotification *)note {
    now.ended = 1;
    woke();
}

- (void)broke:(NSNotification *)note {
    [self failedWith:note.userInfo[AVPlayerItemFailedToPlayToEndTimeErrorKey]];
    woke();
}

- (void)close {
    [item removeObserver:self forKeyPath:@"status"];
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [player pause];
    [player replaceCurrentItemWithPlayerItem:nil];
}

@end

void *zv_open(const char *path, void (*woke)(void)) {
    @autoreleasepool {
        NSString *name = [NSFileManager.defaultManager stringWithFileSystemRepresentation:path length:strlen(path)];
        return (void *)CFBridgingRetain([[ZVPlayer alloc] initWithPath:name woke:woke]);
    }
}

void zv_close(void *raw) {
    @autoreleasepool {
        ZVPlayer *p = CFBridgingRelease(raw);
        [p close];
    }
}

// 0 pauses.
void zv_rate(void *raw, float rate) {
    @autoreleasepool {
        ((__bridge ZVPlayer *)raw)->player.rate = rate;
    }
}

void zv_sound(void *raw, float volume, int muted) {
    @autoreleasepool {
        ZVPlayer *p = (__bridge ZVPlayer *)raw;
        p->player.volume = volume;
        p->player.muted = muted != 0;
    }
}

// To the very frame, which costs a decode from the keyframe before it; the
// caller asks for one at a time.
void zv_seek(void *raw, double seconds) {
    @autoreleasepool {
        ZVPlayer *p = (__bridge ZVPlayer *)raw;
        p->now.ended = 0;
        p->seeks++;
        [p->player seekToTime:CMTimeMakeWithSeconds(seconds, 90000)
              toleranceBefore:kCMTimeZero
               toleranceAfter:kCMTimeZero
            completionHandler:^(BOOL finished) {
                (void)finished; // given up for a later one, or not: it is over
                // Not promised to be on the main thread, and `seeks` is read there.
                dispatch_async(dispatch_get_main_queue(), ^{
                    p->seeks--;
                    p->woke();
                });
            }];
    }
}

void zv_look(void *raw, zv_state *out) {
    @autoreleasepool {
        ZVPlayer *p = (__bridge ZVPlayer *)raw;
        double seconds = CMTimeGetSeconds(p->player.currentTime);
        p->now.position = isfinite(seconds) ? seconds : 0;
        p->now.seeking = p->seeks > 0;
        *out = p->now;
    }
}

void zv_why(void *raw, char *out, size_t size) {
    @autoreleasepool {
        [((__bridge ZVPlayer *)raw)->why ?: @"" getCString:out maxLength:size encoding:NSUTF8StringEncoding];
    }
}

// What the frame thread holds, which outlives the player by however long that
// thread takes to notice it is gone.
void *zv_output(void *raw) {
    return (void *)CFBridgingRetain(((__bridge ZVPlayer *)raw)->output);
}

void zv_release(void *object) { CFRelease(object); }

// The picture due now, retained, or NULL when it is the one last taken. `shown`
// is the moment of the film it belongs to and `now` the moment it is.
void *zv_take(void *raw, double *shown, double *now) {
    @autoreleasepool {
        AVPlayerItemVideoOutput *output = (__bridge AVPlayerItemVideoOutput *)raw;
        CMTime at = [output itemTimeForMachAbsoluteTime:(int64_t)mach_absolute_time()];
        if (![output hasNewPixelBufferForItemTime:at]) return NULL;
        CMTime display = at;
        CVPixelBufferRef buffer = [output copyPixelBufferForItemTime:at itemTimeForDisplay:&display];
        *shown = CMTimeGetSeconds(display);
        *now = CMTimeGetSeconds(at);
        return buffer;
    }
}

int zv_buffer_width(void *buffer) { return (int)CVPixelBufferGetWidth(buffer); }
int zv_buffer_height(void *buffer) { return (int)CVPixelBufferGetHeight(buffer); }

// The two planes, brightness and then colour, readable until `zv_buffer_unlock`.
int zv_buffer_lock(void *buffer, const uint8_t *planes[2], size_t pitches[2]) {
    if (CVPixelBufferLockBaseAddress(buffer, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return 0;
    for (size_t i = 0; i < 2; i++) {
        planes[i] = CVPixelBufferGetBaseAddressOfPlane(buffer, i);
        pitches[i] = CVPixelBufferGetBytesPerRowOfPlane(buffer, i);
    }
    return planes[0] && planes[1];
}

void zv_buffer_unlock(void *buffer) { CVPixelBufferUnlockBaseAddress(buffer, kCVPixelBufferLock_ReadOnly); }

// One turn of the main run loop, for a process with no window: AppKit's event
// loop is what turns it otherwise, and SDL's dummy driver has none.
void zv_pump(void) { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0, false); }
