// Test helper. Rewrap the encoder's local H.264 as Apple HLS fMP4.
// An interrupted AVAssetWriter recording has absolute file offsets and
// cannot serve as separate initialization and media segments.
#import <AVFoundation/AVFoundation.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

@interface Segments : NSObject <AVAssetWriterDelegate>
@end
@implementation Segments
- (void)assetWriter:(AVAssetWriter *)writer didOutputSegmentData:(NSData *)data segmentType:(AVAssetSegmentType)type {
    NSString *name = type == AVAssetSegmentTypeInitialization ? @"init.mp4" : @"part.m4s";
    if (![data writeToFile:name atomically:YES]) abort();
}
@end

int main(void) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:@"movie.mp4"];
        AVAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        AVAssetTrack *track = [asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
        AVAssetReader *reader = [AVAssetReader assetReaderWithAsset:asset error:NULL];
        AVAssetReaderTrackOutput *samples = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:track outputSettings:nil];
        [reader addOutput:samples];
        AVAssetWriter *writer = [[AVAssetWriter alloc] initWithContentType:UTTypeMPEG4Movie];
        Segments * __attribute__((objc_precise_lifetime)) segments = [Segments new];
        writer.delegate = segments;
        writer.outputFileTypeProfile = AVFileTypeProfileMPEG4AppleHLS;
        writer.initialSegmentStartTime = kCMTimeZero;
        writer.preferredOutputSegmentInterval = CMTimeMake(2, 1);
        AVAssetWriterInput *video = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo
            outputSettings:nil sourceFormatHint:(__bridge CMFormatDescriptionRef)track.formatDescriptions.firstObject];
        [writer addInput:video];
        if (![reader startReading] || ![writer startWriting]) return 1;
        [writer startSessionAtSourceTime:kCMTimeZero];
        CMSampleBufferRef sample;
        while ((sample = [samples copyNextSampleBuffer])) {
            while (!video.readyForMoreMediaData && writer.status == AVAssetWriterStatusWriting)
                [NSThread sleepForTimeInterval:0.001];
            BOOL ok = [video appendSampleBuffer:sample];
            CFRelease(sample);
            if (!ok) return 2;
        }
        [video markAsFinished];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
        if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC))) return 3;
        return writer.status == AVAssetWriterStatusCompleted ? 0 : 4;
    }
}
