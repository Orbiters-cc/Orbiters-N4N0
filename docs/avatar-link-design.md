# The worn avatar from the other computer: design

Status: accepted on 2026-12-28; pieces 1 to 3 are being built. Written against `b1260/train55`; line numbers of files marked (*) are those of
`b1260/avatar`, which is changing them.

Home shows the avatar worn, in 3D, from its Unity project. When only another of the person's computers has that project,
that computer sends what the character engine draws, never the project. It works in both directions (Windows and Mac), shows
the avatar as soon as it can be drawn, makes it sharp just after, keeps it, and asks again only for what changed.

**In short.** One new request kind on the device link. The computer with the project packs the avatar once into one file: the
model (about 1.4 MB), the same pictures at 256 (about 0.14 MB) and at up to 1024 (about 1.7 MB). The other one reads pieces of
that file, shows the avatar after the first two parts and again when the third is there. With the file ready, that is computed
at 0.23 s and 0.45 s on 100 Mbit/s. The first reading of the Unity project adds 0.5 to
1.1 s from an SSD (M, below).

Every figure is marked: **M** measured, **C** computed from measured ones, **A** assumed.

## What was measured

A throwaway program linked to the real `orbiters-character` (outside the repository), on an Apple M3 **busy with other builds**
(load 19 to 41 over the run), one run: read times as "about", and likely better on a quiet computer. The avatar is made up:
72,080 triangles, 37,462 corners, two meshes, 150 bones, 100 face shapes, eight pictures of 2048 at the source, 3 PhysBones.
Real avatars will differ; triangle order and pictures were made irregular on purpose, because tidy ones compress too well.

| What (all M) | Size | Time |
|---|---|---|
| Today's kept form (`Character::write`), pictures at 1024 | 14,993 KB (model 11,767, pictures 3,226) | written 8.5 ms, read and checked 7.9 ms |
| Its model only squeezed, deflate 6 | 10,117 KB | 337 ms |
| **Packed model, deflate 6, only the shapes used** | **1,355 KB** (2,644 before squeezing) | packed 72 ms, unpacked 9.0 ms |
| The same with zstd 3 | 1,284 KB | packed 8.2 ms, unpacked 3.5 ms |
| The same with all 100 shapes, deflate 6 | 4,353 KB | packed 167 ms, unpacked 22 ms |
| **Eight pictures at 256** | **136 KB** | made 12 ms, decoded 1.3 ms |
| Eight pictures at 512 | 467 KB | made 23 ms, decoded 3.6 ms |
| **Eight pictures at 1024** | **1,659 KB** | made 80 ms, decoded 18 ms |
| Eight pictures at 2048 | 5,575 KB | made 173 ms, decoded 50 ms |
| `Stage::new` (upload, sizes), 256 / 1024 | | 5 ms / 38 ms |
| First picture of the program, shaders' pipelines included | | 146 ms (983 ms in an earlier, busier run) |

Picture times use 8 threads. What rounding costs, against the source: places at most 0.018 mm, normals 0.058 degrees, texture
places 0.006 of a texel at 1024, weights 0.0002. In a 900 by 1200 picture 1,248 of 4,320,000 values differ by more than 8 of
255: looked at, they are single pixels on outlines, where a triangle's edge falls on the other side of a pixel. Not visible.

**As built** (`orbiters_character::packed`, the same avatar, load 13, middle of nine): 3,136 KB in all, of it the model 1,359, the small
pictures 135 and the sharp ones 1,641; packed in 125 ms, the model alone 51 ms; opened with small pictures in 9 ms, with sharp ones in 18 ms.

**The first reading of a Unity project** (`tools/avatar-cold-read`: `character::load`, then `pack`; Apple M3, internal SSD, load 11 to 17, two cold runs each):

| | Cold | Warm | Read from the disk, cold |
|---|---|---|---|
| Unity's database there (opened in Unity before) | **0.49 and 0.50 s** | 0.45 s | 272 MB |
| No database (copied, never opened): every `.meta` file | **1.06 and 1.03 s** | 0.86 s | 292 MB |
| Read before, nothing changed (the `.orb` file) | | 0.01 s | |

Packing took 0.08 s more in each. The reading process needed up to 572 MB of memory.

