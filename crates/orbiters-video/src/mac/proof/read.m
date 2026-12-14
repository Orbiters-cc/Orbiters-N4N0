#import <AVFoundation/AVFoundation.h>

static NSArray *color(CVPixelBufferRef image, int fraction) {
    size_t row = CVPixelBufferGetBytesPerRow(image);
    uint8_t *pixel = CVPixelBufferGetBaseAddress(image) + row * (CVPixelBufferGetHeight(image) / 2)
        + 4 * (CVPixelBufferGetWidth(image) / fraction);
    return @[@(pixel[2]), @(pixel[1]), @(pixel[0])];
}

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc != 2 && argc != 3) return 1;
        double expected = argc == 3 ? atof(argv[2]) : 0;
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:argv[1] isDirectory:NO relativeToURL:nil];
        AVAsset *asset = [AVURLAsset URLAssetWithURL:url options:@{AVURLAssetPreferPreciseDurationAndTimingKey: @YES}];
        AVAssetTrack *video = [asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
        AVAssetTrack *audio = [asset tracksWithMediaType:AVMediaTypeAudio].firstObject;
        if (!video) return 2;
        AVAssetReader *reader = [AVAssetReader assetReaderWithAsset:asset error:nil];
        AVAssetReaderTrackOutput *output = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:video
            outputSettings:@{(id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)}];
        [reader addOutput:output];
        if (![reader startReading]) return 3;
        int frames = 0, pictures = 0, previousRed = -255;
        double timingError = 0;
        double last = -1, videoEnd = 0, audioEnd = 0, tone = -1, green = -1;
        NSArray *edge = nil, *first = nil, *final = nil, *finalEdge = nil;
        CMSampleBufferRef sample;
        while ((sample = [output copyNextSampleBuffer])) {
            @autoreleasepool {
                double pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
                if (pts <= last) return 4;
                if (expected > 0) timingError = MAX(timingError, fabs(pts - frames / expected));
                last = pts;
                CMTime duration = CMSampleBufferGetDuration(sample);
                videoEnd = CMTIME_IS_NUMERIC(duration) ? pts + CMTimeGetSeconds(duration) : CMTimeGetSeconds(CMTimeRangeGetEnd(video.timeRange));
                CVPixelBufferRef image = CMSampleBufferGetImageBuffer(sample);
                if (!image || CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly)) return 5;
                final = color(image, 2);
                if (green < 0 && [final[1] intValue] > 200) green = pts;
                finalEdge = color(image, 12);
                int red = [finalEdge[0] intValue];
                if (abs(red - previousRed) > 15) pictures++;
                previousRed = red;
                if (!frames++) { first = final; edge = finalEdge; }
                CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
                CFRelease(sample);
            }
        }
        if (!frames || reader.status != AVAssetReaderStatusCompleted) return 6;
        if (audio) {
            reader = [AVAssetReader assetReaderWithAsset:asset error:nil];
            output = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:audio outputSettings:@{
                AVFormatIDKey:@(kAudioFormatLinearPCM), AVLinearPCMBitDepthKey:@16, AVLinearPCMIsFloatKey:@NO,
                AVLinearPCMIsNonInterleaved:@NO, AVNumberOfChannelsKey:@2, AVSampleRateKey:@48000}];
            [reader addOutput:output];
            if (![reader startReading]) return 7;
            while ((sample = [output copyNextSampleBuffer])) {
                double pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
                audioEnd = pts + CMSampleBufferGetNumSamples(sample) / 48000.;
                CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sample);
                if (tone < 0 && block) {
                    size_t length = CMBlockBufferGetDataLength(block);
                    int16_t *bytes = malloc(length);
                    if (CMBlockBufferCopyDataBytes(block, 0, length, bytes)) return 8;
                    for (size_t index = 0; index < length / 4; index++) {
                        if (abs(bytes[index * 2]) > 3000) { tone = pts + index / 48000.; break; }
                    }
                    free(bytes);
                }
                CFRelease(sample);
            }
            if (reader.status != AVAssetReaderStatusCompleted) return 9;
        }
        NSDictionary *data = @{@"width":@(video.naturalSize.width), @"height":@(video.naturalSize.height),
            @"pictures":@(pictures), @"timingError":@(timingError),
            @"frames":@(frames), @"fps":@(video.nominalFrameRate), @"duration":@(CMTimeGetSeconds(asset.duration)),
            @"videoEnd":@(videoEnd), @"audioEnd":@(audioEnd), @"tone":@(tone), @"green":@(green), @"first":first, @"edge":edge,
            @"final":final, @"finalEdge":finalEdge, @"h264":@((BOOL)(CMFormatDescriptionGetMediaSubType((__bridge CMFormatDescriptionRef)video.formatDescriptions.firstObject) == kCMVideoCodecType_H264)),
            @"aac":@((BOOL)(audio && CMFormatDescriptionGetMediaSubType((__bridge CMFormatDescriptionRef)audio.formatDescriptions.firstObject) == kAudioFormatMPEG4AAC))};
        NSData *json = [NSJSONSerialization dataWithJSONObject:data options:0 error:nil];
        fwrite(json.bytes, 1, json.length, stdout);
        return json ? 0 : 10;
    }
}
