#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <Accelerate/Accelerate.h>

static uint64_t hostTime(void) {
    return CMTimeConvertScale(CMClockGetTime(CMClockGetHostTimeClock()), 1000000000, kCMTimeRoundingMethod_Default).value;
}

API_AVAILABLE(macos(13.0))
@interface OrbitSamples : NSObject <SCStreamOutput, SCStreamDelegate> {
@public
    CVPixelBufferRef latest;
    uint64_t arrival;
    NSMutableArray *packets;
    BOOL lost;
    BOOL stopped;
}
@end

@implementation OrbitSamples
- (void)dealloc { CVPixelBufferRelease(latest); }
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    @synchronized(self) { stopped = YES; }
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    if (!CMSampleBufferDataIsReady(sample)) return;
    @synchronized(self) {
        if (type == SCStreamOutputTypeAudio) {
            if (packets.count >= 64) {
                [packets removeObjectAtIndex:0];
                lost = YES;
            }
            [packets addObject:(__bridge id)sample];
        } else if (type == SCStreamOutputTypeScreen) {
            NSArray *attachments = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, false);
            NSNumber *status = attachments.firstObject[SCStreamFrameInfoStatus];
            CVPixelBufferRef buffer = CMSampleBufferGetImageBuffer(sample);
            if (!status || status.integerValue != SCFrameStatusComplete || !buffer ||
                CVPixelBufferGetPixelFormatType(buffer) != kCVPixelFormatType_32BGRA) return;
            CVPixelBufferRelease(latest);
            latest = CVPixelBufferRetain(buffer);
            arrival = hostTime();
        }
    }
}
@end

API_AVAILABLE(macos(13.0))
@interface OrbitCapture : NSObject {
@public
    SCStream *stream;
    OrbitSamples *samples;
    CVPixelBufferRef current;
    NSMutableData *composite;
    NSMutableData *scaled;
}
@end

@implementation OrbitCapture
- (void)dealloc {
    [stream stopCaptureWithCompletionHandler:nil];
    CVPixelBufferRelease(current);
}
@end

API_AVAILABLE(macos(13.0))
static SCStreamConfiguration *configuration(uint32_t width, uint32_t height, bool audio) {
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    config.width = width;
    config.height = height;
    config.minimumFrameInterval = CMTimeMake(1, audio ? 1 : 120);
    config.queueDepth = 3;
    config.showsCursor = NO;
    config.scalesToFit = YES;
    config.pixelFormat = kCVPixelFormatType_32BGRA;
    config.colorSpaceName = kCGColorSpaceSRGB;
    config.backgroundColor = CGColorGetConstantColor(kCGColorClear);
    if (@available(macOS 14.0, *)) {
        config.ignoreShadowsSingleWindow = YES;
        config.shouldBeOpaque = NO;
    }
    if (@available(macOS 14.2, *)) config.includeChildWindows = NO;
    if (audio) {
        config.capturesAudio = YES;
        config.sampleRate = 48000;
        config.channelCount = 2;
    }
    return config;
}

typedef bool (*Cancelled)(const void *);

static bool waitForCapture(dispatch_semaphore_t signal, const void *batch, Cancelled cancelled) {
    if (!batch) return dispatch_semaphore_wait(signal, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC)) == 0;
    while (!cancelled(batch)) {
        if (dispatch_semaphore_wait(signal, dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_MSEC)) == 0) return !cancelled(batch);
    }
    return false;
}