The same program on Windows 11, Defender's real-time protection on: with the database 0.93, 0.89 and 0.89 s, without it 1.28 and
1.26 s, read before 0.02 s; packing 0.16 to 0.18 s, 3,068 KB. **These are not cold numbers:** the files had been written minutes before and
were most likely still in memory. Against the Mac's warm ones that is about twice as long with the database and one and a half times
without; other programs were being built on that computer, and the cause was not looked at. It speaks for packing ahead there.

- *The project* is made up: 15,915 assets with their `.meta` files in 12 roots, a scene of 4,000 other objects (1.6 MB), a prefab, a
  binary FBX of 26 MB (126,000 triangles in 9 meshes, 238 shapes of which 35 are used, 154 bones), 21 pictures of 2048 and 4096
  (209 MB), 9 materials, an FX controller of 2.3 MB with 60 clips, 20 PhysBones, a 40 MB `SourceAssetDB`. The avatar came
  out whole. The other assets' own data are holes: the reader never opens them.
- *Cold:* every file's pages were dropped, and none of about 280,000 was left in memory (`mincore`); then 477,783 other files were
  looked at, more than the system remembers (251,499), so the project's names were forgotten too. The bytes the process
  itself read from the disk agree. Not proven cold: the file system's own tables, and the drive's cache.
- *Not measured:* a true cold read on Windows, a hard disk, models read from Unity's `Library/Artifacts`. A hard disk would take about
  3 s with the database, and a minute or more without it (C, from 272 MB at 120 MB/s and one seek a `.meta` file).

## 1. The format

One file per avatar, `N4N0AVTR`, version 1. The same bytes are what the source serves, what travels and what is kept.

| Order | Section | What | Size here |
|---|---|---|---|
| 0 | List | format version, avatar id, each section's kind, picture number, length, unpacked length and BLAKE3 | under 2 KB (C) |
| 1 | Model | everything but pictures | 1,355 KB |
| 2 | Small pictures | all of them, longest side 256, colour JPEG quality 80 | 136 KB |
| 3… | Sharp pictures | one section each, longest side 1024, colour JPEG quality 90 | 1,659 KB in all |

**The model.** Bones at rest (world places are worked out again by `Skeleton::new`), the humanoid's bones, materials, meshes
in their order with their names, PhysBones, colliders, view position, eye look, eyelids and visemes. Sent as columns:

| List | Kept as | Squeezed |
|---|---|---|
| Places | 3 × 16 bit within the mesh's box | 173 KB |
| Normals / tangents | octahedral, 2 × 12 bit, and a sign for tangents | 117 / 122 KB |
| Texture places | 2 × 16 bit within their range | 122 KB |
| Joints / weights | 16 bit index / 12 bit, sum put right on arrival | 18 / 122 KB |
| Triangles | difference from the one before | 187 KB |
| Shapes' offsets | corner by difference, place 16 bit within the shape's range, normal | 486 KB |

Each column is written as differences, low bytes and high bytes apart, then deflate 6.

- **Why not only squeeze today's form:** 7.5 times larger (10,117 against 1,355 KB): 0.8 s more on 100 Mbit/s (C).
- **Deflate, not zstd:** zstd is 5 % smaller and saves about 12 ms on arrival at 100 Mbit/s, transfer and unpacking (C).
  Deflate is already in the app's process in Rust; packing happens once. Not worth another library for untrusted bytes.
- **Shapes:** the engine moves blinks, a few visemes and what the avatar wears by default: 23 of 100 here. The others keep
  name and place with no offsets, so every index stays right. One function, `face::needed(&Character)`, says which; the
  packer and `Model::new` both use it. When the engine uses more of them, the packer's number goes up and avatars are packed again.
- **Small things beside far ones:** a mesh whose steps would show (more than a fiftieth of its usual edge) takes 24 bits a place.
- **PhysBones:** already a few hundred bytes to a few KB, sent whole; settling is worked out where it is shown.
- **Parts on and off:** meshes stay separate, in order, with names, so `Part::key` is the same on both computers. Parts
  switched off are sent too. The choice stays each computer's own in v1.
- **Left out by the sender:** N4N0's own parts (`leave_out`), unused shapes, `left_out` texts, and every path.

**Pictures.** Today `Stage` decodes JPEG or PNG, halves anything above 1024 and uploads RGBA8 with its smaller sizes (5.5 MB
per 1024 picture). Both computers' cards take BC7 (M on the M3: BC, ASTC and ETC2 all there; Windows DX12 cards: A, always). Two
ways were compared:

