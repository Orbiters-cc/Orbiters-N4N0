#import <AVFoundation/AVFoundation.h>
#import <Accelerate/Accelerate.h>
#import <VideoToolbox/VideoToolbox.h>

@interface OrbitMovieWriter : NSObject {
@public
    AVAssetWriter *writer;
    AVAssetWriterInput *video;
    AVAssetWriterInput *audio;
    AVAssetWriterInput *voice;
    CVPixelBufferPoolRef pool;
    CVPixelBufferRef pending;
    CMAudioFormatDescriptionRef pcm;
}
@end

@implementation OrbitMovieWriter
- (void)dealloc {
    if (!pending && writer.status == AVAssetWriterStatusWriting) [writer cancelWriting];
    CVPixelBufferRelease(pending);
    CVPixelBufferPoolRelease(pool);
    if (pcm) CFRelease(pcm);
}
@end

static NSDictionary *hardware(void) {
    return @{(__bridge NSString *)kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: @YES};
}

bool orbit_video_available(void) {
    VTCompressionSessionRef session = NULL;
    OSStatus status = VTCompressionSessionCreate(NULL, 1920, 1080, kCMVideoCodecType_H264,
        (__bridge CFDictionaryRef)hardware(), NULL, NULL, NULL, NULL, &session);
    if (session) {
        VTCompressionSessionInvalidate(session);
        CFRelease(session);
    }
    return status == noErr;
}

void *orbit_movie_open(const char *path, uint32_t width, uint32_t height, uint32_t fps,
                      uint32_t bitrate, uint32_t sounds, bool fragmented) {
    OrbitMovieWriter *movie = [OrbitMovieWriter new];
    NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
    AVAssetWriter *writer = [[AVAssetWriter alloc] initWithURL:url fileType:AVFileTypeMPEG4 error:nil];
    if (!writer) return NULL;
    movie->writer = writer;
    writer.movieTimeScale = 60000;
    if (fragmented) writer.movieFragmentInterval = CMTimeMake(1, 1);
    NSDictionary *settings = @{
        AVVideoCodecKey: AVVideoCodecTypeH264, AVVideoWidthKey: @(width), AVVideoHeightKey: @(height),
        AVVideoEncoderSpecificationKey: hardware(),
        AVVideoColorPropertiesKey: @{AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2},
        AVVideoCompressionPropertiesKey: @{
            AVVideoAverageBitRateKey: @(bitrate), AVVideoExpectedSourceFrameRateKey: @(fps),
            AVVideoAllowFrameReorderingKey: @NO, AVVideoMaxKeyFrameIntervalDurationKey: @1,
            AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel
        }
    };
    if (![writer canApplyOutputSettings:settings forMediaType:AVMediaTypeVideo]) return NULL;
    movie->video = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:settings];
    movie->video.mediaTimeScale = 60000;
    movie->video.expectsMediaDataInRealTime = YES;
    if (![writer canAddInput:movie->video]) return NULL;
    [writer addInput:movie->video];
    NSDictionary *attrs = @{(id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
        (id)kCVPixelBufferWidthKey: @(width), (id)kCVPixelBufferHeightKey: @(height),
        (id)kCVPixelBufferIOSurfacePropertiesKey: @{}};
    if (CVPixelBufferPoolCreate(NULL, NULL, (__bridge CFDictionaryRef)attrs, &movie->pool)) return NULL;
    if (sounds) {
        AudioStreamBasicDescription format = {48000, kAudioFormatLinearPCM,
            kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked, 4, 1, 4, 2, 16, 0};
        if (CMAudioFormatDescriptionCreate(NULL, &format, 0, NULL, 0, NULL, NULL, &movie->pcm)) return NULL;
        NSDictionary *aac = @{AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVSampleRateKey: @48000,
            AVNumberOfChannelsKey: @2, AVEncoderBitRateKey: @192000};
        movie->audio = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:aac sourceFormatHint:movie->pcm];
        movie->audio.expectsMediaDataInRealTime = YES;
        if (![writer canAddInput:movie->audio]) return NULL;
        [writer addInput:movie->audio];
        if (sounds > 1) {
            movie->voice = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:aac sourceFormatHint:movie->pcm];
            movie->voice.expectsMediaDataInRealTime = YES;
            if (![writer canAddInput:movie->voice]) return NULL;
            [writer addInput:movie->voice];
        }
    }
    if (![writer startWriting]) return NULL;
    [writer startSessionAtSourceTime:kCMTimeZero];
    return (__bridge_retained void *)movie;
}

typedef struct { uint32_t left, top, width, height; } OrbitRect;

