# Releasing Orbiters - N4N0

A release is a version bump, built on this computer (not on GitHub's runners), published on orbiters.cc and as a
release of [Orbiters-cc/Orbiters-N4N0](https://github.com/Orbiters-cc/Orbiters-N4N0/releases) with the setup attached:

```sh
cargo xtask bump 0.2.0          # the release's version: .cargo/config.toml (a stable one also Cargo.toml and Cargo.lock)
git commit -am "Orbiters - N4N0 0.2.0" && git push
cargo xtask release             # --unsigned until code signing is set up (GitHub only)
```

`release` first names the commit it releases, and everything after is about that commit, wherever `HEAD` is by then. It
refuses a checkout that differs from it in any file, before anything is done (there is no `--allow-dirty`); a commit
that is not on `origin/main`; a tag of the version that is on another commit, here or at origin; and a version that is
not after the released one. A feed or an origin that cannot be asked is a refusal too. It then builds and signs
everything (`dist`), tags the commit `desktop-v0.2.0` and pushes the tag, uploads the files (`publish`), and makes that
tag's GitHub release with `OrbitersSetup-0.2.0.exe` (`github`, through the signed-in `gh`). Nothing is signed when a
file of the checkout was written while it was being built. A checkout other people or sessions edit is no place to
release from: use a clean worktree (`git worktree add --detach <folder> origin/main`, then `git submodule update --init`
there), on no branch, which is enough once origin has the commit. `release --dev` pushes the commit to its branch before
the build, so that its version is claimed in seconds. Every version bump gets
its GitHub release. With `--unsigned`, before Azure Artifact Signing is set up (below), the setup carries no
signature and goes on GitHub only: SmartScreen warns about it, and installed apps update only to signed releases.

Installed apps look for a new version 45 seconds after they start and every 4 hours after that, or when the person
clicks **Look now** in Settings, About. They download the setup in the background and check its size and SHA-256
against the signed release. Then Settings and the sidebar offer **Restart to update**. If a recording, a
reconstruction, a call or an upload is running, the restart waits for it to end, unless the person chooses
**Restart now**. A downloaded update that was never installed is installed the next time the app starts. The update
replaces the files in place, then starts the app again: no old versions are kept beside it.

## Channels: nightly and stable

Both channels are production's: the same server, data folders, identity and release key. Only the version and the
channel differ (CHANNELS.md of batch 1203 has the design).

| | Nightly | Stable |
|---|---|---|
| Version | `X.Y.Z-nightly.N` (numbering went on from the old `-dev.N`) | `X.Y.Z` |
| Built with | the fast profile (`Profile::Dev`) | the full release profile |
| Release file | `<feed>/nightly.json` | `<feed>/stable.json`, and `OrbitersSetup.exe` (the website's download) |
| An install on it reads | `nightly.json` and `stable.json`, takes the newest | `stable.json` only, and never a pre-release |
| Put out with | `cargo xtask bump --nightly`, commit, `cargo xtask release --nightly` | `cargo xtask promote <nightly>`, then the steps it prints |

```sh
cargo xtask bump --nightly                       # 0.3.13-nightly.69
git add .cargo/config.toml && git commit -m "Orbiters - N4N0 0.3.13-nightly.69" && git push
cargo xtask release --nightly --notes notes.md   # --reuse-dist, --unsigned as for --dev
```

`release --nightly` first checks that production's server runs the server repository's `main` (over the same ssh as
`publish`). A desktop on main may call anything the server's main has. `--server-behind` publishes anyway, for when every
route the build needs that production lacks reads a 404 as "not available yet".

Once a version is out, served back and on GitHub, `release` and `publish` take the older ones off production's server
(the owner, 2026-12-30). For each platform and each channel, the version out and the one before it stay. So do the
nightly *Nightly offered to users* holds installs on, every version `channels.json` names, and a version newer than the
feed's (being published). An older one goes only when each of its files is on its GitHub release with the same size and
SHA-256; its address then redirects there. The server's own `scripts/deploy/keep-desktop-releases.py` does it, over the
same ssh as `publish`; without `--apply` it only says what would go. `OrbitersSetup.exe`, `models`, `studio` and the feeds'
release files are never touched. When something cannot be read, nothing goes, the release still succeeds, and the next one
tries again. An older version's signed `<channel>.json` goes with it: `channels --back-to` can name the version before
the one out, and for an older one its files must be put back on the server first.
The development feed already keeps its own last 8 versions (`publish --dev`).

**Which nightly installs are offered.** The website's Admin → N4N0, *Nightly offered to users*, decides: with *Offer every
new nightly automatically* on (the default), each nightly `release` publishes is offered at once; off, installs stay on
the version chosen there while newer nightlies are published and listed, not offered. orbiters.cc's backend answers
`<feed>/nightly.json` (Caddy hands it that one path) with the chosen version's own kept release file,
`<feed>/<version>/nightly.json`, byte for byte as it was signed: the server holds no key and signs nothing. A chosen
version whose folder is gone gives the newest again, and the admin section says so. `release` and `publish` write what
they always wrote and read back `nightly.json?newest=1`, the newest whatever is chosen, and say when installs are held on
another version. An install already on a newer nightly than the one offered stays where it is. Settings › About, *Get
every nightly* (shown on the nightly channel), makes an install read `?newest=1` too: pre-release testing, every nightly
as it comes out. The development environment's backend does the same with its own feed.

**Which channel an install follows.** First the person's choice in Settings, Updates; then the choice made in the setup
(`--channel nightly|stable` for silent installs). An install that chose neither follows `default_channel` of the signed
`<feed>/channels.json`, or `orbiters_update::channels::DEFAULT_CHANNEL` (nightly) while that file does not exist.

**`cargo xtask channels`** reads and writes that policy, signed with the release key:

- with no option, prints what it says;
- `--default stable|nightly` changes the channel of installs that chose none. No build is needed: each install sees it
  at its next look, within 30 minutes;
- `--withdraw <version>` is the kill switch. No install takes that version any more, and installs running it are offered
  the newest good build as an update ("taken back because of a problem"). Add `--back-to <good version> --channel
  <name>` to also put the good build's archived release file (`<feed>/<version>/<channel>.json`, signed when it was
  made) back as the channel's release;
- `--restore <version>` undoes a withdrawal;
- `--to <folder>` works on a folder instead of the server, for a dry run.

**Going back a version** (Stable picked while on a newer nightly, or a rollback) is refused when the older build reads
an older data format (`Release::data_format`, `orbiters_update::channels::DATA_FORMAT`). Bump that constant in the
build that first writes something older builds would misread. An allowed one keeps `settings.json.before-<version>`.

**A stable release is a nightly built again**, from its very commit with only the version changed: the version is
compiled into the programs, and stable takes the full profile. `release` accepts that commit off main because its
parent is a nightly's tagged commit on origin/main and it changes only `.cargo/config.toml`, `Cargo.toml` and
`Cargo.lock`.

`publish --to <folder>` writes the feed files as the server holds them and reads them back with the key: the dry run of
a release. `release --dev` still puts a build on the development environment's feed on this computer (127.0.0.1:4100,
for installs switched to the development environment in Settings); it has the same channel files.

## On a Mac

The same commands, run on a Mac, make and publish the Mac's release:

```sh
cargo xtask bump --dev              # or a version
git commit -am "Orbiters - N4N0 0.3.4-dev.32" && git push
cargo xtask release --dev
```

`dist` writes in `target/dist/<version>/`: `Orbiters - N4N0.app`, `Orbiters-N4N0-<version>-macos-arm64.dmg` (the
application and a link to Applications in a window with the app's look, made from the template of `tools/dmg`; what people download), `Orbiters-N4N0-<version>-macos-arm64.zip` (what installed
apps update with) and, when this computer has the release key, the signed `<channel>.json` that names the zip. `github`
attaches the disk image and the zip to the version's release, beside Windows' setup if it is already there (it does not
replace it), and Windows' `github` does the same the other way around.

Mac releases are in the feed's `macos/` folder (`<feed>/macos/<channel>.json`, the files under
`macos/<version>/`): an app only ever hears of its own platform's. They need nothing more from the server: Caddy already
serves `docker-data/downloads` as files. `xtask publish` uploads them with SSH as Windows' are.