void *orbit_capture_open(uint32_t window, uint32_t pid, uint32_t width, uint32_t height, const void *batch, Cancelled cancelled) {
    if (@available(macOS 13.0, *)) {
        if (!pid || !CGPreflightScreenCaptureAccess()) return NULL;
        dispatch_semaphore_t loaded = dispatch_semaphore_create(0);
        __block SCShareableContent *content;
        [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO
            completionHandler:^(SCShareableContent *result, NSError *error) {
                content = error ? nil : result;
                dispatch_semaphore_signal(loaded);
            }];
        if (!waitForCapture(loaded, batch, cancelled)) return NULL;
        SCContentFilter *filter = nil;
        if (window) {
            for (SCWindow *item in content.windows) {
                if (item.windowID == window && item.owningApplication.processID == (pid_t)pid) {
                    filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:item];
                    break;
                }
            }
        } else if (content.displays.count) {
            for (SCRunningApplication *item in content.applications) {
                if (item.processID == (pid_t)pid) {
                    filter = [[SCContentFilter alloc] initWithDisplay:content.displays.firstObject
                        includingApplications:@[item] exceptingWindows:@[]];
                    break;
                }
            }
        }
        if (!filter) return NULL;
        OrbitCapture *capture = [OrbitCapture new];
        OrbitSamples *samples = [OrbitSamples new];
        capture->samples = samples;
        if (!window) samples->packets = [NSMutableArray new];
        capture->stream = [[SCStream alloc] initWithFilter:filter configuration:configuration(width, height, !window) delegate:samples];
        dispatch_queue_t queue = dispatch_queue_create("cc.orbiters.record", DISPATCH_QUEUE_SERIAL);
        if (![capture->stream addStreamOutput:samples type:window ? SCStreamOutputTypeScreen : SCStreamOutputTypeAudio
            sampleHandlerQueue:queue error:nil]) return NULL;
        dispatch_semaphore_t started = dispatch_semaphore_create(0);
        __block BOOL ok = NO;
        [capture->stream startCaptureWithCompletionHandler:^(NSError *error) {
            ok = !error;
            dispatch_semaphore_signal(started);
        }];
        if (!waitForCapture(started, batch, cancelled) || !ok) return NULL;
        return (__bridge_retained void *)capture;
    }
    return NULL;
}

API_AVAILABLE(macos(13.0))
void orbit_resize(OrbitCapture *capture, uint32_t width, uint32_t height) {
    OrbitSamples *samples = capture->samples;
    [capture->stream updateConfiguration:configuration(width, height, false) completionHandler:^(NSError *error) {
        if (error) @synchronized(samples) { samples->stopped = YES; }
    }];
}

API_AVAILABLE(macos(13.0))
int orbit_advance(OrbitCapture *capture, uint64_t *age) {
    OrbitSamples *samples = capture->samples;
    @synchronized(samples) {
        if (samples->stopped) return -1;
        if (!samples->latest) return 0;
        CVPixelBufferRelease(capture->current);
        capture->current = samples->latest;
        samples->latest = NULL;
        *age = hostTime() - samples->arrival;
        return 1;
    }
}

static vImage_Buffer image(CVPixelBufferRef buffer) {
    return (vImage_Buffer){CVPixelBufferGetBaseAddress(buffer), CVPixelBufferGetHeight(buffer),
        CVPixelBufferGetWidth(buffer), CVPixelBufferGetBytesPerRow(buffer)};
}

API_AVAILABLE(macos(13.0))
const uint8_t *orbit_lock(OrbitCapture *capture, bool panels, uint32_t *width, uint32_t *height, size_t *stride) {
    if (!capture->current || CVPixelBufferLockBaseAddress(capture->current, kCVPixelBufferLock_ReadOnly)) return NULL;
    vImage_Buffer frame = image(capture->current);
    *width = (uint32_t)frame.width;
    *height = (uint32_t)frame.height;
    *stride = frame.rowBytes;
    if (!panels) return frame.data;
    if (!capture->composite) capture->composite = [NSMutableData new];
    capture->composite.length = frame.rowBytes * frame.height;
    memcpy(capture->composite.mutableBytes, frame.data, capture->composite.length);
    return capture->composite.bytes;
}

API_AVAILABLE(macos(13.0))
void orbit_unlock(OrbitCapture *capture) {
    CVPixelBufferUnlockBaseAddress(capture->current, kCVPixelBufferLock_ReadOnly);
}

