# Unity projects and avatar setup

The **Unity projects** page, immediately after Capture, manages Unity projects and VPM packages without requiring
Creator Companion to run. **Capture → Add to my avatar** uses the same project and avatar inventory.

`crates/orbiters-projects` owns discovery, Unity text-scene inspection, VPM operations, templates, thumbnails, the
setup-request contract, projects' sizes (`size`), the hidden list (`hidden`) and Blender links (`blender`). The
desktop's `pages/projects` holds the window's background jobs and their snapshots. Disk walks, file dialogs, Git,
package resolution, copies, thumbnail decoding and HTTP requests run off the egui thread.

## Storage: Orbiters' own, and theirs read

**Nothing of Creator Companion's or ALCOM's is ever written, locked or repaired.** Their folder
(`%LOCALAPPDATA%/VRChatCreatorCompanion`) is only read (`theirs`: shared with every other use, a file being written or
damaged being an answer of its own), and `tests/no_write.rs` does every action of the page on every state their files can
be in and compares the whole folder, bytes and times. `no_write_tests` reads all the app's code for a writer of the
library's (vrc-get's settings and database connection). Until 0.3.8 the page registered projects in their files: that
could cost other projects their entries, or another program its save.

- **The page's list** is `%LOCALAPPDATA%/Orbiters/unity-gallery.json` (`gallery`): what was added, duplicated or created
  in Orbiters, and what was removed there (it stays off, whoever else lists it, until it is added there again). Written
  whole or not at all, under a lock, with the copy before its last change beside it (`own`). It is put together with
  `settings.json`'s `userProjects` and `vcc.liteDb`'s projects, as they are now; while those cannot be read, or are gone,
  as they last were (`unity-gallery-shared.json`; before the first reading, the last scan of the page).