| | On the wire, 8 at 1024 | On arrival | New code |
|---|---|---|---|
| **JPEG, alpha apart (chosen)** | 1,659 KB (M) | 18 ms decode (M) | small |
| BC7 with smaller sizes | 10,920 KB before squeezing (C) | none | an encoder, a second upload path |

BC7 would save graphics memory, not time. It can come later without touching the link. Nothing above 1024 is sent, because
the engine draws nothing above it. A picture with transparency goes as a colour JPEG and an alpha plane: 450 KB instead of
1,609 KB as a PNG (M). Colour under fully clear pixels is filled from its neighbours first, or JPEG mixes it into the edge. That is done only where
every material sees through the picture; a surface picture's fourth number is kept exactly and its colours are left alone. A fourth
number no material reads, and a picture no material shows, are not sent. A JPEG already small enough is sent as it is. Until `decoded`
has its hook, `packed::open` puts the two parts together as a PNG (in the 18 ms above).

## 2. The messages

**What they ride on:** a new kind, `AVATAR` = `0x0600 "avatar.read"`, request up to 4 KB, reply up to 1 MiB, idempotent,
`direct_only`. The alternative, the link's blobs, resumes and has its own speed limit, but it has two places each way shared
with media: one long video could hold the avatar back for minutes. `orbiters-device-reconstruct` already reads by ranges
the way meant here.

| Request | Answer |
|---|---|
| `Look { avatar, have }` (`have`: the kept version, if any) | `Same`, `Nothing`, `Making`, `Playing`, `Failed`, or `List`; the first and the last with `chosen`, `saved` and `making` (a newer one is being packed) |
| `Bytes { version, section, offset, len }` | the bytes (fewer than asked while a game runs there), `Later`, or `Gone` (packed again meanwhile: look again) |

Every message begins with the format number, so that two different apps can always say so and nothing more.

- **Version** = BLAKE3 of the list of sections' hashes. A recoloured picture gives a new version, but only its own section
  and the small pictures come again.
- **Noticing a change** costs one `Look`: the source compares the dates and sizes of the avatar's files (`files_now`, no
  file read) and answers `Same` in under 100 bytes. Asked when Home begins to show the avatar, then every 30 s while it
  does. When files changed, the packed one there is keeps being served with `making`, and the avatar is packed again.
- **`Making`** is asked again after 0.5 s, then every 1 s, for at most 3 minutes.
- **Pieces** of 768 KiB, two on their way at once, model first, then small, then sharp. Sharp pictures in order of the
  surface they cover. A section whose hash is wrong is asked once more, then the avatar is refused.
- **Which computer:** all present ones are asked together. One whose project was chosen by hand wins, then the newest save.
  The source always uses its own hand choice first (`Copies::of`), then `character::find`.
- **A project here always wins.** Nothing is asked of anyone when this computer has the avatar.

**Who may ask:** the same checks as project sharing, before the work and again before the answer leaves: a device of the
person's current roster, a valid lease, the same account, a direct path, `devices.sync` and `devices.share_projects` on. No new port, no server storage, no new program.

**While a game runs** (`copies_wait`):

| On the computer that | What happens |
|---|---|
| **has** the avatar | An avatar already packed is served, even when its project changed since. No project file is read or looked at, nothing is packed. Pieces of at most 256 KiB, one at a time, 4 MB/s, and `Later` while anything else of the link is under way. What was asked for and is not packed, or not as it was, is packed after the game. `Playing` only when nothing is packed. |
| **asks** | It asks nothing, and stops what is on its way; parts that arrived whole are used after the game. |

**Different app versions:**

| Case | What happens |
|---|---|
| The other app is older and does not know the kind | `Reply::Ignored`; Home says to update N4N0 there; asked again when its version changes |
| Both know the kind, other format version | `Format { mine }`; Home names the computer to update (the lower number) |
| A kept file of an older format | Counts as not there and is asked for again; deleted once replaced |

One format at a time; no conversion between versions.

## 3. From choosing the avatar to the picture

The avatar above, link already open, the packed file ready at the source. Usable rate taken as 92 % of the line (A).