**Signing.** `dist` signs with the best identity the keychain has, or `macos_identity` in the settings (`-`: ad hoc):

| Identity | What people see |
|---|---|
| Developer ID Application, notarized (`macos_notary_profile`, from `xcrun notarytool store-credentials`) | The app opens normally, anywhere. **Needs Apple's Developer Program; the only one to give the public.** |
| Apple Development | Gatekeeper blocks it where it was downloaded by hand, until allowed in System Settings › Privacy & Security › Open Anyway. Permissions and the keychain survive updates, since the signature's identity stays. |
| Ad hoc | The same, and macOS asks for the microphone and the local network again after each update. The key of the saved sign-ins is then a file beside the settings, not a keychain item (`orbiters_core::dpapi`): the keychain would ask for the login password at every update. |

The keychain asks for the signing key at each file unless told **Always Allow** once. `dist` first signs a small file to see
whether it gets an answer within a minute; without one, nobody being at the screen, it signs ad hoc and says so, rather than
wait (unless `macos_identity` names an identity: then it stops with an error). `cargo xtask dist` and `cargo xtask github`
again later replace the release's files with properly signed ones.

Notarizing waits 3 minutes for Apple's answer on the application, then on the image. Without one in time (a new
account's first submissions can stay "In Progress" for hours), the release goes on unstapled and the image is left with
the notary: macOS asks Apple for the ticket when the image is opened, so the same file opens normally once Apple has
passed it (`xcrun notarytool history --keychain-profile <profile>`).