- **Add to Creator Companion**, on a project they do not list: opens its folder and copies its path for their Add
  Existing Project. Neither documents a way to be given a folder (VCC's `vcc://` links add repositories).
- **VPM** (`vrc-get-vpm` 0.0.17: its resolver and installer) works in Orbiters' own environment, `%LOCALAPPDATA%/Orbiters/vpm`
  (`repos`): settings made from theirs at each use and from what was added, removed, turned on and off in Orbiters
  (`repositories.json`), the listings and the packages. What they downloaded already is copied rather than downloaded again.

ALCOM's `vrc-get/gui-config.json` `guiHiddenRepositories` says which repositories are off, until one is turned on or off
here; those turned off are excluded from dependency resolution. Public suggestions come from `/vpm/known` and
`/vpm/public`; a failed suggestion request leaves manual repository management available and offers Retry.

The page lists every repository version, filters pre-releases on request, installs/upgrades/downgrades/removes with
the upstream resolver and restores missing locked packages. Conflicting changes are refused before application.
Unity is opened only with the editor version recorded by the project (Unity Hub's editor lists, its default and
secondary install folders, VCC's preferred editors, then the editors VCC or ALCOM recorded in `vcc.liteDb`). A missing
editor offers Unity Hub, found through VCC's `pathToUnityHub`, then its installer's uninstall entry, then its usual
folder.

## Without Creator Companion

Nothing on the page needs VCC, and nothing makes its folder. VRChat's official and curated repositories,
never downloaded on a first start, are downloaded on the first look at the packages. The built-in templates come with
the app (above). `ORBITERS_VCC_DIR` points the app at another VPM folder and `ORBITERS_VCC_APP_DIR` at another VCC
installation (empty: none); tests use them with temporary folders (`tests/no_vcc.rs`; `cargo test -p
orbiters-projects --test no_vcc -- --ignored` downloads VRChat's repository into one). Never point them at the
person's real folders in tests.

## Package icons

Package rows show the package's own icon instead of a tinted tile once it is found (`orbiters_projects::icons`), in
this order: the logo the creator set on Orbiters, for a package of a listing Orbiters hosts (its feed at
`<website>vpm/<slug>/index.json`; the logos come from `GET /vpm/public`, kept an hour); else the icon of its author's
website (`author.url` of its newest version's manifest, or of the installed `package.json`), else of its own
(`siteUrl`). A website's icon is the largest its page declares (`link rel=icon`, `apple-touch-icon`, the web
manifest's icons; Safari's mask icon and one-colour icons skipped), else `/favicon.ico`; PNG, JPEG, WebP, GIF, ICO and
SVG are read. A GitHub address (`github.com/<owner>/…`) gives its owner's picture instead of GitHub's mark, and a
GitHub Pages site without an icon its owner's picture too. Requests run on a worker, only for the rows drawn, twelve
packages a batch and four at a time; pages are read up to 512 KB, images up to 2 MB. The answer (the icon at most
128 px, or that there is none) is kept under `Orbiters/package-icons` for a week, a day when none was found; a site
that fails later keeps the icon found before. A picture (solid on 86 % of it at least: an avatar, an app icon with
its own rounded corners) fills its tile; a mark sits on a plate, light behind a dark mark. Icons fade in over the tile.
`cargo run -p orbiters-projects --example icons -- 200 sheet.png` prints where each icon of the shared repositories'
packages came from and draws them on one sheet.

The Package repositories dialog shows each repository's icon the same way, fading in over its tile
(`icons::repository_sources`): the logo Orbiters keeps for a listing it hosts (`GET /vpm/public`), else the icon of the
website the listing is on (its host, then the domain the host belongs to: packages.vrchat.com, then vrchat.com; a
GitHub Pages listing gives its owner's picture), else the website of its packages' authors (the most common
`author.url` of its packages). A repository turned off shows it dimmed.

## Covers and world thumbnails

A project's cover is made of the pictures it has: avatars (and worlds) without one are left out of the collage (one
picture fills the cover, two sit side by side, three as one large and two small, four or more in a square with how
many more on the last), and a project without any picture shows its kind's icon. Pictures fade in over that
placeholder. In the panel's avatar list, an avatar without a picture shows its initial on a tile of its own colour.

Pictures are never taken away while their avatar or world is in the project. The window keeps each picture it showed in
`%LOCALAPPDATA%/Orbiters/project-pictures` (`thumb_cache.rs`: a JPEG per item named `<id>.<sum>.jpg`, the sum being
FNV-1a over the decoded picture; at most 600 files, 120 days), read on a worker when the window starts, so a new window
(the window process ends when it is closed) shows them at once instead of asking the tray service for each. Every
picture is still asked for once a window and when the VRChat account or session changes: one whose sum is the one shown
changes nothing, a different one fades in over the one before (`State::set_thumb`, `thumb_before`). The cards come in
the first time a window shows them only; coming back to the page, they are there already. `projects-revisit
--sequence 60` shows the page left for Settings, entered again, then every picture asked for again with one changed.

World projects' scenes are read as avatar projects' are: a PipelineManager's `wrld_…` blueprint ID is the uploaded
world (`Project.worlds`), and My World's component (its `thumbnail` and `thumbnailCamera` fields) names the world's
thumbnail, a PNG or JPEG in the project read straight from disk. Without it, the world's VRChat thumbnail comes from
VRChat when the app is signed in to VRChat (private worlds too), else from Orbiters' Map explorer
(`GET /maps/worlds/<id>`, public worlds only), kept a day under `Orbiters/world-thumbnails` (and kept longer when
neither can answer).

## Git

A project that is a Git repository has a card at the panel's end: chips for its branch, how it stands against its
upstream (commits to push and to pull, or up to date) and the changes not committed yet (a pulsing amber dot), Open
on GitHub (GitLab, or the remote's host) when it has a remote, and its last six commits on a timeline: the author's
initial on their colour on the line (the latest ringed in green), the subject, who and when, and the hash in a pill
that copies it. A press opens a commit to its whole message, its full hash and its date (the row's height springs
open, the caret turns); the rows come in one after the other the first time. `orbiters_projects::git` reads it
(`git status --porcelain=v2 --branch`, `git log`, `git remote`); a remote's address becomes its page in a browser
(`git@host:owner/repo.git`, `ssh://…` and `https://user:token@host/…` give `https://host/owner/repo`, never
credentials; local paths none).

## Mixer

While the selected project does not have `orbiters.mixer`, its panel has a Mixer card between Avatars and Packages:
Add Mixer installs it from the Orbiters repository (added or turned back on first, as for My Avatar), and its info
button opens what Mixer adds in place, with the link to https://orbiters.cc/mixer. The card grows in once the
project's packages are known and folds away once Mixer is in. When the installed tools take only the Toolkit they came
with, Mixer (which needs a newer one) conflicts: the conflict dialog shows the plan with all of them, or, when an Update
all of that project waits, it runs first and Mixer goes in after it, once.

## One change at a time, and what waits

Package work goes one at a time (`pages/projects/waiting.rs`). **Add Mixer** and **Update all** (the panel's, the
gallery's, a card's Update) pressed while something else runs wait their turn: the button says so, a line says what it
waits for, and a second press takes it back. What waits starts when the page's work ended and no conflict dialog asks
something. Its plan is made then, never from what the page showed at the press; the updates shown are dropped as soon as a
package change ended, until they are checked again. What could not be done stays in a card (which package, why) with one
press to go on, through later work, until it is done or closed.

## Discovery

The cache is `%LOCALAPPDATA%/Orbiters/unity-projects.json` (what the scenes held, so that one that did not change is not
read again, is beside it in `unity-scenes.json`). Cached cards appear first; registered project metadata,
Unity Hub/Unity registry proposals and avatar results arrive progressively and are saved before the disk scan
finishes, so closing the window does not lose them. Background threads (`walk`: four for a disk without seeks, one for a
hard disk, every device beside the others) scan fixed local disks at most once per hour, or on Refresh. They skip
system/generated folders and reparse points, stop at project roots, and never change scenes or project files. What each
folder held is kept in `unity-folders.bin` with when the folder last changed: the next scan lists only those that changed
since (NTFS, ReFS, APFS and HFS+; Refresh lists every one). A device with no directory progress for 60 seconds is
interrupted and reported, retaining its discoveries; other devices continue and Refresh retries it.
Avatar and world projects' scenes are read (avatars for the first, worlds and My World's thumbnail for the second). Proposals sort by the newest Windows modification time
of the root, Assets, VPM manifest or ProjectVersion file.

Avatar inspection reads text `.unity` files and PipelineManager blueprint IDs, including prefab-instance overrides.
Scene results are invalidated by file length and modification timestamp, and by referenced prefab timestamps.
Hierarchy paths are hints; Toolkit resolves the blueprint ID. Complex nested-prefab inheritance beyond the inspected
prefab's direct PipelineManager components is not fully resolved. Binary scenes and avatars without uploaded IDs
are not offered. Local Toolkit PNGs take priority; missing images are requested in batches of up to 50 from the
signed-in Orbiters API and cached separately per server under `Orbiters/avatar-thumbnails`. Credentials are never
forwarded to image hosts, and the desktop never calls VRChat's API for this page.

## Creating and duplicating

Installed VCC built-in templates (`VRCTemplates`) and user templates (`Templates`) are offered. If VCC has never been installed, modern Avatar,
World and Base templates are available offline from the bundled MIT-licensed ALCOM assets; installing the SDK still
uses VPM's official repository. With VCC installed (its uninstall entry gives the folder), the template cards show the
covers VCC shows (`WebApp/Dist/template-covers`: VRChat's templates have their own, any other one VCC's Custom cover),
loaded on a worker and fading in; without VCC the cards keep their icon. Each newly created project gets its own product GUID. Creation copies the
template into a new folder, restores packages and registers it. A custom template without ProjectVersion asks for
the exact editor version. A copy (`templates::copy_keeping`) leaves out what Unity or the IDE make again at the
project's top (Library unless asked for, Temp, Logs, obj, `.vs`, the `.csproj` and `.sln` files), UserSettings, and Git
history and `node_modules` wherever they are; an asset folder named Library or Temp deeper in is copied. It shows file
progress and can be cancelled during copying. A copy that is stopped or fails removes what it made, by the identity of
each file and folder, and the error names the destination and why; what is not the copy's own in that folder stays and
is named. One that could not be removed (a file in use, a disk that went, a kill, a power cut) is on the page as an
**Incomplete copy** (`copies`, under "Copies to look at"): its folder can be opened or, after a confirmation, deleted. It
is recorded in `%LOCALAPPDATA%/Orbiters/project-copies` before anything is made and until the copy is on the list, and a
marker in its folder tells it wherever it is found. A copy needs the room its files take on that disk (its allocation unit counts)
and 1 GiB left free, asked of the very list it copies. Links that lead nowhere are left out and named. Existing
destination folders are never overwritten. A new project gets a product GUID of its own; a
template's `productName` becomes the project's name, a copy's when it was the copied project's folder name (the editor
keeps a project's PlayerPrefs under it), else it stays (`templates::retarget`). ALCOM's custom template descriptors
and unitypackage hooks are not interpreted; VCC-format user template folders are supported. A created or copied
project closes its dialog and opens in the panel once the scan lists it.

The panel's "…" menu has **Duplicate…** (`duplicate.rs`, `templates::duplicate`): the copy's name ("<name> copy" to
begin with; refused when not a valid folder name or when that folder exists), its location (the project's own folder
to begin with), Copy Library too (off: Unity imports everything again on the first opening; on: it opens at once, for
what Library takes, said with its size), about how much the copy takes against the room left on that disk (Duplicate
is refused when it does not fit), and a note that the copy's scenes keep their blueprint IDs, so uploads from it update
the same avatars and worlds unless the IDs are detached in the Pipeline Manager. The copy's progress shows in the
dialog with Stop copying; then its packages are restored, it is on the page's list and it opens
in the panel.

## Size on disk

The hero card's pills end with how much the project takes on disk, and what Library takes of it when there is room
(the file count and the whole sentence on hover); "Measuring…" with a spinner until the first answer. `size::measure`
walks the folder on a below-normal-priority worker (never through links or reparse points), one project at a time; the
answer is kept in `%LOCALAPPDATA%/Orbiters/project-sizes.json` with the project's stamp (the latest modification time
of its folder, Assets, Packages, ProjectSettings, Library and the VPM manifest). A project is looked up once per visit
of the page; it is walked again only when its stamp changed or its answer is a day old, the size known before showing
meanwhile. `size::free_space` gives the Duplicate dialog the room left on the destination's disk.

## Hidden projects

The "…" menu's **Hide this project** (Show this project once hidden) keeps the project's folder in
`%LOCALAPPDATA%/Orbiters/hidden-projects.json` (`hidden`, by `discovery::key`; each change is saved by itself on a
worker, one started earlier never landing over a later one). Hidden projects leave the cards and Found on this computer, the counts in the
header and the sections' pills, and the choice of the project the docked panel shows first. A chip at the right of
"Your projects", **Hidden · n**, shows them again, dimmed and marked Hidden (a found one says so in its line), until
pressed again. Hiding the project shown moves the panel on (a sheet slides away). VCC and ALCOM keep listing them;
nothing in the projects changes.

## Projects on the person's other computers

`pages/projects/elsewhere.rs` puts the rows of `devices::Status.projects` (docs/devices-sync.md, "Unity projects") on the page. It shows nothing without another computer, with "Unity projects" off in Settings, My devices, or while the account has no device sync.

- Each project is one card. A row whose project has a folder here (`local`) in this computer's scan becomes a mark on that project's card and a line in its panel. Any other row becomes a card after the person's own, one for each project id however many computers have it. A project held here in a folder the scan does not name is not offered again.
- A project here whose files are the same as another computer's (`matching`), and that the service does not know as the same project, gets the row too: "Keep the two the same" sends `Reconnect`.
- The lists and the cards' pictures are made on a worker when the rows, the scan or the computers' names change. Cards that arrive while the page is open go after those already there, and the page's scroll anchor keeps the first row in view in place. While "Found on this computer" is in view they go under it instead, in "On your other computers", until the next visit.
- `elsewhere/words.rs` is the one table of what each state says and offers: a title, a sentence, its actions, and the switch for a project that is here. A question between versions has one button for each version and "Keep both", each with a line saying what happens to the other version; none is the main one, and Enter does not choose. Several computers that ask about the same project are one question.
- "Not now" under a big change only puts the question off (`later`, in memory): nothing is sent, so nothing changes and following stays on. The line keeps the counts and "Make the change". It asks again after the app starts, or for the next change once this one is gone. The counts are said for Assets and ProjectSettings together first, then for Packages.
- A question open on the other computer (`restore_on`, a package conflict with `waiting_for`) says to answer it there. An ended choice (`choice_ended`), a file saved beside and a recovered version stay as a line with a close button (`Dismiss`).
- A project that several computers have shows the one it was asked from while that is tried, then one that is on, and one that stopped or failed after those. Anything `requested` for a project that is not here can be stopped.
- An open panel is not pushed down: a computer's line that arrives later than half a second after the opening waits for the next opening (the card says it meanwhile), and the line is as tall during an update as before it.
- `UseLocal`, `UseRemote`, `TakeCurrent` and `PublishRestored` are sent once: the service settles every computer of that project. `KeepBoth` is sent for each.
- `paused_by` says who turned it off: only that computer has the switch. `error_device` says where the file or package of an error is.
- Get it here is off while the size or the free space is unknown, or `free_bytes` is under `required_bytes`. While VRChat runs the service reads no space: it can be asked for and starts afterwards.
- A project whose packages another computer keeps up to date (`keepers`) says so in its line.
- When a copy arrives, its open panel becomes the project's ordinary panel.

The scenes are `projects-elsewhere*` and `devices-projects` (`screenshot/projects_elsewhere.rs`).

## Right-click menus

A right press on a project card or on a project found on the computer opens its menu (`menus.rs`, through
`orbiters_ui::popup::context_menu`): Open in Unity (Add to my projects for a found one), Open the folder, Copy the
folder's path, Duplicate…, Hide or Show this project and Remove from the list, the actions the panel's "…" menu shares.
A right press on an avatar's or a world's row in the panel: Open on VRChat, Copy its ID, Change the picture on VRChat…
(the signed-in VRChat account's own, as its thumbnail's hover), Add N4N0 and Install My Avatar only (an avatar of a
listed project) and Open in Blender for each linked .blend. Screenshots: `projects-card-menu`, `projects-avatar-menu`.

## Avatars and worlds on VRChat

Each avatar row has Open on VRChat (`https://vrchat.com/home/avatar/<avtr_id>`, `controller::open_url`) at its top
right. A world project (its SDK, or worlds and no avatars in its scenes) has a **Worlds** card in place of the Avatars
card (`world_card.rs`): each world with its picture (16:9, `art::avatar`), its name (VRChat's from its log when this
computer visited it, else the scene object's unless it is the SDK's `VRCWorld`, else the project's), its scene, what
this member already has on Orbiters' Map explorer (`ctl.maps()`, asked for once a visit: a 3D preview, how many
pictures, or Not on Orbiters yet; a shimmer until Orbiters answers) and Open on VRChat
(`https://vrchat.com/home/world/<wrld_id>`). Under it a well says that what is added shows on orbiters.cc's Maps page
and in the VRChat world Orbiters 3D pictures viewer (it reads the same server's `/maps/vrchat/*` routes), with:

- **Share my 3D capture** (a dropdown, Share a 3D capture, when several): the sessions of the library recorded in that
  world and reconstructed (`crate::worlds::load`, read once per visit and library change), through
  `ctl.upload_preview`; its splats become the world's 3D preview on Orbiters, in place of this member's earlier one.
  Without one the button says on hover how to make one.
- **VRChat pictures**: a multi-file dialog (PNG, JPEG, WebP) opening in the folder of the newest picture taken in that
  world, else VRChat's pictures folder (`visited::screenshot_dirs`); **From this computer**: the same, in Pictures.
  Both go through `ctl.upload_pictures`. Dialogs run on a worker.
- Signed out of Orbiters: Sign in to Orbiters to add (Finish in your browser while it waits).

The world's latest upload shows under them, from the snapshot's uploads as on the Visited worlds page: Sending to
Orbiters… (handed to the tray service, until it lists it), Preparing the 3D capture…, Sharing … · n % with a bar, then
how many pictures were added (and how many were there already), the 3D capture now the world's preview, or why not.

## Blender files

Avatars' and worlds' rows list the .blend files Orbiters' Blender tools linked them to, each with the tool, when it was
saved, its path on hover and **Open in Blender** (`blend.rs`, `orbiters_projects::blender`), which shows Blender's
logo (`icons::BLENDER`, `orbiters_ui::blender_logo`: the logo's SVG outlines in one colour, as Blender's logo guidelines
allow for linking to Blender), as each file's tile does. The links are read from
the project when it is opened and after each scan (small files only):

- Mixer: `Assets/Orbiters/Mixer/Link/<scene GUID>.asset` (`blendPath`, written by "Open scene in Blender") and the
  .blend files in `Assets/Orbiters/Mixer/Blender/<scene GUID>/blend~/`. The scene's GUID is matched with the `.meta` of
  the avatars' and worlds' scenes; a Mixer link goes to every avatar or world of its scene.
- MCB before 1.12.11 (it now goes through Mixer): `Library/MCB/BlenderSync/<session>/session.json`
  (`customBaseGlobalId`'s scene GUID, `blenderProjectAbsolutePath`, else `blenderProjectUnityPath`) and, for a .blend
  picked by hand, the session's `blender_heartbeat.json` (`blendFile`); and the .blend files MCB made,
  `Assets/MCB/blenderProjects/<avatar root>_<12 hex>[_n]/(blend~/)<avatar root>.blend`. A link that names an avatar
  root goes to the avatar of that name (MCB's folder-safe spelling too); one that does not, to the avatars of its scene.

Each .blend is listed once, newest first, only if it exists; `.blend1` backups are left out. Open in Blender looks for
Blender where .blend files open (`HKEY_CLASSES_ROOT\.blend`'s ProgID `shell\open\command`), Steam's (each library of
`libraryfolders.vdf`, `steamapps/common/Blender`) and `Program Files\Blender Foundation\Blender *`, each's version
being the newest version folder beside its program. It starts the newest that has Mixer's or MCB's add-on in Blender's
user settings (`%APPDATA%/Blender Foundation/Blender/<version>/scripts/addons` or `extensions/*`), else the newest,
else the associated one (the association alone can be an old Blender that would not open a newer file), with the
file and its folder as working directory; without any, the shell opens the file.

## Adding N4N0

Add My Avatar ensures the Orbiters repository and installs `orbiters.toolkit` and `orbiters.myavatar`. Every "Add
N4N0" control (the panel's buttons, Capture's N4N0 card, the avatar picker and its setup dialog) shows the N4N0 mark
(`icons::N4N0_MARK`), not N4N0's face. Add N4N0 also
writes the schema-1 request specified in `contracts/Docs/project-setup.md`, through `<uuid>.json.tmp` and rename.
Toolkit owns confirmation, gallery installation, scene saving and the SDK panel. The desktop checks UnityLockfile,
opens the project (or brings its Unity to the front, once), follows the request whether the setup dialog is open or not,
displays the result and then consumes it. An unanswered question is waited for with no end: after two minutes the dialog
also offers **Ask again**. Pressed again, earlier unanswered requests for the same item and avatar are taken back first.
While N4N0 is begun and not on the avatar, its row says so with **Continue**. A stop before Unity was asked says why, with
Try again; packages that have to change with My Avatar show the conflict dialog, and N4N0 goes on once they did.
After success it tells the person to upload from the SDK and return. Capture's ready message uses the worn avatar's
existing manifest and N4N0 `prop_sync` status.

N4N0's gallery ID is 30 on Development and 29 on Production
(`orbiters_core::account::N4N0_PRODUCTION_GALLERY_ASSET_ID`).

Gallery IDs belong to a server, and the request names its own. Unity's Orbiters tools have their own Production /
Development switch (`MCB_DevEnvironment` in Unity's EditorPrefs, one for all the person's projects), and Toolkit 0.5
compares the two only after the person accepted, then refuses. `orbiters_projects::unity_server` reads the switch before
anything is asked (the registry on Windows, `com.unity3d.UnityEditor5.x` on a Mac; elsewhere it is not known and nothing is
said) and recognises Toolkit's refusal. The dialog then says which server Unity is on, and **Connect Unity and continue**
writes the switch, reads it back and sends the request. A Unity that is
open never sees the change, on Windows or on a Mac (tried on 2022.3.22f1 with made-up keys; on Windows not even after a
domain reload), and on a Mac writes its own settings over it as it quits. So nothing is asked of an open Unity: this
project's is asked to close as its close button does (its own save question; it is never ended) and opened again, with the
request written once in between. On Windows the switch is turned at the press, so a Unity the person opens again by hand
counts too, and other projects' Unity may stay open; on a Mac the other projects' are closed first, by the person. When
Unity cannot be asked to close, the person closes it and the page goes on. Cancel, keeping Unity open at its save question,
removing the project or closing N4N0 ends it with nothing asked. Each turn is noted (`unity-server-turned.json`),
so a Unity started before it is known later as well, by its start time.

Toolkit 0.5.32 and later turns the switch in its own question ("Switch and add"). With that version installed and Unity open on
the project, the request goes straight to it on either system: nothing is closed, nothing turned from outside. The
Toolkits from 0.5.33 on write the version an editor has loaded at each load (`UserSettings/Orbiters/toolkit.json`); when that file is
the open Unity's own (its process, not one before it with the same number) it decides, not the version installed. Without it,
one that has an older Toolkit than is installed refuses in the old words, is remembered (by its process) and gets the
close-and-open way. A result with `"reason": "other-server"` is shown on its request with **Ask again**;
nothing is sent again by itself. In tests, harnesses and sandboxes the switch is a file of the run's own folders.

## Package updates

Each listed project can show **Update** as soon as its installed versions and the saved listings are read. A package
update opens Packages in the project panel. An avatar asset update keeps its Update & upload action. Multiple asset
updates open the panel so each can be reviewed. Cards and the panel share the same avatar offers.

The window reads the project's My Avatar ledger and the avatar's Toolkit build manifest. For N4N0 the newer record
wins. A build from another project cannot replace this project's record, even if they share an avatar ID. A ledger
name must match a single avatar in the project. Removing the asset in Unity clears its offer on the next local check.

`refresh_updates.rs` reads local versions as the project list arrives and every ten seconds. Discovery and scrolling
never wait for the requests. The last public offer for each asset is kept separately for each server. While the page
is open, the gallery and Orbiters package listings are checked every 15 seconds and on a listing notification.
**Check now** requests the gallery and every repository. Other repositories are refreshed on the first panel visit
and every half hour while a project is shown. A failed gallery request keeps the last answer for that asset.
The app checks the PC variant's package requirements together against the project's installed packages and enabled
repositories before offering an avatar update. A version missing from those feeds or blocked by an installed package
does not qualify.

After each look at the selected project's packages a worker checks its updates against the latest downloaded listings
(`orbiters_projects::updates::check`). Each installed package's newer versions are tried newest first with the resolver the version lists install
with (`add_package_request`, as `vpm::change` does): the project's Unity version, the other packages' dependency
ranges, releases only unless Pre-release versions is on (both answers are kept, the switch picks one). An update that
would also move a VRChat SDK package (`com.vrchat.*`) is not offered for another package; the SDK's own rows offer
theirs. The row's second line then says **Update to x.y.z** (its hover names what else it changes) or, for a newer
version needing other changes, **Update to x.y.z…** in amber, which opens the conflict dialog below. **Update all · n**
in the card's heading opens the plan above the rows (every package from → to, what is left out and why: the SDK,
updates that do not go together) and applies it at once. One row's update goes through `panel::package_action`, the version
lists' path. Update all goes through `updates::update_all`: the plan made again on the packages as they are, applied, and
looked at again until nothing is left, since an update may free another; a plan another change overtook is made again.
Packages that only go in together (tools that each take only the Toolkit they came with, so that none has an update alone)
are found with `coherent::solve_with` and join the plan, unless something would move back, be removed, or move the VRChat
SDK. "Kept up to date" does not do this: it stays within what each package takes by itself. A manifest still holding the old "3.2-3.8" range spelling (which `UnityProject::load` rewrites) is not
checked automatically.

### Kept up to date by themselves

**Keep up to date** (batch 1235, `orbiters_projects::keep`): one switch for every project on the "Your projects" row, one per
project at the head of its Packages card. The tray service looks every half hour, and at once when a switch is turned
(`controller::kept_projects`), on a process of its own (`--keep-projects`), so that the listings' memory goes back.

- Only projects in the list, there, and **closed in Unity**: looked at again right before anything changes
  (`vpm::change_while_closed`); one that is open waits for a later round.
- What Update all would install, less what a person decides (`updates::check_for_keeping`): a new major version, also one an
  update would bring along, the VRChat SDK, a pre-release, a package taken away, a package that is a git checkout.
- `Change::Plan`: every folder it changes is kept until the whole plan went through and put back when it does not. A failure is
  said with what stopped it in plain words (`keep_why::Why`: no connection, a site that does not answer or refuses, no space, a file
  in use, …; the error's own words when it is none of them, and always in the log) and when it is tried again: at the next round for
  what passes by itself, else after a day, or at once with another update. The same failure twice is notified once.
- What was done is said in the open window, else by a notification of the system, and stays under the project's switch.
- Files: `kept-projects.json` (the switches), `kept-projects-done.json` (each project's last round). Test:
  `kept_projects_are_updated_only_closed_never_to_a_major_version_and_a_failure_puts_everything_back`.

## Packages missing from the repositories

When a change fails with the resolver's "Following dependencies are not found: …", the panel's error banner becomes a
card naming those packages with **Add their repositories** (`missing_card.rs`, `orbiters_projects::missing`). It looks
them up in Orbiters' Known VPM catalog (`GET /avatar-assets/known-dependencies`, public; repositories named from
`GET /vpm/known`), then the person's repositories turned off on this computer, then the listings creators publish on
Orbiters (`GET /vpm/public`, each feed read, at most 40). A pinned version (`=1.1.5`) is found only in a repository
listing it; a Known VPM repository naming the package without that version (the catalog keeps 40 versions in its
supported range) is read itself first. The card then lists each repository to add (or turn back on) with the
packages and versions it brings, the packages listed only at other versions, and those no repository provides;
**Add n repositories and retry** adds them (`missing::add`) and runs the failed change again (the last change, else
Restore). The card goes once it succeeds; what still fails comes back in a new card.

## Conflicts

An install that conflicts (an installed package's range does not accept a version it installs) is refused as before,
with `coherent::Conflicted` carrying the plan that solves it (`orbiters_projects::coherent`): the asked versions, then
each package whose range broke moved to its newest version accepting what the plan installs (Gesture Manager,
Av3Manager and the like along with the SDK, the SDK's base brought by its avatars package), until nothing conflicts.
The **Update to coherent versions** dialog (`conflict.rs`) shows what conflicts (who accepts which range), every
change (from → to, added, removed) with why, and **Update n packages together**, which applies `vpm::Change::Plan`:
removals, then the exact versions, the manifest and its packages put back on any failure. A package with no fitting
version blocks the plan, named with the range it holds; **Remove it too** solves again without it when nothing else
needs it. A folder of the project's `Packages` that no repository installed (a package in development, a copy put
there by hand) counts with its own `package.json`: it is named, with its version and range, it is never removed
(`Blocker::embedded`, refused by `solve` too), and **Show its file** shows that `package.json`, where the range is
changed. Cancel changes nothing.

## A project open in Unity

`orbiters_projects::editor` reads the Unity editors open from their command lines (`-projectPath`; import workers and
batch mode excluded; an unreadable command line is matched by the window title while the project's lock file is
held), every second and a half on a worker while the page is shown. A project open in Unity has, in place of Open in
Unity (hero card, compact bar, right-click menus): **Show** (its window to the front, restored when minimised, or the
dialog it waits on), **Save & Exit** (`WM_CLOSE` to its main window, as its close button: Unity asks whether to save
modified scenes, that question brought to the front and the button saying Answer in Unity; a toast when it quit, or
when it stayed open after the question) and **Kill** (after Kill, losing unsaved changes: that editor and its own
import workers ended, other editors untouched, nothing in the project deleted). The Toolkit has no command channel
with the desktop, so saving is Unity's own question rather than a silent save.

## What Open in Unity came to, and the editor it needs

What a press of Open in Unity comes to is said beside the button (`pages/projects/opening.rs`): one card, under the panel's hero, under its
compact bar once scrolled, over the button in the preview's window, in the set-up dialog and on the Unity 6 sheet; a gallery card's menu opens
the panel, where the card is. The button itself turns meanwhile. Nothing of it goes to the page's banner, which can be off screen (the owner's
first try on a Mac, 2026-11-25: the notice was between two cards far down, and the press looked like nothing).

**On a Mac, a missing editor is installed from there** (`orbiters_projects::unity_install`), as Home sets VRChat's engine up. The version is
the project's own; its changeset the project's, else the release list's (`unity6-data.json`), else Unity's release data: no constant of its
own. In order: the room on each disk, asked before anything comes and again before the editor (`unity6::budget`, Unity's published sizes);
Unity Hub when it is missing, from Unity's downloads (size, SHA-512 and Unity's signature checked, resumed where it was cut), into
`/Applications`, else `~/Applications`, with no password; the editor for Apple silicon with Windows Build Support (Mono), by the Hub's own
command line; then the editor is looked for and must be that version, that build and for Apple silicon.

- Unity Hub 4 (looked at: 4.0.2) **no longer runs** `-- --headless`: its bundle has Unity's command line, `Contents/Resources/unity`, whose
  `install ... --format ndjson` says its progress and goes on from a partial download. A Hub 3 is still asked headless. What neither can do (a
  folder macOS wants a password for) is done in Unity Hub itself, opened on `unityhub://<version>/<changeset>`, and the flow goes on once the
  editor is there.
- It survives the app: the command runs in a group of its own, its words in `<data>/unity-install/install.log`, its process and when it began in
  `install.json`. The next window follows it, or offers to go on. Cancel is a Ctrl+C: what was downloaded stays.
- What only the person can do is one step with one button: signing in and the free Personal licence, in Unity Hub (never accepted for them:
  no `--accept-eula`, no `license activate`). It is waited for (Unity's licence files, else its command line), with **Open the project anyway** for
  a licence this cannot see.
- Windows keeps what it had, in the same card: Unity Hub on that very editor.

Tests: `unity_install/tests.rs` (a made-up Hub and downloads), `opening.rs`; screenshots `projects-opening-*`.

## On a Mac: Rosetta

Some Apple silicon editors ship an Intel-only Unity Package Manager, including Unity 2022.3.22f1.
Before starting Unity, Orbiters reads the editor and server Mach-O headers. Only an Intel-only program
requires a check with `/usr/bin/arch -x86_64 /usr/bin/true`. If it fails, **Install Rosetta** on the
project card or panel runs Apple’s installer, checks again and resumes the requested opening. Guided
Unity installation waits for the same explicit press, including after Orbiters restarts. A failure leaves the project in place with the error and a retry.

After a package manager launch error and 90 seconds of silence, the panel offers the editor’s log.
A slow start alone never triggers this warning.
This warning is limited to a process Orbiters started and never closes Unity. A shared `Editor.log`
must name the project and belong to the only editor running. Screenshot scene `projects-opening-rosetta`.

## Verification

Set `CARGO_TARGET_DIR=C:/Users/Enzo/.orbiters-target` and `CARGO_INCREMENTAL=0` for every build. Focused checks:

```powershell
cargo test -p orbiters-projects
cargo check -p orbiters-desktop
cargo run -p orbiters-projects --example discover
orbiters-desktop --screenshot <folder> --sessions <empty folder> --only projects-gallery
```

Other deterministic offscreen states: `projects-detail`, `projects-packages`, `projects-repos`, `projects-new`,
`projects-avatars`, `projects-choice`, `projects-setup`, `projects-ready`, `projects-mixer` (its info open),
`projects-mixer-open-mid`, `projects-mixer-fold-mid`, `projects-mixer-adding`, `projects-commits` (the Git card),
`projects-commits-open` (a commit opened), `projects-commits-mid` (its rows coming in), `projects-commits-narrow`
(with `--width 1040`), `projects-world` (a world project with its thumbnail and its Worlds card before Orbiters
answered), the panel's additions in `screenshot/projects_panel.rs`: `projects-size` and `-size-measuring`,
`-avatars-links` (Open on VRChat and Blender files), `-worlds` (what Orbiters has, three captures, a Blender file),
`-worlds-new`, `-worlds-sharing`, `-worlds-done`, `-worlds-failed`, `-worlds-signed-out`, `-worlds-capture-menu`
(the captures' list open), `-duplicate`, `-duplicate-taken`, `-duplicate-library`, `-duplicate-copying`, `-hidden`,
`-hidden-shown`, `-hidden-press` (the chip pressed), `-header-blur` (the cards under the header's blur), `-updates`,
`-updates-plan`, `-missing`, `-missing-looking`, `-missing-found`, `-missing-adding`, `-missing-done`, `-conflict`,
`-conflict-blocked`, `-unity-open`, `-unity-kill`, `-unity-closing`, `-unity-killing`, `-unity-bar` and `-unity-menu`
(`package_fixtures.rs`; `--only a,b,c` renders several in one run); the
Worlds card shows whole with `--height 1300`. `projects-repos-crossfade` (repository
icons fading in), `projects-repos-live` (review only: the repositories' real icons, cache then network), `projects-new-novcc` and
`projects-repos-novcc` (a computer without VCC), `projects-new-loading` (covers fading in) and `projects-new-covers`
(VCC's real covers when it is installed). Package icons in screenshots are stand-ins (pictures, light and dark marks,
ReFit without one); `projects-crossfade` shows them fading in. `projects-icons-live` (review only, not deterministic)
gives the stand-in packages their real listings and websites and looks their icons up as the page does: the disk
cache, then the network. These stand-ins never scan or mutate real
projects, make HTTP requests or send setup requests. Unit fixtures cover version parsing, VRChat manifests, registry
binary paths, scene/prefab avatars, skip rules, copying, setup JSON/results and a temporary VCC registration store.

The loopback repository integration test exercises real ZIP downloads, dependency installation, upgrade, downgrade,
missing-package restore, conflict refusal, repository headers/visibility/removal and creation/duplicate resolution,
entirely in disposable folders. `tests/package_updates.rs` does the same for updates (releases and pre-releases,
dependency ranges, the SDK held back, Update all applied), missing packages' repositories found, added and resolved
again, and the N4N0 sample avatar's SDK conflict (com.vrchat.avatars/base 3.7.5 with Gesture Manager, Av3Manager and
Fuck OSC Config pinning it) solved into one plan, blocked until removed, and rolled back on failure. Manual acceptance still requires public-repository downloads, VCC/ALCOM cross-app
synchronization, Toolkit confirmation and a VRChat SDK upload. Those writes must use disposable projects.

## On a Mac

The page is the same; what it reads and runs is the Mac's (`crates/orbiters-projects/src/mac.rs`, `tests/mac_stand_ins.rs`):

- **Projects:** Unity Hub's `~/Library/Application Support/UnityHub` (`projects-v1.json`, `projectDir.json`), Unity's recent
  projects, Spotlight, and a quiet walk of `/Users` that skips hidden folders, app bundles and every `Library`. So that it
  asks for no permission, the automatic scan leaves Desktop, Documents, Downloads, Movies, Music, Pictures and other disks to
  Spotlight; Refresh walks them too.
- **Editors:** `/Applications/Unity/Hub/Editor/<version>/Unity.app` (and its `-arm64`, `-x86_64` folders), Hub's
  `editors-v2.json` and `secondaryInstallPath.json`, VCC's settings. Unity starts through `open -n -a ... --args -projectPath`,
  so that macOS asks Unity, not this app, for what Unity needs. Its log is `~/Library/Logs/Unity/Editor.log`.
- **Which editors run:** by process name and `-projectPath`, else their working folder, and a lock on `Temp/UnityLockfile`.
- **Library repair:** the same copy, verify and rollback, through a symbolic link. APFS volumes sharing a container count as
  one disk, since moving between them frees nothing. Sizes come from `st_blocks`, hard links and clones counted once.
- **Blender:** `/Applications`, `~/Applications`, Steam, versioned apps, Launch Services and Spotlight.
- **Files shared with Unity's tools** (`Avatars`, `Mixer/inbox`, `World captures`) are in `~/.local/share/Orbiters`, where
  Unity's Mono has `LocalApplicationData` on a Mac; the app's own data is in `~/Library/Application Support/Orbiters`.