| Step | 100 Mbit/s | 300 Mbit/s | |
|---|---|---|---|
| Not found here, window tells the service | 20 ms | 20 ms | A |
| Asked, brought, hashed, written | 150 ms | 66 ms | M, below |
| Window told | 30 ms | 30 ms | A |
| Unpacked, checked, small pictures put in | 9 ms | 9 ms | M |
| Pictures decoded, `Stage::new`, next frame | 22 ms | 22 ms | C from M |
| **First picture** | **0.23 s** | **0.15 s** | C |
| All of it here, from the same start | 310 ms | 116 ms | M, below |
| Told, opened again (18 ms, M), decoded, uploaded, next frame | 120 ms | 120 ms | C and A |
| **Sharp picture** | **0.45 s** | **0.26 s** | C |

What comes on top:

| Case | More | |
|---|---|---|
| The very first 3D picture since the app started | 0.15 to 1.0 s, as today for a local avatar | M |
| The source has read the project before but not packed it | about 0.25 s: start a process 0.1 (A), read 8 ms, pack all of it 125 ms (M) | A and M |
| **The source has never read the project** | **0.7 s with Unity's database, 1.3 s without** (SSD): read, pack, start a process 0.1 (A) | C from M |
| 40 pictures instead of 8 | first +48 ms, sharp +0.6 s in all at 100 Mbit/s | C |
| Kept here already | no link: about 0.05 s after the file is read | C |

The link's part, measured (`orbiters-avatar-link`'s `how_long_it_takes`: two real links on loopback, 3,226 KB as random bytes, the
answers held back to the line's rate; asked, brought, hashed and written, middle of five):

| | 100 Mbit/s | 300 Mbit/s | As fast as it goes |
|---|---|---|---|
| It can be drawn | 150 ms | 66 ms | 14 ms |
| All of it is here | 310 ms | 116 ms | 22 ms |

So the link is not the slow part. What makes the feature quick is packing **before** anyone asks: when a computer notices
the worn avatar change, and it has the project, and another computer of the person is present, it packs then. Both computers
learn of the change from VRChat by themselves. Without that, the first showing of each avatar waits about a second for
Unity's files on an SSD, and up to minutes on a hard disk that holds a project Unity never opened.

## 4. What is kept

| Where | What | How much | When it goes |
|---|---|---|---|
| Source | `<cache>/avatar-link/packed/<avatar>.n4a` | with the other: 256 MB | least recently used first |
| Receiver | `<cache>/avatar-link/elsewhere/<avatar>.n4a` | the same 256 MB | least recently used, 60 days unseen, computer removed from "My devices", sharing or sync switched off here |
| Receiver, on its way | `<cache>/avatar-link/coming/<hash of the avatar's id>/` | one avatar, at most 128 MB | when done, refused, another avatar is worn, or the service starts |

- About 3 MB for the avatar above, so some 80 avatars (C). File names are made here, of the avatar's id once it is one or of hashes, never a name from the link.
- A kept avatar is shown when the other computer is off, and stays when its project is gone there (question 2).
- Both folders go in the cleaner (`controller/cleanable.rs`), in the row of small 3D pictures.
- The local `.orb` cache stays as it is in v1. It can take this format later; changing both at once risks what works.

**Who does what.** The service owns the link: it fetches, checks hashes and writes to `coming/`, and never unpacks. The window
unpacks on its existing worker, runs every check, shows, and only when all is checked writes the one file under a temporary
name and renames it. So nothing broken or partial is ever kept. If the window finds a fault it tells the service, which
does not ask for that version again. On the source, packing runs in a short process of the same program (`--pack-avatar`,
like `--keep-projects`), so the service keeps its memory limit; low priority, stopped when a game starts.

## 5. Limits and refusals

Checked before anything is allocated. "Here" is the avatar above.

