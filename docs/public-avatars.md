# Public Avatars

A gallery of public VRChat avatars to wear (batch 1201, stream E). Two ways in:

- **The window**: Home, "N4N0's features", the **Public Avatars** button beside All tools. The page takes Home's place;
  its caption (or Escape) goes back. SteamVR's dashboard tab is the window's Home, so it has it too.
- **The menus beside VRChat's**: All tools, the **Public Avatars** tile (in VR and in desktop mode).

Both show the same three lists (`crates/orbiters-desktop/src/public_avatars.rs`), the avatar picked on the right with
VRChat's picture, who made it, its platforms and ranks, and **Equip**.

## Where the avatars come from

| List | Source | Needs |
|---|---|---|
| Found (while searching) | the avatar databases this app may ask, then the featured and favourite names already read | a database connected (below); else names known here only, and the page says so |
| Featured on VRChat | `GET /avatars?featured=true&releaseStatus=public` (VRChat's API, the person's session) | VRChat sign-in in the app |
| Your favorites | the account's avatar favourite lists, public ones only (the avatar gun's requests) | VRChat sign-in in the app |

### The avatar databases (`crates/orbiters-core/src/avatar_search.rs`)

VRCNext (github.com/shinyflvre/VRCNext, `Services/VRChatAPI/AvatarsAPI.cs`, checked 2026-12-01) searches three:

- **avtr.icu** (`GET https://avtr.icu/search?search=&limit=&offset=`): built for other apps (its public-domain SDK,
  github.com/imZuxi/AvatarSearchAPISDK). It refuses any client whose User-Agent has no contact: a website is not enough
  (403 with `Orbiters-N4N0/0.3.13 (+https://orbiters.cc)`, 2026-12-01); its SDK's example is `MyApp/1.0 you@example.com`.
  **Asked only once a contact of Orbiters' own is built in**: `ORBITERS_AVATAR_DB_CONTACT` at build time (an e-mail
  address or `discord:<handle>`; never a person's own address). Without it, it is never asked.
- **avtrDB** (`GET https://api.avtrdb.com/v3/avatar/search/vrcx?search=&n=`): its FAQ (avtrdb.com/faq) allows personal,
  non-commercial use only "if not otherwise discussed", wants a User-Agent with a contact, asks clients not to use its
  picture CDN, and forbids agent access (coding assistants included). **Never asked** until its operator agrees
  (admin@avtrdb.com or its Discord) and the build sets `ORBITERS_AVTRDB_AGREED` (plus the contact). Its v3 answers carry
  VRChat's own picture addresses, which are the only ones shown.