int orbit_movie_prepare(OrbitMovieWriter *movie, const uint8_t *pixels, size_t stride,
                        bool bgra, OrbitRect crop, OrbitRect dest) {
    CVPixelBufferRelease(movie->pending);
    movie->pending = NULL;
    NSDictionary *limit = @{(id)kCVPixelBufferPoolAllocationThresholdKey: @5};
    CVReturn status;
    for (int attempt = 0; attempt < 1000; attempt++) {
        status = CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(NULL, movie->pool,
            (__bridge CFDictionaryRef)limit, &movie->pending);
        if (status != kCVReturnWouldExceedAllocationThreshold) break;
        [NSThread sleepForTimeInterval:0.001];
    }
    if (status) return status;
    CVPixelBufferRef buffer = movie->pending;
    status = CVPixelBufferLockBaseAddress(buffer, 0);
    if (status) return status;
    uint8_t *base = CVPixelBufferGetBaseAddress(buffer);
    size_t row = CVPixelBufferGetBytesPerRow(buffer);
    if (!pixels || dest.width != CVPixelBufferGetWidth(buffer) || dest.height != CVPixelBufferGetHeight(buffer))
        memset(base, 0, row * CVPixelBufferGetHeight(buffer));
    if (pixels) {
        vImage_Buffer source = {(void *)(pixels + crop.top * stride + crop.left * 4ull), crop.height, crop.width, stride};
        vImage_Buffer target = {base + dest.top * row + dest.left * 4ull, dest.height, dest.width, row};
        if (crop.width == dest.width && crop.height == dest.height)
            status = (int)vImageCopyBuffer(&source, &target, 4, kvImageNoFlags);
        else status = (int)vImageScale_ARGB8888(&source, &target, NULL, kvImageNoFlags);
        if (!status && !bgra) {
            const uint8_t mapping[] = {2, 1, 0, 3};
            status = (int)vImagePermuteChannels_ARGB8888(&target, &target, mapping, kvImageNoFlags);
        }
    }
    CVPixelBufferUnlockBaseAddress(buffer, 0);
    return status;
}

static int append(OrbitMovieWriter *movie, AVAssetWriterInput *input, CMSampleBufferRef sample) {
    for (int attempt = 0; attempt < 1500 && movie->writer.status == AVAssetWriterStatusWriting; attempt++) {
        if (input.readyForMoreMediaData) {
            if ([input appendSampleBuffer:sample]) return 0;
            break;
        }
        [NSThread sleepForTimeInterval:0.001];
    }
    return (int)movie->writer.error.code ?: -1;
}

int orbit_movie_submit(OrbitMovieWriter *movie, int64_t pts, int64_t duration) {
    if (!movie->pending) return -1;
    CMVideoFormatDescriptionRef format = NULL;
    int status = CMVideoFormatDescriptionCreateForImageBuffer(NULL, movie->pending, &format);
    if (status) return status;
    CMSampleTimingInfo timing = {CMTimeMake(duration, 10000000), CMTimeMake(pts, 10000000), kCMTimeInvalid};
    CMSampleBufferRef sample = NULL;
    status = CMSampleBufferCreateReadyWithImageBuffer(NULL, movie->pending, format, &timing, &sample);
    CFRelease(format);
    if (status) return status;
    status = append(movie, movie->video, sample);
    CFRelease(sample);
    return status;
}

int orbit_movie_audio(OrbitMovieWriter *movie, bool voice, const uint8_t *bytes, size_t length, int64_t pts) {
    CMBlockBufferRef block = NULL;
    int status = CMBlockBufferCreateWithMemoryBlock(NULL, NULL, length, NULL, NULL, 0, length, 0, &block);
    if (status) return status;
    status = CMBlockBufferReplaceDataBytes(bytes, block, 0, length);
    CMSampleBufferRef sample = NULL;
    if (!status) status = CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL, block, movie->pcm,
        length / 4, CMTimeMake(pts, 10000000), NULL, &sample);
    CFRelease(block);
    if (status) return status;
    status = append(movie, voice ? movie->voice : movie->audio, sample);
    CFRelease(sample);
    return status;
}

int orbit_movie_finish(OrbitMovieWriter *movie, int64_t end) {
    AVAssetWriter *writer = movie->writer;
    if (writer.status != AVAssetWriterStatusWriting) return (int)writer.error.code ?: -1;
    [writer endSessionAtSourceTime:CMTimeMake(end, 10000000)];
    [movie->video markAsFinished];
    [movie->audio markAsFinished];
    [movie->voice markAsFinished];
    dispatch_semaphore_t finished = dispatch_semaphore_create(0);
    [writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(finished); }];
    if (dispatch_semaphore_wait(finished, dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC))) return -1;
    return writer.status == AVAssetWriterStatusCompleted ? 0 : (int)writer.error.code ?: -1;
}
