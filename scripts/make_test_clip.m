// Draws the films the video tests play: a green corner that says which way is
// up, red on the left and blue on the right, and a white bar that crosses once
// from left to right, so a still of it says what moment it is from. Under it, a
// quiet 440 Hz tone.
//
//   clang -fobjc-arc scripts/make_test_clip.m -o /tmp/make_test_clip \
//     -framework AVFoundation -framework CoreMedia -framework CoreVideo \
//     -framework CoreAudio -framework CoreGraphics -framework Foundation
//   /tmp/make_test_clip crates/video/tests/clip.mp4 320 180 4
//   /tmp/make_test_clip crates/video/tests/upright.mp4 160 90 1 30 90
//
// OUT WIDTH HEIGHT SECONDS [FPS] [DEGREES], the last being how far a player has
// to turn it, as a phone held upright says of what it filmed.

#import <AVFoundation/AVFoundation.h>
#include <math.h>
int main(int argc, char **argv) { @autoreleasepool {
  if (argc < 5) { fprintf(stderr, "usage: make_test_clip OUT.mp4 WIDTH HEIGHT SECONDS [FPS] [DEGREES]\n"); return 2; }
  int w = atoi(argv[2]), h = atoi(argv[3]); double secs = atof(argv[4]);
  int fps = argc > 5 ? atoi(argv[5]) : 30, deg = argc > 6 ? atoi(argv[6]) : 0;
  NSURL *url = [NSURL fileURLWithPath:@(argv[1])];
  [NSFileManager.defaultManager removeItemAtURL:url error:nil];
  NSError *err = nil;
  AVAssetWriter *writer = [AVAssetWriter assetWriterWithURL:url fileType:AVFileTypeMPEG4 error:&err];
  AVAssetWriterInput *video = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:@{
    AVVideoCodecKey: AVVideoCodecTypeH264, AVVideoWidthKey: @(w), AVVideoHeightKey: @(h),
    AVVideoColorPropertiesKey: @{ AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
      AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2 },
    AVVideoCompressionPropertiesKey: @{ AVVideoMaxKeyFrameIntervalKey: @(fps) } }];
  video.transform = CGAffineTransformMakeRotation(deg * M_PI / 180);
  AVAssetWriterInputPixelBufferAdaptor *pixels = [AVAssetWriterInputPixelBufferAdaptor
    assetWriterInputPixelBufferAdaptorWithAssetWriterInput:video sourcePixelBufferAttributes:@{
      (id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA), (id)kCVPixelBufferWidthKey: @(w), (id)kCVPixelBufferHeightKey: @(h) }];
  AVAssetWriterInput *audio = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:@{
    AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVSampleRateKey: @22050, AVNumberOfChannelsKey: @1, AVEncoderBitRateKey: @32000 }];
  [writer addInput:video]; [writer addInput:audio];
  if (![writer startWriting]) { NSLog(@"%@", writer.error); return 1; }
  [writer startSessionAtSourceTime:kCMTimeZero];
  int frames = (int)(secs * fps), n = 0; long sample = 0, total = (long)(secs * 22050);
  AudioStreamBasicDescription pcm = { 22050, kAudioFormatLinearPCM, kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked, 2, 1, 2, 1, 16, 0 };
  CMAudioFormatDescriptionRef fmt; CMAudioFormatDescriptionCreate(NULL, &pcm, 0, NULL, 0, NULL, NULL, &fmt);
  while (n < frames || sample < total) {
    if (n < frames && video.readyForMoreMediaData) {
      CVPixelBufferRef pb; CVPixelBufferPoolCreatePixelBuffer(NULL, pixels.pixelBufferPool, &pb);
      CVPixelBufferLockBaseAddress(pb, 0);
      uint8_t *base = CVPixelBufferGetBaseAddress(pb); size_t row = CVPixelBufferGetBytesPerRow(pb);
      int bar = (long)n * w / frames, bw = w / 32 > 4 ? w / 32 : 4;
      for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
        uint32_t c = x < w / 2 ? 0xffc03020 : 0xff2040c0;            // red left, blue right
        if (x < w / 6 && y < h / 5) c = 0xff20c040;                  // green corner: which way is up
        if (x >= bar && x < bar + bw) c = 0xffffffff;                // the clock: a white bar crossing once
        ((uint32_t *)(base + y * row))[x] = c;
      }
      CVPixelBufferUnlockBaseAddress(pb, 0);
      [pixels appendPixelBuffer:pb withPresentationTime:CMTimeMake(n++, fps)]; CVPixelBufferRelease(pb);
    } else if (n >= frames) [video markAsFinished];
    if (sample < total && audio.readyForMoreMediaData) {
      long count = MIN(2048, total - sample); int16_t buf[2048];
      for (long i = 0; i < count; i++) buf[i] = (int16_t)(1500 * sin(2 * M_PI * 440 * (sample + i) / 22050));
      CMBlockBufferRef block; CMBlockBufferCreateWithMemoryBlock(NULL, NULL, count * 2, NULL, NULL, 0, count * 2, kCMBlockBufferAssureMemoryNowFlag, &block);
      CMBlockBufferReplaceDataBytes(buf, block, 0, count * 2);
      CMSampleBufferRef sb; CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL, block, fmt, count, CMTimeMake(sample, 22050), NULL, &sb);
      [audio appendSampleBuffer:sb]; CFRelease(sb); CFRelease(block); sample += count;
    } else if (sample >= total) [audio markAsFinished];
    usleep(200);
  }
  [video markAsFinished]; [audio markAsFinished];
  dispatch_semaphore_t done = dispatch_semaphore_create(0);
  [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
  dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
  if (writer.status != AVAssetWriterStatusCompleted) { NSLog(@"%@", writer.error); return 1; }
  return 0;
} }
