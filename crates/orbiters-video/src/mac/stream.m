// One AVPlayer per StreamPlayer. Only the worker touches playback. AVFoundation
// may deliver seeks and end notifications on a different queue.
#import <AVFoundation/AVFoundation.h>

@interface OrbitStream : NSObject {
@public
    AVPlayer *player;
    AVPlayerItem *item;
    AVPlayerItemVideoOutput *output;
    id endObserver, failObserver;
    NSUInteger seekNumber;
}
@property(atomic) BOOL ended;
@property(atomic) BOOL failed;
@property(atomic) BOOL seeking;
@end

@implementation OrbitStream
- (void)dealloc {
    if (endObserver) [[NSNotificationCenter defaultCenter] removeObserver:endObserver];
    if (failObserver) [[NSNotificationCenter defaultCenter] removeObserver:failObserver];
    [player pause];
    [player replaceCurrentItemWithPlayerItem:nil];
}
@end

void *orbit_stream_open(const char *address, float volume) {
    NSString *name = [NSString stringWithUTF8String:address];
    NSURL *url = name.isAbsolutePath ? [NSURL fileURLWithPath:name] : [NSURL URLWithString:name];
    if (!url || !url.scheme.length) return NULL;
    OrbitStream *s = [OrbitStream new];
    s->item = [AVPlayerItem playerItemWithURL:url];
    s->output = [[AVPlayerItemVideoOutput alloc] initWithPixelBufferAttributes:
        @{(id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)}];
    [s->item addOutput:s->output];
    s->player = [AVPlayer playerWithPlayerItem:s->item];
    s->player.volume = volume;
    NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
    __weak OrbitStream *weak = s;
    s->endObserver = [center addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:s->item
        queue:nil usingBlock:^(NSNotification * __unused note) { weak.ended = YES; }];
    s->failObserver = [center addObserverForName:AVPlayerItemFailedToPlayToEndTimeNotification object:s->item
        queue:nil usingBlock:^(NSNotification * __unused note) { weak.failed = YES; }];
    return (__bridge_retained void *)s;
}

void orbit_stream_rate(OrbitStream *s, float rate) {
    if (rate == 0) [s->player pause];
    else s->player.rate = rate;
}

void orbit_stream_sound(OrbitStream *s, float volume, bool muted) {
    s->player.muted = muted;
    s->player.volume = volume;
}

void orbit_stream_seek(OrbitStream *s, double seconds, bool exact) {
    s.ended = NO;
    NSUInteger number;
    @synchronized (s) {
        number = ++s->seekNumber;
        s.seeking = YES;
    }
    CMTime tolerance = exact ? kCMTimeZero : CMTimeMake(1, 4);
    __weak OrbitStream *weak = s;
    [s->player seekToTime:CMTimeMakeWithSeconds(seconds, 60000)
        toleranceBefore:tolerance toleranceAfter:tolerance completionHandler:^(BOOL finished) {
            // A superseded seek must not complete the next one.
            OrbitStream *current = weak;
            @synchronized (current) {
                if (current && number == current->seekNumber) {
                    current.seeking = NO;
                    if (!finished) current.failed = YES;
                }
            }
        }];
}

typedef struct {
    double duration, position;
    bool ready, audio, ended, seeking, waiting;
} OrbitStreamState;

int orbit_stream_read(OrbitStream *s, OrbitStreamState *out) {
    if (s.failed || s->player.status == AVPlayerStatusFailed || s->item.status == AVPlayerItemStatusFailed) {
        NSError *error = s->item.error ?: s->player.error;
        if ([error.domain isEqualToString:AVFoundationErrorDomain]) {
            if (error.code == AVErrorDecoderNotFound || error.code == AVErrorDecodeFailed) return 2;
            if (error.code == AVErrorFileFormatNotRecognized || error.code == AVErrorFileFailedToParse) return 3;
        }
        return 1;
    }
    out->ready = s->item.status == AVPlayerItemStatusReadyToPlay;
    if (!out->ready) return 0;
    CMTime duration = s->item.duration;
    out->duration = CMTIME_IS_INDEFINITE(duration) ? INFINITY : CMTimeGetSeconds(duration);
    out->position = CMTimeGetSeconds(s->player.currentTime);
    out->waiting = s->player.timeControlStatus == AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate;
    out->seeking = s.seeking;
    out->ended = s.ended;
    for (AVPlayerItemTrack *track in s->item.tracks) {
        if ([track.assetTrack.mediaType isEqualToString:AVMediaTypeAudio]) {
            out->audio = true;
            break;
        }
    }
    return 0;
}

// A +1 CVPixelBuffer. Do not copy or consume a sample while hidden.
CVPixelBufferRef orbit_stream_picture(OrbitStream *s, double *pts) {
    CMTime now = s->player.currentTime, shown = kCMTimeInvalid;
    if (![s->output hasNewPixelBufferForItemTime:now]) return NULL;
    CVPixelBufferRef pixel = [s->output copyPixelBufferForItemTime:now itemTimeForDisplay:&shown];
    *pts = CMTimeGetSeconds(CMTIME_IS_NUMERIC(shown) ? shown : now);
    return pixel;
}
