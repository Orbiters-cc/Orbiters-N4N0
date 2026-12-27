#import <AVFoundation/AVFoundation.h>

// Every sound track of a movie, in its order: whether a player uses it by itself, how long it is, and for each quarter of a second the pitch heard (0: silent).
int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc != 2) return 1;
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:argv[1] isDirectory:NO relativeToURL:nil];
        AVAsset *asset = [AVURLAsset URLAssetWithURL:url options:@{AVURLAssetPreferPreciseDurationAndTimingKey: @YES}];
        NSMutableArray *tracks = [NSMutableArray array];
        for (AVAssetTrack *track in [asset tracksWithMediaType:AVMediaTypeAudio]) {
            AVAssetReader *reader = [AVAssetReader assetReaderWithAsset:asset error:nil];
            AVAssetReaderTrackOutput *output = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:track outputSettings:@{
                AVFormatIDKey:@(kAudioFormatLinearPCM), AVLinearPCMBitDepthKey:@16, AVLinearPCMIsFloatKey:@NO,
                AVLinearPCMIsNonInterleaved:@NO, AVNumberOfChannelsKey:@1, AVSampleRateKey:@48000}];
            [reader addOutput:output];
            if (![reader startReading]) return 2;
            NSMutableData *sound = [NSMutableData data];
            CMSampleBufferRef sample;
            while ((sample = [output copyNextSampleBuffer])) {
                CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sample);
                size_t at = MAX(0, llround(CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample)) * 48000)) * 2;
                size_t length = block ? CMBlockBufferGetDataLength(block) : 0;
                if (sound.length < at + length) sound.length = at + length;
                if (length && CMBlockBufferCopyDataBytes(block, 0, length, (char *)sound.mutableBytes + at)) return 3;
                CFRelease(sample);
            }
            if (reader.status != AVAssetReaderStatusCompleted) return 4;
            NSMutableArray *pitches = [NSMutableArray array];
            const int16_t *samples = sound.bytes;
            for (size_t from = 0; from + 12000 <= sound.length / 2; from += 12000) {
                int rises = 0, loudest = 0;
                for (size_t i = from + 1; i < from + 12000; i++) {
                    rises += samples[i - 1] < 0 && samples[i] >= 0;
                    loudest = MAX(loudest, abs(samples[i]));
                }
                [pitches addObject:@(loudest > 1500 ? rises * 4 : 0)];
            }
            [tracks addObject:@{@"on": @(track.enabled), @"hz": pitches, @"seconds": @(CMTimeGetSeconds(track.timeRange.duration))}];
        }
        NSData *json = [NSJSONSerialization dataWithJSONObject:tracks options:0 error:nil];
        fwrite(json.bytes, 1, json.length, stdout);
    }
    return 0;
}
