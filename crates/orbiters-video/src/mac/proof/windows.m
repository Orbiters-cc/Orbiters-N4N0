#import <AppKit/AppKit.h>

static NSWindow *show(NSRect frame, NSColor *color) {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.backgroundColor = color;
    window.hasShadow = NO;
    [window orderFrontRegardless];
    [window display];
    return window;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        NSWindow *game = show(NSMakeRect(100, 100, 400, 300), NSColor.redColor);
        NSWindow *panel = show(NSMakeRect(215, 165, 170, 170), NSColor.greenColor);
        NSWindow *other = show(NSMakeRect(120, 120, 350, 240), NSColor.blueColor);
        if (argc > 1) {
            [game setFrame:NSMakeRect(50, 50, 831, 540) display:YES];
            [panel setFrame:NSMakeRect(380, 235, 170, 170) display:YES];
            [other setFrame:NSMakeRect(100, 100, 800, 490) display:YES];
            __block unsigned frame = 0;
            [NSTimer scheduledTimerWithTimeInterval:1.0/60 repeats:YES block:^(NSTimer *timer) {
                game.backgroundColor = [NSColor colorWithSRGBRed:(20 + 32 * (++frame % 7)) / 255. green:0 blue:0 alpha:1];
                [game display];
                panel.backgroundColor = [NSColor colorWithSRGBRed:0 green:(frame % 2 ? 0.9 : 1) blue:0 alpha:1];
                [panel display];
            }];
        }
        printf("%ld %ld\n", (long)game.windowNumber, (long)panel.windowNumber);
        fflush(stdout);
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
            while (true) {
                int command = getchar();
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (command == 'r') {
                        [game setFrame:NSMakeRect(100, 100, 480, 330) display:YES];
                        game.backgroundColor = NSColor.yellowColor;
                        [game display];
                    } else if (command == 'c') [game close];
                    else if (command == EOF) { [other close]; [panel close]; [NSApp terminate:nil]; }
                });
                if (command == EOF) break;
            }
        });
        [NSApp run];
    }
}