- **VRCNDb** (VRCNext's own, db.vrcnext.com): every request is signed with a key only VRCNext has. Not used.

Rules the searcher keeps (tests in `avatar_search.rs`): the User-Agent is `Orbiters-N4N0/<version> (<contact>)` and
nothing else of the person goes out (only the words searched and a page number); at most one request a second per
database; a 429 holds it for its `Retry-After` (30 s when unsaid); a 403 holds it for the run; answers kept ten
minutes. Kept out of every list: anything that is not an `avtr_` id, a release status other than public, an `explicit`
or not-`searchable` entry, a `content_sex`/`content_adult` (or `sexual`, `adult`, `nsfw`) tag; pictures only on
VRChat's own hosts. One searcher for the app, in the service: the window and the menus share its pacing and memory.

## Equip

`controller/public_avatars.rs`. Pressed by the person, and only then:

1. Ready? VRChat sign-in in the app, VRChat running with **that** account (its own log says who plays), no 3D picture
   being taken. Otherwise the page says what to do (sign in, start VRChat, wait for a world, the other account).
2. VRChat is asked about the avatar with the person's session (`GET /avatars/{id}`): not public, or gone, and it is
   hidden from every search from then on, and the page says so.
3. The app's one way of changing the avatar worn (`Controller::avatar_gun_wear`, as the avatar gun and the world
   notice's switch do): VRChat's `PUT /avatars/{id}/select`, held as done once VRChat names the avatar over OSC
   (`/avatar/change`), else OSC's `/avatar/change`; each only while the press is still the last one and the account the
   same.

The page shows Equipping…, then Wearing, or the reason it failed with what to do.

A switch that failed is also told outside the page (batch 1316, `controller/not_worn.rs`), wherever it was asked for: a card
with the avatar's name, why, which one is worn still, and Try again (or signing in) where that helps. The window has it on every
page, the headset in its band, the desktop in the corner of VRChat's window; with no window and no game, the system's notification
says it. It failed when it was refused at the press, when VRChat's answer was no, or when the game did not name the avatar: 8 s
after VRChat's API, 8 s after OSC, and up to 45 s from the press where VRChat's API had said yes (the game may be downloading it).
Named later still, it is worn and the card goes. The next press takes the card away too.

What is worn (`controller/wearing.rs`) is what VRChat or the game said last. The record of avatars worn here says it only until
either did: one chosen with the game closed is not in that record.

Nobody signed in to VRChat here, or the sign-in not offered to this Orbiters account (batch 1260; Home's Wearing goes the
same way):

- VRChat closed: the sign-in is asked for, as before.
- VRChat playing: OSC's `/avatar/change` alone (`Route::Osc`), held as done once VRChat names the avatar. Nothing is asked
  of VRChat's API, so an avatar no longer public or with no PC build is not known beforehand, and VRChat not following
  marks no avatar as gone. Undo puts back the avatar OSC last named.
- OSC off (the camera tools' own finding, `osc_off_of`): said at once with how to turn it on, nothing sent.
- VRChat did not follow: the favourites are given as the reason only when its OSC is known to be on (it sent something since the
  press, or its OSCQuery tree lists values); else both reasons are said.

## Filters

A platform (PC, Android, iOS) and a rank (Good or better, Medium or better) keep what every list shows. A platform
filter hides avatars whose platforms are unknown; a rank filter hides unranked ones (the rank is read on the chosen
platform, PC when none).

## Not done / to decide

- Turning the databases on needs the owner's decision on a contact address (and avtrDB's operator's agreement).
- Nothing here was seen in a headset; the menus' sheet is checked with `--only public-avatars` screenshots and tests.

## Round 4 (2026-12-02): details, filters, makers, avatars worn

- **Details** of the avatar picked: VRChat's `GET /avatars/{id}` (fresh: only it carries each build's file) and, per
  current build, `GET /analysis/{file}/{version}` (download and unpacked sizes, polygons, materials, PhysBones); kept 30
  min (`controller/public_avatars.rs::details`). Window: picture, maker, Equip on top, the rest in the pane's own column
  (it scrolls beside the grid, never inside it). Menus: a condensed pane.
- **Filters and order** (`avatar_search::Filters`): platforms, rank on each platform chosen, last upload, style, impostor,
  maker; as listed / name / last updated / newest. No size filter (one request per build per avatar) and no status filter
  (public only).
- **Makers**: a maker's name opens "By {maker}". VRChat lists only the account's own avatars (`/avatars?user=me`) and
  featured ones (community spec `searchAvatars`); someone else's come from the lists read here, and from the databases'
  `authorId` search once a database is switched on.
- **You wore** (`orbiters_core::avatar_history`): VRCX's `<prefix>_avatar_history` + `cache_avatar`, N4N0's own record
  (`avatars-worn-history.json`, from OSC `/avatar/change`, this version on), completed by VRCNext's `avatar_tracking`
  (VRCNext keeps no history of avatars worn). Read only, on this computer; the search covers these names too.
- The grid runs to the window's foot (the "blank cutout" under its last row, round 4); a list read empty with nothing to
  say takes no room.

## Round 5 (2026-12-02): shown at once, from one cache

- One cache in the service (`controller/avatar_cache.rs`) answers the window and the menus alike: every list and each
  avatar's details, one small file each in the app's cache folder (`public-avatars/`), read when first asked for.
- Shown at once when kept; past its fresh time (lists minutes, details hours) it is still shown at once and asked again
  behind it, swapped in without moving what is in view (`public_avatars::merge_stable`). Kept 400 days: the bound is its
  weight, 64 MB / 20,000 files for lists and details, 500 MB / 10,000 files for the avatars' pictures (oldest written out
  first). Details for the avatar picked, and prefetched for the two after it and the one before.
- Cleaning surfaces measure and empty it on its own (`avatar_cache::measure`, `avatar_cache::empty`,
  `Controller::empty_avatar_cache`); never part of a quick clean, since the next search would no longer be instant.
- Favourites: one request of the service for all lists (`Request::FavoriteAvatars`) instead of one per list from the page.