| Limit | Value | Here | How it is tested |
|---|---|---|---|
| List of sections | 64 KB, 514 sections | 10 | a list claiming more is refused with no memory taken |
| Model squeezed / unpacked | 48 MB / 96 MB (at most 252 MB set aside at once, M) | 1.4 / 2.6 MB | lists that only say they are long: nothing is set aside; the largest one allowed, its memory watched |
| All of one avatar | 128 MB | 3.2 MB | sum over the list, before the first piece |
| Meshes, materials, bones | 1,024 / 1,024 / 4,096 | 2 / – / 150 | one table test: each count at its limit and one above |
| Corners, triangles | 2 million, 4 million, all meshes together | 37 / 72 thousand | same table |
| Shapes, offsets | 4,096 per mesh and 65,536; 4 million | 100 / 48 thousand | same table |
| PhysBones, colliders | 1,024 each | 3 | same table |
| Bones' depth | parent before child, 256 deep | | a loop and a long chain |
| Pictures | 512, side 1 to 1024, size read before decoding | 8 | a JPEG whose header says 60,000 |
| Numbers | finite, within a million; every bone has a place | | NaN, infinity and sizes that grow without end, in the head; the columns cannot say either |
| Every index | inside its list (`Character::check`) | | existing test, plus random bytes changed in a good file |
| Name lengths | 256 bytes, UTF-8 | | same table |
| Unpacking time | 5 s, can be stopped | 9 ms | stops when another avatar is worn |
| Whole transfer | no piece for 20 s, or 3 minutes | 0.3 s | peer that stops answering |
| Requests at the source | four pieces at once in all, one while a game runs, `len` up to 768 KiB, inside the section | | offset past the end, overflow |
| Free disk | 1 GB left after it | | `config.free_space` stand-in |

What a person sees. One line, where Home already says "Getting it ready for Home…", in the 11 languages:

| When | Line |
|---|---|
| Coming (after 1 s without a picture) | "Coming from {computer}…" |
| Other computer is in a game and has nothing packed | "{computer} has it. It comes when the game there is over." |
| Older app there | "Update N4N0 on {computer} to see it here." |
| Newer app there | "Update N4N0 here to see it." |
| Its project could not be read there | "{computer} couldn't read its Unity project." |
| Broken, too large, stopped too often | "It couldn't be brought from {computer}." and the button "Try again" |
| Nobody has it, or that computer is away and nothing is kept | as today: "No Unity project here has it. Choose one…" |
| Sharp pictures missing | nothing; the softer avatar stays and the rest is asked for again |

As built (`home_character/elsewhere.rs`): Home says every 20 s which avatar it wants, while it shows and no project here has it. Nothing
is said for the first three seconds unless the link has an answer. While it comes, and when it could not be brought, its picture stands in
its place with the line close under it, so that Home's columns stay where they are through a retry; the other lines, and every line where
the window is too narrow for the picture, are beside its name. A computer's name is cut after 26 letters. An avatar that stands there sharp is not replaced by a soft newer one: it
waits for all of that. A kept file that turns out to be no avatar is deleted, and comes again.

**Packing ahead**, as built (`Service::ahead`): every ten seconds the service looks whether another avatar is worn, and every five minutes
whether its project was saved since; only outside games, with sharing on, and with another computer directly reached.

A failure while an avatar is shown never takes it away. While a game runs here, Home rests as a picture as today and nothing is asked.

## 6. The work, in pieces

| # | Piece | New files | Test that can fail for a real mistake |
|---|---|---|---|
| 1 | Format: pack, unpack, limits | `orbiters-character/src/packed/{mod,columns,limits}.rs` | made-up avatar out and back: the same skeleton, faces, part keys, errors under the bounds above; 2,000 random changes never panic nor pass the memory limit |
| 2 | Pictures: small, sharp, alpha apart | `orbiters-character/src/packed/pictures.rs` | a cut-out picture keeps its edge; offscreen picture before and after |
| 3 | The exchange: messages, source, receiver | `crates/orbiters-avatar-link/` (`wire.rs`, `serve.rs`, `fetch.rs`) | over loopback: first, then sharp, `Same`, one picture changed brings one section, cut in the middle, wrong hash, device removed mid-way, game starts mid-way |
| 4 | Packing process and packed cache | `orbiters-desktop/src/avatar_pack.rs`, `orbiters-projects/src/character/packed.rs` | hand choice wins over newest; changed file gives `Making`, then a new version; killed process leaves no file |
| 5 | Service: turn, state, commands | `controller/avatar_elsewhere.rs` | two controllers in one process (`devices_link_tests.rs`): sharing off, sync off, other account, all refused |
| 6 | Home: read it, show twice, lines, languages | `home_character/elsewhere.rs`, `pages/home/elsewhere_line.rs` | small then sharp goes on without starting the animation again; broken file is not kept; local project wins; each line pictured |
| 7 | Packing ahead for the worn avatar | in 4 and 5 | not in a game, not with no other computer present, once per version |

