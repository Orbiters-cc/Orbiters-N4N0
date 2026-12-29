# N4N0's overlay in a headset on a Mac

Agreed on 2026-12-29, from reading alone: nothing of it is built or has run yet. The aim is the owner's: the SteamVR overlay itself, over the game, called and
used as on Windows. Not a second menu.

**In short.** The overlay asks SteamVR for everything through one crate, `orbiters-openvr`, and that crate calls tables of functions. A second set
of those tables, filled by us and fed by a file shared with vrhost, puts the overlay's own code in the headset nearly as it is. vrhost gets a list
of quads instead of one panel, and gives back poses, buttons and times. The crate already holds such a set of tables: `stand_in.rs`, which the
overlay's idle bench runs against.

## 1. What the overlay asks of OpenVR

| Group | Calls | When |
| --- | --- | --- |
| **Overlays** | create, find, destroy, show, hide, width, alpha, sort order, premultiplied flag; a whole picture (`set_raw`) or a D3D11 texture | in the game |
| **Places** | absolute in the room: most parts, the lasers' dots, translations, codes. On a device: the watch, the beams, the coverage panel, the computer's screen, what is held. On the head: voice chip, microphone mark, space chip, quit veil. **Both**: parts that ride a hand (`present.rs`, `carrier`) | in the game |
| **Rarely** | curvature (the computer's screen only), texel aspect (beams, lining up trackers), texture bounds (menu, translation), colour (hand player), side by side for two eyes (3D views). A projection transform is offered by the crate; I found no caller | in the game |
| **Poses** | all devices, foreseen by a given time, now and up to some tens of milliseconds back; role and class of each device; eye size, eye to head, projection | in the game |
| **Buttons** | one action manifest, eleven sets: digital, analog and the laser's pose, each for one hand, with the time of the change | in the game |
| **Kept from VRChat** | a set made active at SteamVR's overlay priority, for one hand: trigger (`orbit_block`), grip (`orbit_hold`), stick (`small_view`) | in the game |
| **Timing** | refresh rate, vsync to light, time since vsync, wait for the next frame; the game's frame records and number | in the game |
| **Scene** | which process has the scene, whether it loads, whether the headset is worn, devices coming and going, quit | in the game |
| **Chaperone** | the working copy of the play space, shown as a preview: fast walk, dragging and turning the space | in the game |
| **Haptics** | **none**: no call in the overlay or the crate | |
| **Dashboard** | one dashboard overlay, its laser mouse, smooth scrolling, SteamVR's keyboard | only there |
| **Settings, applications, drivers** | start with SteamVR, input override switch, smoothing driver, Space Calibrator | set-up, not drawing |

**How many.** The menus have 68 kinds of part, made when first shown; 22 were once held at the same time. Lasers take 4, and the watch, chips, hand
player, translations and 3D views come on top. SteamVR has 128 for all programs. The overlay already copes with "no room" (error 13) by letting hidden ones go.

**Sizes.** From small tiles to about 1600 x 650 (keyboard) and 1280 x 800 (Home). Painted on the processor, premultiplied.

**Orders** in use: 1 to 30 for worn things, screens, menus and lasers; 898 to 901 for chips; 1000 and 1001 for the quit veil.

## 2. The seam

```
overlay process (unchanged pages, menus, lasers, hit tests)
   -> orbiters-openvr: Client, Overlay, Input, Compositor        unchanged
        -> tables of functions
             Windows: SteamVR's            Mac: ours, new: orbiters-openvr/src/headset.rs
                                                  <-> one shared file <-> vrhost -> the headset
```

**`headset.rs` answers the tables:**

- **Overlays**: a slot of the list each; "no room" is error 13, as SteamVR says it. A picture is copied once into that quad's ring.
- **Poses**: the newest sample of the file, carried on by its speeds to the time asked for; older times from the ring of samples.
- **Actions**: it reads the overlay's own binding file for Touch controllers, so what is bound where stays written in one place (`actions.rs`).
- **Kept from the game**: a set active at overlay priority becomes bits per hand and control in the file; vrhost clears those controls before the game sees them. `orbit::block`'s rules stay the overlay's.
- **Controllers' poses**: OpenVR's pose of a Touch controller is not OpenXR's grip. Ours must be the one VRChat is given by the OpenVR layer (OpenComposite), or every place kept on a hand is off. The numbers are Valve's, from its controller model files; the layer is GPL-3.0, so nothing is copied from its source.

**What does change in the overlay**, small and by name:

- `connect_steamvr` and `Server` connect to the file on a Mac;
- `Here::vr_overlay` is a constant today. It becomes a question that also asks the engine, as `camera_frames()` does;
- the service starts the overlay by "a headset is connected" instead of "SteamVR runs";
- start-up steps that write to SteamVR's settings and applications are skipped (`steam_vr` stays false on a Mac);
- VRChat's process, compared with the scene's, has to be one both sides name alike. To be looked at.

**Tied to Windows or D3D11:**

| What | On a Mac |
| --- | --- |
| `gpu.rs`: pictures as D3D11 textures | not needed: `Presenter` already has the way with plain pixels, and it compiles here |
| `mirror.rs`, `stream.rs`: reading the eyes (Quick Menu check, camera tools, translation, codes, someone near) | `mirror_absent.rs` says "none" and the features stay off. Later: vrhost has the picture and can hand out a part of it |
| `worlds/*`: 3D views, drawn by wgpu | wgpu draws on Metal; only the hand-over is D3D11. Later: into the quad's ring, which both sides can wrap as a Metal buffer |
| `worn/*`: the avatar before VRChat; `floating/screen`: the computer's screen (Windows' capture) | later, each a piece of work of its own |
| `gpu_sheet*`, `dcomp.rs`: scrolling lists on the graphics card | painted on the processor instead; to be measured |