API_AVAILABLE(macos(13.0))
bool orbit_blend(OrbitCapture *capture, OrbitCapture *panel, int32_t left, int32_t top, uint32_t width, uint32_t height) {
    if (!panel->current) return true;
    vImage_Buffer base = image(capture->current);
    int64_t startX = MAX(left, 0), startY = MAX(top, 0);
    int64_t endX = MIN((int64_t)base.width, (int64_t)left + width);
    int64_t endY = MIN((int64_t)base.height, (int64_t)top + height);
    if (endX <= startX || endY <= startY) return true;
    if (CVPixelBufferLockBaseAddress(panel->current, kCVPixelBufferLock_ReadOnly)) return false;
    vImage_Buffer source = image(panel->current);
    vImage_Error status = 0;
    if (width != source.width || height != source.height) {
        if (!capture->scaled) capture->scaled = [NSMutableData new];
        capture->scaled.length = width * height * 4ull;
        vImage_Buffer target = {capture->scaled.mutableBytes, height, width, width * 4ull};
        status = vImageScale_ARGB8888(&source, &target, NULL, kvImageNoFlags);
        source = target;
    }
    if (!status) {
        source.data += (startY - top) * source.rowBytes + (startX - left) * 4;
        base.data = capture->composite.mutableBytes + startY * base.rowBytes + startX * 4;
        base.width = source.width = endX - startX;
        base.height = source.height = endY - startY;
        status = vImagePremultipliedAlphaBlend_BGRA8888(&source, &base, &base, kvImageNoFlags);
    }
    CVPixelBufferUnlockBaseAddress(panel->current, kCVPixelBufferLock_ReadOnly);
    return status == 0;
}

API_AVAILABLE(macos(13.0))
int orbit_sound(OrbitCapture *capture, float *stereo, size_t capacity, uint64_t *age, bool *lost) {
    OrbitSamples *samples = capture->samples;
    __attribute__((objc_precise_lifetime)) id packet;
    @synchronized(samples) {
        *lost = samples->lost;
        samples->lost = NO;
        if (samples->stopped) return -1;
        packet = samples->packets.firstObject;
        if (!packet) return 0;
        [samples->packets removeObjectAtIndex:0];
    }
    CMSampleBufferRef sample = (__bridge CMSampleBufferRef)packet;
    const AudioStreamBasicDescription *format = CMAudioFormatDescriptionGetStreamBasicDescription(CMSampleBufferGetFormatDescription(sample));
    CMItemCount count = CMSampleBufferGetNumSamples(sample);
    if (!format || format->mFormatID != kAudioFormatLinearPCM || !(format->mFormatFlags & kAudioFormatFlagIsFloat)
        || format->mBitsPerChannel != 32 || format->mChannelsPerFrame != 2 || format->mSampleRate != 48000
        || count < 1 || count > (CMItemCount)capacity) return -1;
    CMTime stamp = CMSampleBufferGetPresentationTimeStamp(sample);
    if (!CMTIME_IS_NUMERIC(stamp)) return -1;
    int64_t time = CMTimeConvertScale(stamp, 1000000000, kCMTimeRoundingMethod_Default).value;
    *age = MAX(0, (int64_t)hostTime() - time);
    AudioBufferList *buffers = calloc(1, sizeof(AudioBufferList) + sizeof(AudioBuffer));
    if (!buffers) return -1;
    CMBlockBufferRef block = NULL;
    int status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(sample, NULL, buffers,
        sizeof(AudioBufferList) + sizeof(AudioBuffer), NULL, NULL, 0, &block);
    if (!status && buffers->mNumberBuffers == 2 && buffers->mBuffers[0].mDataByteSize >= count * 4 && buffers->mBuffers[1].mDataByteSize >= count * 4) {
        for (CMItemCount index = 0; index < count; index++) {
            stereo[2 * index] = ((float *)buffers->mBuffers[0].mData)[index];
            stereo[2 * index + 1] = ((float *)buffers->mBuffers[1].mData)[index];
        }
    } else if (!status && buffers->mNumberBuffers == 1 && buffers->mBuffers[0].mDataByteSize >= count * 8) {
        memcpy(stereo, buffers->mBuffers[0].mData, count * 8);
    } else status = -1;
    if (block) CFRelease(block);
    free(buffers);
    return status ? -1 : (int)count;
}