**The release key** is the same as Windows' (installed apps trust `update-key.pub`), so a Mac makes a signed release only
once it holds a copy (`~/.orbiters-release/update-signing-key`). Without it, `dist` says so and makes no release file:
`release --dev` then puts the files on GitHub only, and installed Macs do not hear of it.

**The update itself.** The app downloads the zip in the background and checks its size and SHA-256 against the signed
release. Restart to update starts the program again (`--apply-update`, `mac_update.rs`), from inside the application it
replaces, since macOS kills a copy of a hardened program elsewhere: it waits for the app to quit, unpacks the zip beside it, checks its bundle identifier and code signature, swaps the
applications with two renames (the old one goes back if the second fails) and opens the app again.

## Debug symbols

A debug database (`.pdb`) built in a shared target directory keeps names of code the build no longer has, or never had (the target
directory is shared with builds of the add-on). Never publish one from there: symbols come from a clean target directory of their own
(`CARGO_TARGET_DIR` to an empty folder), and the very file to be published is searched for the other side's names first. Releases
publish none.

`dist` keeps, on the computer that builds, where each function of what it built is: the linker's own list (`/MAP`), which has the private
functions the debug database leaves out. The five programs', the setup's and the SteamVR driver's lie compressed in
`~/.orbiters-release/symbols/<version>/<commit>`, each checked to be of that very program. The 20 newest nightly versions and the 8 newest
stable ones stay. Nothing uploads them. A crash report's address, `orbiters-desktop.exe+0x77214C1`, is read with

```
cargo xtask symbolize 0.3.18-nightly.8 desktop 0x77214C1
```

which says the function, and how far into it. Not the line: line tables change the programs, and make them longer to build. Functions of the
same code are one in a program, and one of their names is said. The build read is the one the version's tag names (`--commit <sha>` for another
that is kept). A Mac's `dist` keeps its five programs' in the same place, on that Mac (`-map`), each checked against the program's own
sections; its reports say `orbiters-desktop+0x…`, without `.exe`, and are read there with the same command. A build whose list could not be kept says so (`WARNING`) and is released all the same.

## Nothing of the computer that builds

A compiler writes a source's path into the program for its panics and assertions, and a dependency's source is in the home of whoever
builds: every program held that person's user name. `dist` has rustc and Visual C++ name those folders otherwise (`/cargo`, `/target`,
`/build`; `xtask/src/private.rs`), and stops when a file it packs still names the home, cargo's folder, the target or the checkout, in
text of one byte a letter or of two. A path compiled in with `env!("CARGO_MANIFEST_DIR")` or `env!("OUT_DIR")` outside a test is what it
stops for next.

The Mac's `dist` does the same with clang's `-ffile-prefix-map` and reads every file of the application, **not tried on a Mac yet**
(2026-12-25: type-checked, and its refusal tested, from Windows). Its first build with the flags compiles every dependency once more. If
it stops for a library's own path or rpath, that is what is left to do (`install_name_tool`).

CMake, which a few dependencies are built with, is taken from `~/.local/tools/cmake-<version>…/bin` when the PATH has none.

