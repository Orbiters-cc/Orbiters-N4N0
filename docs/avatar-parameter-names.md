# Avatar parameter names N4N0 needs

N4N0 talks to your avatar through its parameters, by name. A tool that renames or scrambles an avatar's parameters when you upload it
breaks what is listed here. Tell that tool to leave these names alone, then upload the avatar again.

## The short list

Leave alone every name that starts with:

```
N4N0/
AvatarGun/
```

With wildcards: `N4N0/*` and `AvatarGun/*`. Capital letters and the `/` count. That covers everything below, and what later versions add.

N4N0 also reads face tracking, whose names start with `v2/` or `FT/`, or have `/v2/` in them. They belong to your face tracking, not to
N4N0; its own app needs them too.

VRChat's own parameters (`VRMode`, `Viseme`, `GestureLeft` and so on) must keep their names on every avatar.

## What does not depend on them

N4N0's tools around VRChat's wheel and Quick Menu show on any avatar, with or without N4N0 on it. So does everything in N4N0's window.

## The full list, and what stops when a name changes

For tools that take no wildcards. Your avatar has only some of them: it depends on the options you chose and on when you uploaded it.

| Names | What stops |
|---|---|
| `N4N0/Text/Pointer`, `N4N0/Text/Visible`, `N4N0/Text/Sync0` to `N4N0/Text/Sync15` | N4N0 no longer finds itself on the avatar. No text beside it, and nothing sent to other people's view: pictures, cards, your video |
| `N4N0/Visible`, `N4N0/Drone`, `N4N0/State`, `N4N0/StateBit0` to `N4N0/StateBit2` | Showing and hiding N4N0, and seeing what it is doing |
| `N4N0/Talk`, `N4N0/Touch` | Talking to N4N0 from the Action Menu or by touching it |
| `N4N0/Menu` | Opening N4N0's menu from the Action Menu |
| `N4N0/Call/Menu`, `N4N0/Call/Pick`, `N4N0/Call/Go`, `N4N0/Call/End` | Calls from the Action Menu |
| `N4N0/WalkBoost` | The walk boost from the Action Menu |
| `N4N0/Light/On`, `N4N0/Light/Color`, `N4N0/Light/ColorBit0` to `N4N0/Light/ColorBit2`, `N4N0/Light/Level`, `N4N0/Light/Stay` | N4N0's light |
| `N4N0/Capture/Record`, `N4N0/Capture/Depth`, `N4N0/Capture/Follow`, `N4N0/Capture/Rig`, `N4N0/Capture/RigX`, `N4N0/Capture/RigY`, `N4N0/Capture/RigZ`, `N4N0/Capture/RigYaw`, `N4N0/Capture/HideSelf` | 3D pictures and 3D recordings. N4N0 says the avatar has no capture kit |
| `N4N0/Capture/Marks` | Keeping N4N0's camera tools lined up with VRChat's camera in VR |
| `N4N0/Photo3D`, `N4N0/Photo3DPeople`, `N4N0/Photo3DWorld` | The 3D picture buttons of the Action Menu |
| `N4N0/World/Hold`, `N4N0/World/A0` to `N4N0/World/A3`, `N4N0/World/B0` to `N4N0/World/B3`, `N4N0/World/Eyes/A0` to `N4N0/World/Eyes/A3`, `N4N0/World/Eyes/B0` to `N4N0/World/Eyes/B3` | Translations staying in place in the world in VR: they drift as you move |
| `N4N0/Screen/Open`, `N4N0/Screen/Replace`, `N4N0/Screen/Version`, `N4N0/Screen/ThumbnailBytes`, `N4N0/Screen/Pointer`, `N4N0/Screen/Value0` to `N4N0/Screen/Value15`, `N4N0/Screen/Drop` | N4N0's screen on the avatar |
| `N4N0/Screen/Touch/L0` to `L3` and `R0` to `R3`, `N4N0/Screen/Aim/L0` to `L3` and `R0` to `R3`, `N4N0/Screen/Eye0` to `Eye3`, `N4N0/Screen/Gaze0` to `Gaze3`, `N4N0/Screen/Others0` to `Others3` | Pointing at that screen and pressing on it |
| `N4N0/Screen/Pinned`, `N4N0/Screen/Busy`, `N4N0/Screen/PlaceX`, `N4N0/Screen/PlaceY`, `N4N0/Screen/PlaceZ`, `N4N0/Screen/Settle`, `N4N0/Screen/Placed`, `N4N0/Screen/HeldLeft`, `N4N0/Screen/HeldRight`, `N4N0/Screen/Size`, `N4N0/Screen/InView`, every name that starts with `N4N0/Screen/Swing` or `N4N0/Screen/Ray` | Moving, sizing and holding that screen, and where others see it |
| `N4N0/Picture/Send`, `N4N0/Picture/Value0` to `N4N0/Picture/Value63` | Sharp pictures on that screen |
| `N4N0/Card/Out`, `N4N0/Card/TouchL`, `N4N0/Card/TouchR`, `N4N0/Card/HeldLeft`, `N4N0/Card/HeldRight` | Dropping a link card in the world, and taking it back |
| `N4N0/Mirror/On`, `N4N0/Mirror/Placed`, `N4N0/Mirror/Zoom` | The screen mirror |
| `N4N0/Player/Open`, `N4N0/Player/HeldLeft`, `N4N0/Player/HeldRight`, `N4N0/Player/Crossed`, `N4N0/Player/Drop`, `N4N0/Player/NextDesign`, `N4N0/Player/DesignBit0` to `N4N0/Player/DesignBit4`, `N4N0/Player/Red`, `N4N0/Player/Green`, `N4N0/Player/Blue`, `N4N0/Player/Holder` | The video player in your hand |
| `N4N0/Touchpad/Left/…` and `N4N0/Touchpad/Right/…` with `X`, `Y`, `Touch`, `Click`, `Force`; `N4N0/Stick/Left/…` and `N4N0/Stick/Right/…` with `X`, `Y`, `Touch`, `Click` | Animations of yours that follow your controllers' touchpads and sticks |
| `AvatarGun/Out`, `AvatarGun/Loaded`, `AvatarGun/Fire`, `AvatarGun/Pull`, `AvatarGun/Choose`, `AvatarGun/Hit` | The avatar gun, and being hit by one |