### The point that decides how it feels

Today vrhost draws the panel **into the game's picture**, and only when the game hands one over. With the headset at 72 and the game at 36 or less, quads and
lasers would move at the game's rate. Placing them in vrhost does not cure that by itself.

**Asked of the VR builder:** while a quad is shown, send a picture for every frame of the headset. When the game has no new one, take its last
picture with **its own** eye poses and draw the quads over it with the hands' newest poses. The headset turns it for the head as it does now.
It costs one more pass and one more encoding: about 7 ms of the 13.9 at 1440 x 1584 in `RESULTS.md`, on the encoder, which took nothing measurable from the
graphics card. What it does to a heavy world and to the Wi-Fi has to be measured first.

**Beside VRChat's own menu the opposite is wanted.** That menu moves in the game's steps; tiles at 72 would swim against it. The overlay knows
this and moves those parts in the game's rhythm by a forecast tuned on SteamVR. Here vrhost knows exactly which hand pose the shown picture was
drawn with, so a quad can be anchored to **the hand as the game saw it** (`VRP_Q_AS_GAME`). That should sit closer than on Windows. It needs
one small change in `present.rs`; the first version uses the forecast as it is.

## 3. `vr_panel.h`, version 2, as a proposal

vrhost takes version 1 and 2 by the `version` field. The engine names it as `"overlay"` in `vr_features`. The same file has to be accepted by a **game's
start**, not only the lobby: `steam play … --vr --panel <file>`.