Those flags are part of what cargo names a compiled dependency by, so a target folder that was built without them compiles every
dependency once more, and builds that are not releases do not take them. `cargo xtask dist --build-only` compiles what `dist` compiles,
in the same folders and with the same flags, checks it, and makes no setup: after a change of the flags or of the dependencies, it has
the next release find them compiled.

## What each command does

| Command | What it does |
|---|---|
| `cargo xtask keygen` | Creates the release key, once. The private half goes to `~/.orbiters-release/update-signing-key`, the public half to `crates/orbiters-update/update-key.pub`, which is committed and built into every app. |
| `cargo xtask bump <version>` | Sets `ORBITERS_VERSION` in `.cargo/config.toml`: every program and the release carry this version (`orbiters-version` says how the libraries get it). A stable version also sets `[workspace.package] version` and updates Cargo.lock; a development one (`--dev`) changes the config alone, so only the programs recompile, and `dist` refuses a stable version whose crates say another. |
| `cargo xtask dist` | Writes `target/dist/<version>/` (details below). `--unsigned` makes a test build, and `--programs <folder>` packs programs already built there instead of building them. Neither gets a release file, so `publish` cannot put them out. `--dev` compiles as `release --dev` does (below), and is refused for a version that is not a development one (`0.3.6-dev.2`): a stable version's setup is only ever made with the full profile. |
| `cargo xtask publish` | Uploads `target/dist/<version>/` to the server and makes it the channel's release (`--force` publishes a version that is not newer than the current one). Use it again after an upload that was cut. It refuses a release file that names no commit (built by `dist` with changes nobody committed), and fails when the site does not serve the version back (that version with that setup). Each file goes up under a temporary name of its own; right before the channel's release file is renamed into place, the release file there now is read again: an older version is never put over a newer one (two publishes overlapping), nor another build over a version's own setup. `--dev`: the development feed, which keeps the last 8 versions and the nightly installs are held on (Admin → N4N0 of the development server; when that cannot be read, nothing is taken out), each version taken out with its archived release files (GitHub keeps them all). |
| `cargo xtask release` | Names and checks the commit, then `dist`, the tag, `publish` and `github`. `--notes <file>` adds release notes (Markdown, English, shown in the app's Settings, its "What's new" window and on GitHub; `<name>.es.md`, `<name>.fr.md`, `<name>.ja.md`, `<name>.pt-BR.md` beside the file are their translations: they travel in the same signed text after `<!-- lang: fr -->` lines, the app shows the person's language, else English, and GitHub gets the English alone). `--unsigned`: no Authenticode signatures. `--dev --reuse-dist`: puts out the setup that `dist --dev --unsigned --notes <file>` already made of this very commit (built while the gate's tests ran, before anyone knew it would go out), when its signed release file names exactly this commit (not `<commit>+changes`: nothing in the checkout changed during that build) and these notes; anything else, and it is built again, except a setup there of another commit: then nothing is built or released (HEAD is not the commit that was built and tested). `--expect-commit <sha>`: refuses unless HEAD is that commit. What it puts out is checked again right before the first upload and before GitHub (that commit, that setup's SHA-256). A failure once the feed has changed says that the build is out, and the command that finishes the rest (`RESUME: …`), never a release again. |
| `cargo xtask check-dist` | Checks `target/dist/<version>/` as an installed app checks an update (the release file's signature, the setup's size and SHA-256), then unpacks the setup's payload with the setup's own code, every file against its index, into a temporary folder of its own, removed afterwards (`--keep <folder>` unpacks it into that folder, new or empty, and keeps it; a folder that holds anything is refused, never emptied). Nothing is installed and no registry or install folder is touched: the way to try a dry run's setup. |
| `cargo xtask preflight --nightly \| --dev` | What a release of that kind checks before anything changes, alone: the speech models' copies where its installs read them (production's for a Mac's GitHub-only development build), the channel files read with the release key, and for nightly production's server on the server's main. The release scripts run it before their merge and version bump. |
| `cargo xtask github` | Makes the GitHub release of `desktop-v<version>` (the tag pushed already) with `target/dist/<version>/`'s setup, or replaces the setup of one that exists. On Windows, the note that the setup is not code-signed is said from the setup itself (no Authenticode signature in it). |

All of them take `--channel <name>`: `nightly` for a nightly version (`--dev`, `--nightly`), `stable` otherwise. A
channel takes only its own kind of version. `promote <nightly>` and `channels` are described in *Channels* above.

### `dist` in detail

1. Builds the five programs in release (`target/release`, like any other release build). A development build
   (`release --dev`, or `dist --dev`) replaces two settings of the release profile on cargo's command line, `lto` off
   and more codegen units (256 for our crates, which change at every release, 16 for the dependencies): the same
   optimisation level, several times faster to build, a little larger and at most a few percent slower. With
   `CARGO_INCREMENTAL=1` our crates build about 15 % faster again, for about 9 GB of cache in the target. Stable
   releases keep the full profile (thin LTO, one codegen unit). `Profile` in
   `xtask/src/main.rs` says why this is not a named profile in `Cargo.toml`.
2. Builds the setup program once, with the C runtime linked in (`+crt-static`, in its own target folder) and Control Flow
   Guard. As built, it is the uninstaller kept in the install folder, so it must start on any Windows.
3. Gathers the programs, the face detector (`crates/orbiters-reconstruct/assets/faces-v1-int8.onnx`), `onnxruntime.dll`, `onnxruntime_providers_shared.dll`, `sherpa-onnx-c-api.dll`, Visual
   C++'s `vcruntime140.dll` and `vcruntime140_1.dll`, the licences and the uninstaller. These runtimes ship beside the
   programs (app-local, as Microsoft allows); both come from the same redistributable folder. When `ORBITERS_VCRUNTIME`
   selects a runtime, its folder must also contain `vcruntime140_1.dll`. Each `.exe` and `.dll` is then checked:
   it may load only DLLs that come with Windows or ship beside it. If anything else is needed, `dist` stops. Each of
   ours (the programs, the driver, the uninstaller, then the setup) must also carry its version resource: publisher
   "Orbiters", product "Orbiters - N4N0", a description, the copyright, its own file name and this release's version
   (`crates/build_resources.rs`, which every crate's `build.rs` embeds with an `asInvoker` manifest for programs).
4. Signs our programs (Azure Artifact Signing), then packs everything into a zstd-compressed tar whose index lists
   each file's size and SHA-256. Level 19, on up to eight of zstd's workers (orbiters-update's `payload-mt`, which only
   xtask asks for): the same single frame and checksum the setup always read, in about 30 s instead of 150 s.
5. Appends that payload after the setup program, then its length and the mark `N4N0PAY1`, as Windows installers carry
   theirs (`crates/orbiters-setup/src/overlay.rs` reads it back, before a certificate table when signed), checks it
   needs only Windows' DLLs, and signs it: `OrbitersSetup-<version>.exe`. Until batch 1203 the payload was compiled
   into the program's read-only data, a 94 MB near-random `.rdata` that antivirus models score as a packed program
   (`night-1119/batch-1203/ANTIVIRUS.md`).
6. Writes `<channel>.json`, the release (version, date, commit, notes, the setup's size and SHA-256), signed with the
   release key. `dist` checks that the key matches the one in `update-key.pub` first, because apps would refuse a
   release signed with any other key.

Each part ends with a `[time] <part> <s> s, <s> s in all` line: what a slow release's log is read for.

## First-time set-up

### The release key

```sh
cargo xtask keygen
```

Commit `crates/orbiters-update/update-key.pub`. Keep a copy of `~/.orbiters-release/update-signing-key` offline,
for example in a password manager:

- If it is lost, installed apps never accept another update. The only way out is a new key and every user
  reinstalling by hand.
- If it leaks, anyone who can also serve files from orbiters.cc can push code to every installed app.

The server itself holds no key. Without the private key, a compromised server cannot make an app install anything.

### Code signing (Azure Artifact Signing, formerly Trusted Signing)

Without an Authenticode signature, Windows' SmartScreen warns about the setup ("Windows protected your PC").

1. In the Azure portal, create an **Artifact Signing** account, complete the identity validation, and create a
   **Public Trust** certificate profile.
2. Give your Azure user the account's **Certificate Profile Signer** role (listed as Artifact Signing or Trusted
   Signing Certificate Profile Signer, depending on the portal's naming).
3. Install the Windows SDK (for `signtool.exe`), the Azure CLI, and the signtool plug-in: the
   `Microsoft.ArtifactSigning.Client` NuGet package. Its `bin/x64/Azure.CodeSigning.Dlib.dll` is what `dist` needs.
4. Write the account file, for example `~/.orbiters-release/signing.json`:
   ```json
   { "Endpoint": "https://<region>.codesigning.azure.net", "CodeSigningAccountName": "<account>", "CertificateProfileName": "<profile>" }
   ```
5. Sign in with `az login` before each release. The plug-in uses the Azure CLI's sign-in.

### Settings

`~/.orbiters-release/config.json`. Every field is optional, and each environment variable overrides its field:

```json
{
  "signing_dlib": "C:/tools/artifact-signing/bin/x64/Azure.CodeSigning.Dlib.dll",
  "signing_metadata": "C:/Users/<you>/.orbiters-release/signing.json",
  "setup_target_dir": "C:/Users/<you>/.orbiters-target"
}
```

| Field | Variable | Default |
|---|---|---|
| `update_key` | `ORBITERS_UPDATE_KEY` | `~/.orbiters-release/update-signing-key` |
| `signing_dlib` | `ORBITERS_SIGNING_DLIB` | none (no signing) |
| `signing_metadata` | `ORBITERS_SIGNING_METADATA` | none (no signing) |
| `signtool` | `ORBITERS_SIGNTOOL` | the newest x64 signtool of the Windows SDK |
| `timestamp_url` | `ORBITERS_TIMESTAMP_URL` | `http://timestamp.acs.microsoft.com` |
| `vcruntime` | `ORBITERS_VCRUNTIME` | Visual Studio's redistributable `vcruntime140.dll`, else System32's |
| `host` | `ORBITERS_RELEASE_HOST` | `blackorbit@orbiters` (the server over Tailscale SSH) |
| `remote_dir` | `ORBITERS_RELEASE_DIR` | `/home/blackorbit/Orbiters/server/docker-data/downloads/desktop` |
| `setup_target_dir` | `ORBITERS_SETUP_TARGET_DIR` | the target folder (the static setup needs about 1.1 GB of its own) |
| `dev_dir` | `ORBITERS_DEV_DOWNLOADS` | the development feed: `server/docker-data/downloads/desktop` beside the main checkout, whichever worktree releases |
| `macos_identity` | `ORBITERS_MACOS_IDENTITY` | the best identity the keychain has (`-`: ad hoc) |
| `macos_notary_profile` | `ORBITERS_MACOS_NOTARY_PROFILE` | none: Developer ID builds are not notarized |

### The server

The server repository serves `docker-data/downloads` at `https://orbiters.cc/downloads/` (`Caddyfile.prod`, mounted
in `docker-compose.yml`). `scripts/deploy/prepare-runtime-state.sh` creates `docker-data/downloads/desktop` as the
deploy user. Create it yourself if the deploy has not run since, because a folder Docker creates for a missing mount
belongs to root and the upload could not write there. Recreate the Caddy container once so it picks up the new
mount: `docker compose -f docker-compose.yml -f docker-compose.prod.yml up -d --no-deps caddy cloudflared`.

| Address | What it is | Cache |
|---|---|---|
| `/downloads/desktop/stable.json`, `nightly.json` | The signed releases that installed apps read, one per channel (`nightly.json` from the backend: the newest, or the version Admin → N4N0 holds installs on; `?newest=1` the newest) | `no-cache` |
| `/downloads/desktop/channels.json` | The signed channel policy (default channel, withdrawn versions), for every platform | `no-cache` |
| `/downloads/desktop/<version>/<channel>.json` | The release file of each version kept here, for `channels --back-to` | |
| `/downloads/desktop/<version>/OrbitersSetup-<version>.exe` | Each version's setup: here for the version out and the one before it, a redirect to its GitHub release for an older one | a year, immutable (a redirect: never kept) |
| `/downloads/desktop/OrbitersSetup.exe` | The latest stable setup | 5 minutes |
| `/download/desktop` | The link to give people: redirects to the latest setup | |

`publish` uploads each file under a temporary name and renames it once it is complete. The release file goes last,
so no app hears of a version before its setup is in place. Uploads go over SSH, not through Cloudflare, which caps
request bodies at 100 MB.

## The setup

`OrbitersSetup-<version>.exe` holds the whole app (about 30 MB) and works offline. It installs for the person who
runs it, in `%LOCALAPPDATA%\Programs\Orbiters - N4N0` (or a folder they choose), without administrator rights. It
adds the app to Windows' installed apps (Settings, Apps) with its icon, version and size, a Start menu shortcut,
optionally a desktop shortcut, a start with Windows in the tray (`--hidden`), and a start with SteamVR: the app's
SteamVR manifest (`orbiters-n4n0.vrmanifest` in its settings folder, key `cc.orbiters.n4n0`) registered among SteamVR's
startup overlay apps while SteamVR runs; when it does not, the app's settings keep the choice and the app tells
SteamVR the next time it runs. Both can be changed later in the app's Settings, Start.

- **Over an existing install:** it updates the install where it is, keeping its options.
- **While the app runs:** it asks the app to quit, as the app's own Quit does. The app finishes saving a recording
  first. After 20 seconds the setup offers to close it, warning that unsaved work is lost.
- **How files are replaced:** the payload is unpacked and checked inside the install folder first, then each file is
  moved into place, the app's own program last. If a move fails, the files already moved are put back and the error is
  shown. A journal (`.setup-journal`) says beforehand what is about to move: after a power cut or a kill, the version
  that was there is put back at the next sign-in (`--recover`, through `RunOnce`) or by the next setup. Once the new
  version's record is written the install is done: a shortcut Windows would not take is said, and is no failure.
- **Uninstalling** (`crates/orbiters-setup/src/uninstall.rs`, batch 1203): Windows' installed apps run
  `orbiters-setup.exe --uninstall` from the install folder (Settings, About, "Uninstall…" in the app does too, after offering
  to sign out of VRChat and leave My devices, which only the running app can do). It copies itself to the temporary folder,
  shows its window (the app keeps running until the person confirms there) and then:
  - **always removes** the program files its install record lists, the installed-apps entry, the Start menu and desktop
    shortcuts, the start with Windows, the setup's `RunOnce` retries, the notifications' `AppUserModelId` key, SteamVR's
    start of the app and its manifest, the tracking smoothing driver, SteamVR's own sections for the app in
    `steamvr.vrsettings` (only while SteamVR is closed), the VRChat bridge's entries the app added to Claude Code and Codex
    (the app's own `--uninstall-cleanup`, asked only of an app whose record says it has it), downloaded updates and the app's
    leftovers in the temporary folder; what the FPS booster changed is put back first;
  - **removes what the person ticks**, each with its size: settings and sign-ins, caches (a Unity cache a project's
    `Library` links to is kept and named), downloaded speech models, and, off by default and only after a second yes, their
    captures and pictures (the sessions and raw captures folders of the settings, `Documents\Orbiters`' and
    `Pictures\Orbiters`' folders of N4N0's, never Documents, a drive or the home folder themselves);
  - **never touches** VRChat's files, Unity projects, the Orbiters Unity tools' shared files (`Avatars`, `Mixer`, the account
    they share), other tools' settings beyond its own entries, or anything reached through a link; Windows Firewall rules
    Windows made for the app need administrator rights and are only named.
  It waits for SteamVR and VRChat to close (the person may go on), shows what was removed and kept and where, and leaves a
  log, `%TEMP%\Orbiters-N4N0-uninstall-<time>.log`. Exit codes: 0 done, 1 failed or not installed, 2 cancelled, 3 done
  with something left. Running it again, or after a run that was cut, finishes what is left. The install record's `made`
  lists what each install and update made outside the folder; a record from before is handled by the same inventory.
  On a Mac the app is dragged to the Trash; Settings, About, "Remove its data…" removes its login item, its folders (a
  Unity cache a project may lead to stays) and its entries in Claude Code and Codex once it has quit (`--remove-data-after`).

| Arguments | What they do |
|---|---|
| (none) | The install window |
| `--silent [--dir <folder>]` | Installs with the default choices, no window |
| `--update --dir <folder> [--relaunch] [--hidden]` | What the app runs to update itself |
| `--uninstall [--silent \| /quiet] [--from-app]` | Uninstalls: the window, or without one the safe defaults (settings, sign-ins and captures kept) |
| `--screenshots <folder>` | Renders every page offscreen, for review |

If the setup's window cannot open (no usable graphics), the same steps run with Windows' message boxes instead.
