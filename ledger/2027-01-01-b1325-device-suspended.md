# Batch 1325, a graphics card that is suspended, reset or taken away

| # | Asked | What there is now | Status |
|---|---|---|---|
| 1 | Which call ended the window when the driver suspended the graphics card, and why the loss was not seen before it | The first letter, picture or buffer written after the loss. wgpu begins its own list of commands for it then, and unwrapped the answer. It is the first thing asked of the card since, so nothing before it could know. The same in every version until now, and in wgpu 30.0.2 | ready for nightly.11 (b1325/device-suspended) |
| 2 | A lost card never ends N4N0 | That answer is an error like any other, in our own copy of wgpu-core: whoever watches the device is told at once. So are three rarer ones (a list that cannot be ended, a wait on a lost card, its clock) | ready for nightly.11 (b1325/device-suspended) |
| 3 | The window comes back on a new device | As before, once it knows: it opens again on its page, in a process of its own | ready for nightly.11 (b1325/device-suspended) |
| 4 | The overlay too | The avatar in the headset comes back on a new device. Direct3D has one device for each card in a process, and none other while anything still holds the lost one. All of it is let go of first now, what rests included, and the card is asked again for up to 30 s | ready for nightly.11 (b1325/device-suspended) |

What holds a device of the headset's card in the service, and what it does once the driver took it:

| What | Before | Now |
|---|---|---|
| The avatar that is worn | It ends, and is made again once, after 2 s. The old device was let go of only after the new one was asked for: refused, and no avatar until the next change of it | The old one goes first; refused, it is asked for again |
| Avatars made ready | Kept the lost device while the next one was asked for | Let go of before anything is made, and made again. Never told as the avatar's fault |
| The avatars' device while nobody wears one | Nobody noticed | Noticed by whoever needs the card next, and let go of |
| The 3D picture | "The 3D view stopped. Show it again." One that rested kept the lost device for up to 30 s | The same words; one that rests looks each second, and lets go |
| The menus and panels | Raw pixels for 5 s, then a new device | The same |

Seen in the real app, in a sandbox on a desktop nobody looks at: its window's device was taken away while it rested (a development build's word for
it: `ORBITERS_TEST_WINDOW`, `taken`), the next frame knew, and another window was there 0.35 s after the first had ended. The avatar's card, those made
ready and the 3D picture's were taken away in tests, with Windows' own drawing on the processor.

Not seen: a driver that really resets a card, and the headset.