Pieces 1 to 3 touch nothing the other agent has. 1 and 3 can be made side by side; then 2, 4, 5, 6, 7.

**Hooks into files being changed now** (each a few lines; after `b1260/avatar` is merged):

| File | Hook |
|---|---|
| `orbiters-character/src/lib.rs` | `pub mod packed;` |
| `orbiters-character/src/stage.rs` l.596 (*) `decoded` | the form with alpha apart: one branch at its start |
| `orbiters-character/src/face.rs` l.133 (*), `mesh.rs` `Model::new` | `needed()`: shapes used by the face or with a weight, one function for both |
| `home_character/mod.rs` l.198 (*) `None => Found::Nowhere` | ask `elsewhere::read` first |
| `home_character/mod.rs`, `From` | one field: the version shown, so `Same` holds |
| `home_character/mod.rs`, `follow`, the `LOOK_EVERY` test | look at once when the service's state for this avatar changed |
| `home_character/mod.rs`, `said` | one more `Said::Elsewhere(…)` |
| `pages/home/wearing.rs` l.430 (*), `figure.rs` l.287 (*) | draw that line |

No hook in `rig`, `player`, `light`, `shaders`, `own`, `clothes`, `view`: `View::set_character` already replaces the same avatar in
place. Others outside that work: `orbiters-link/src/wire.rs` (kind, `KINDS`), `device_link.rs` l.316 (handlers) and its turn,
`controller/devices.rs` l.847 (beside `projects_turn`), `devices.rs` (`Action`), `main.rs` l.341 and `harness.rs` l.25 (mode),
`cleanable.rs` l.303.

**The trial on one computer.** Two release builds of the app, each with its own `--sandbox` folder, `ORBITERS_NO_NETWORK_LISTENING=1`
(loopback only, no macOS question) and `ORBITERS_SANDBOX_API` at the local server router that `orbiters-devices-peer/check.py`
starts, both signed in as its made-up member and paired there. A made-up Unity project in A's folder only; both wear its avatar
through the VRChat stand-in (`ORBITERS_SANDBOX_VRCHAT`). Then:

1. B shows it: film, and the times of section 3 from B's log. The same with A and B exchanged.
2. Change one picture in A's project: B follows within 30 s, and its log says one sharp section and the small pictures came.
3. Close A, start B again: it stands there.
4. Stop A in the middle: nothing kept, the line is right, and it finishes when A is back.
5. A slowed line (a limit in the test peer) for 100 and 300 Mbit/s, against the table above.

**Settled on 2026-12-28: not on a Mac.** The app keeps the key of "My devices" in the login keychain; a build that is not signed by the team
has no "My devices" at all, and a signed one would open the person's own keychain. That guard stays. In its place
`home_shows_the_avatar_of_the_other_computer` runs the real Home of one computer over the real link of two devices' services, in one
process: nothing while the other shares nothing, then sharp and kept, and there with the other one gone. It says nothing of times or of memory.

What was to be settled: whether two sandboxed apps on one Mac can pair without the keychain. The test peer uses `--store file`; the app
may need the same switch for sandboxes only. If not, app against test peer, both ways round, is the fallback. Loopback says
nothing about the real network: the last check is the two real computers, on a nightly, read from the log.

The log says, without names: source, time to list, bytes, first and sharp picture, and how long the Unity reading took.

## 7. Left out of v1, and what is to be decided

Left out: animations and expression menus; parts switched on or off travelling between computers; BC7; pictures above 1024;
other people's avatars; avatars not worn; relayed (not direct) connections; the local cache in the new format; older formats side
by side.

Asked of the owner, and decided as proposed on 2026-12-28, but for the fourth:

1. **Does "Share Unity projects" off also stop avatars?** Proposed: yes, one switch, and its text says so.
2. **Does an avatar stay here when its project is deleted on the other computer?** Proposed: yes, until its space or age limit.
3. **Packing ahead (piece 7):** when the worn avatar changes, the computer with the project reads it in the background, some
   seconds of one core, outside games. Proposed: yes; without it the first showing waits.
4. (Decided: see "While a game runs".) **While a game runs on the other computer, nothing comes**, as asked. The common case may be exactly that: playing on one
   computer, looking at Home on the other. Packing ahead cannot help if the avatar was changed in the game. Proposed: keep the
   rule in v1. Later, perhaps allow an already packed file (about 3 MB, no reading of the project).