```c
#define VRP_MAGIC 0x4c505256u /* 'VRPL' */
#define VRP_VERSION 2u
#define VRP_HEADER 65536u     /* the pictures' pool begins here */
#define VRP_QUADS 96u
#define VRP_BUFFERS 3u
#define VRP_EVENTS 64u
#define VRP_SAMPLES 128u      /* one every 4 ms: half a second */
#define VRP_FRAMES 32u

enum { /* vrp_quad.flags */
	VRP_Q_SHOWN = 1u << 0,
	VRP_Q_SIDE_BY_SIDE = 1u << 1, /* left half for the left eye, right half for the right */
	VRP_Q_AS_GAME = 1u << 2,      /* on a hand: where the hand was in the game's picture that is shown, not where it is */
	VRP_Q_POINTER = 1u << 3,      /* as the one panel of version 1: vrhost draws beams and dots on it and tells ENTER, LEAVE, DOWN, UP with u, v */
};
enum { VRP_ROOM = 0, VRP_HEAD = 1, VRP_LEFT = 2, VRP_RIGHT = 3, /* the hands: their OpenXR grip */
	VRP_FRONT = 4 };              /* put before the wearer as version 1 does; q is not used, p is right, up, back from the eyes */

enum { /* controls: bits of `held`, `touched` and `take`, and vrp_event.button */
	VRP_TRIGGER = 0, VRP_GRIP = 1, VRP_PRIMARY = 2, VRP_SECONDARY = 3, VRP_STICK = 4 /* its click */, VRP_MENU = 5, VRP_STICK_MOVE = 6 };
enum { VRP_ENTER = 1, VRP_LEAVE = 2, VRP_DOWN = 3, VRP_UP = 4, VRP_RECENTER = 5 };
enum { VRP_CONNECTED = 1u << 0, VRP_WORN = 1u << 1, VRP_GAME = 1u << 2 };

typedef struct vrp_pose { float q[4], p[3], pad; } vrp_pose;

typedef struct vrp_picture {
	uint64_t offset;          /* from the file's start; a multiple of 256 */
	uint32_t width, height;   /* at most 4096 each */
	uint32_t stride;          /* a multiple of 256 */
	uint32_t format;          /* 0 BGRA, 1 RGBA; 8 bits, sRGB coded, premultiplied */
} vrp_picture;

typedef struct vrp_quad {
	uint32_t flags, anchor;
	vrp_pose pose;            /* its middle, in the anchor's space; it faces +z */
	float width_m, height_m;
	float curvature;          /* 0 flat, to 1 a whole cylinder, as OpenVR */
	float alpha, tint[3];
	uint32_t order;           /* higher is drawn later; equal ones from far to near */
	float uv[4];              /* left, top, right, bottom of the picture */
	uint64_t latest;          /* count << 8 | buffer; 0: no picture yet */
	vrp_picture picture[VRP_BUFFERS];
} vrp_quad;

typedef struct vrp_sample {   /* in the room */
	int64_t at_ns;
	uint32_t valid, pad;      /* 1 head, 2 left, 4 right; 16, 32, 64: that one's speeds */
	vrp_pose head, grip[2], aim[2];
	float linear[3][3], angular[3][3]; /* head, left, right: m/s, rad/s */
} vrp_sample;

typedef struct vrp_hand {     /* what it truly does, also where the game is not told */
	uint32_t active, held, touched, pad;
	float trigger, grip, stick_x, stick_y;
} vrp_hand;

typedef struct vrp_event {
	int64_t at_ns;
	uint32_t kind, hand, button, quad; /* quad: of a VRP_Q_POINTER one, else 0xffffffff */
	float u, v;
} vrp_event;

typedef struct vrp_frame {    /* a picture of the game that was shown */
	uint64_t number;
	int64_t sampled_ns, shown_ns; /* the poses it was drawn with; when it was first sent */
	float cpu_ms, gpu_ms;     /* negative: not known */
} vrp_frame;

typedef struct vrp_shared {
	uint32_t magic, version;
	uint64_t file_size;       /* header and pool; as the file was made */

	/* the drawer's */
	uint64_t drawer_ns;       /* atomic: it lives. Older than 500 ms: `take` counts as 0; older than 2 s: nothing is shown */
	uint32_t take[2];         /* atomic, per hand: 1 << control the game does not get */
	uint32_t dim;             /* atomic: the game behind is darker, in thousandths */
	uint32_t recenter;        /* atomic: VRP_FRONT is put there again whenever this changes */
	uint64_t haptic_seq;      /* atomic, as in version 1 */
	uint32_t haptic_hand;
	float haptic_strength, haptic_seconds;
	uint32_t pad;
	uint64_t quads_seq;       /* atomic: odd while the list is written */
	vrp_quad quad[VRP_QUADS];

	/* vrhost's */
	uint64_t seen_seq;        /* atomic: the newest quads_seq it draws by */
	uint32_t reading[VRP_QUADS]; /* atomic: 1 << buffer that may still be read */
	uint64_t beat_ns;         /* atomic */
	uint32_t headset, pad2;   /* atomic: VRP_CONNECTED, ... */
	uint32_t eye_width, eye_height;
	vrp_pose eye[2];          /* in the head's space */
	float fov[2][4];          /* left, right, up, down, radians */
	int64_t step_ns, period_ns, grid_ns, photon_ns; /* atomic, as in vr_link.h */
	uint64_t samples;         /* atomic: how many; number n is sample[n % VRP_SAMPLES] */
	vrp_sample sample[VRP_SAMPLES];
	uint64_t hands_seq;       /* atomic: odd while written */
	vrp_hand hand[2];
	uint64_t events;          /* atomic */
	vrp_event event[VRP_EVENTS];
	uint64_t frames;          /* atomic */
	vrp_frame frame[VRP_FRAMES];
} vrp_shared;
```

**Rules**

- **Every press and release is an event**, wherever the hand points: the overlay times short and long presses by them.
- **`take` is obeyed as it stands**, at the next look at the hands. Which press belongs to whom is decided by the overlay, which takes a control on hover, before any press. A drawer that hangs loses its hold after 500 ms.
- **Reading the list**: copy it, set the bits in `reading`, look at `quads_seq` once more, begin again if it moved, then write `seen_seq`.
- **Reusing memory**: a picture's place, or a quad's slot, may be written again once the list no longer names it, `seen_seq` has reached that list, and its bit in `reading` is clear. Without a beat of vrhost's: at once.
- **The pool** is given out by the drawer. The file can be 256 MiB and mostly empty: only touched pages take memory.
- **The service makes the file**, not the overlay's process: a restarted overlay goes on in the same file and first clears the list.
- Every offset, size and number is checked by vrhost before use; a wrong quad is left out, not the whole list.

**Questions to the VR builder**

1. Is a picture for every frame of the headset affordable (section 2)?
2. Does OXRSys tell the hands' speeds? If not, the valid bits stay clear and N4N0 takes them from the samples.
3. May it be POSIX shared memory instead of a file on the disk? Pages of a mapped file that change all the time may be written out to the disk.

## 4. What cannot be the same

| On Windows | On a Mac |
| --- | --- |
| **SteamVR's dashboard**, with N4N0's tab in it | there is none. The tab stands by itself before the wearer: Home, the same page |
| SteamVR's button opens the dashboard | Meta's button is never seen by us. The **left controller's menu button** opens and closes Home: SteamVR takes that one for its dashboard on Touch controllers, so VRChat does not need it. N4N0 keeps it from the game while the overlay lives; one constant undoes that |
| SteamVR's keyboard in Home's fields | none. N4N0's own keyboard serves the menus' pages; for Home it comes later |
| The Quick Menu check in the eye's picture | at first by the button alone: a menu VRChat closes by itself can leave our tiles up until the next press, their close button or the time limit |
| Trackers, smoothing driver, Space Calibrator, SteamVR settings | nothing to act on; not shown |
| Other programs' overlays | none |
| Fast walk, dragging and turning the space | no chaperone. vrhost could move the room it tells the game; a decision of its own, later |
| Sharpness and delay | everything passes the video to the headset: small words are softer, and hands and lasers trail by that way |

## 5. The order of work

**0. Measured first**, by the VR builder: a picture for every frame of the headset. The game was seen at 9 to 16 a second, so its rate is no fallback.

**1. The first version to try**

- vrhost: the list, anchors, order, alpha, `take`, events, samples; `--panel` with a game.
- N4N0: `headset.rs`, the service starting the overlay with a headset, the pages' switches.
- What the owner gets: **Y or B opens the tiles around VRChat's Quick Menu, held it opens those around the wheel**, on that hand, as on Windows; the other hand's laser points and presses, and VRChat does not feel that press; the watch opens the standalone menu, its page can be taken with the grip; notifications and chips; Home before the wearer when no game runs.
- Left out by name: 3D views, translation in view, camera tools, codes, computer's screen, avatar before VRChat, fast walk and space.

**2. Fit**: `VRP_Q_AS_GAME` beside VRChat's menu, places on the hand checked with a Quest Pro, Home over the game, cost of painting measured.

**3. What needs the eyes**: a part of the eye's picture from vrhost; then the Quick Menu check, translation, codes, camera tools.

**4. The rest**, each when wanted: 3D views over Metal, keyboard for Home, moving the space, the computer's screen.

**Checked without a headset**: `headset.rs` against a stand-in vrhost in the same process, for what a real mistake would break (a press lost or given twice, a
hold that stays, a place reused too early, a wrong hand); the overlay's idle bench on it; `check_panel.py` with several quads. Places on the
hand, sharpness and delay can only be judged in the headset.

## 6. What becomes of the lobby and its panel

It is the same overlay without a game: no scene, so the Home tab stands before the wearer, in the same process, through the same file, and stays there or goes as the game comes.

| Part 2 as written | Later |
| --- | --- |
| The switch, off by default, with its words in nine languages | stays |
| Keeping the lobby: when it starts, ends, and starts anew for another quality; its holds during updates and pairing | stays; its file is the overlay's |
| Home in the headset (`tab::Surface`, what opens on the Mac's screen) | stays |
| `overlay/headset.rs`, a process that draws one panel | goes: the overlay's process does it |
| `headset_panel.rs`, version 1 of the file | goes, replaced by version 2 |

I recommend to test and commit part 2 as it stands: with an engine that has `"panel"` it already gives Home without a game. The day the engine names `"overlay"`
and N4N0 asks for that engine, its drawer is deleted, so two ways are never kept side by side.

The switch rules the time **without** a game only. During a VR game the headset is connected anyway, no port is opened for the overlay, and it follows
the setting that shows N4N0's menus in VR.
