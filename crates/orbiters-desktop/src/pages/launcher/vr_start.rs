//! Home's row under the Play buttons (batch 1216, items 20 to 22): "Headset", one round button per headset SteamVR used
//! here (the favourite ringed; pressed again, SteamVR decides), a thin bar, then "Tools", one round button per program that
//! can start with VRChat, with that program's own icon (on: full; off: dimmed), a right press for its options and "+" to
//! add one. What it acts on and the rules: [`orbiters_core::vr_start`] and the service's [`crate::vr_start`]. Settings
//! shows the same choices as a list ([`settings_list`]).

use super::tool_uninstall;
use crate::pages::{Cx, Job};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Ui};
use orbiters_core::locks::*;
use orbiters_core::tool_origin::{self, Origin};
use orbiters_core::vr_start::{self as core, HeadsetSeen, Known, Maker, OwnTool, SteamVrApp, VrStartSettings};
use orbiters_core::vrchat_launch::VR_HERE;
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A round button's size, the room between two, and the row's height.
const DOT: f32 = 28.0;
const GAP: f32 = 6.0;
pub const ROW_H: f32 = 30.0;
/// Between the Play buttons and the row, and between the row's two lines when it wraps.
pub const ROW_TOP: f32 = 12.0;
const LINE_GAP: f32 = 8.0;
/// How often SteamVR's files are read again while the row shows.
const READ_EVERY: Duration = Duration::from_secs(15);

const META_LOGO: &str = "\u{ED02}";
const STEAM_LOGO: &str = "\u{EAD4}";

/// What SteamVR's files say (read on a thread of its own, never in a frame).
#[derive(Clone, Debug, Default)]
pub struct Read {
    pub known: Vec<Known>,
    pub apps: Vec<SteamVrApp>,
    /// VRCFaceTracking in a Steam library that SteamVR does not list.
    pub face: Option<OwnTool>,
    /// `steamvr.forcedDriver`, when set.
    pub forced: Option<String>,
    pub steam: Option<PathBuf>,
    /// SteamVR's list of applications was read: one ticked here and not in `apps` is gone from it.
    pub listed: bool,
    /// The programs of N4N0's own tools looked for, and those of them (and of `apps`) not on this computer.
    pub looked: Vec<PathBuf>,
    pub missing: Vec<PathBuf>,
    /// Where each program came from, by [`Tool::key`], and Steam's library folders.
    pub origins: Vec<(String, Origin)>,
    pub libraries: Vec<PathBuf>,
}

impl Read {
    pub fn origin(&self, key: &str) -> Origin {
        self.origins.iter().find(|(k, _)| k == key).map_or(Origin::Unknown, |(_, o)| o.clone())
    }
}

/// The next look at SteamVR's files is due now.
pub(super) fn read_again() {
    if let Some((at, _, _)) = READ.locked().as_mut() {
        if let Some(old) = Instant::now().checked_sub(READ_EVERY * 2) {
            *at = old;
        }
    }
}

/// The last read, when, and for which of N4N0's own records; a read under way.
static READ: Mutex<Option<(Instant, Arc<Read>, Vec<HeadsetSeen>)>> = Mutex::new(None);
// SteamVR can acknowledge a click well before our next file scan. Keep the chosen value
// through the acknowledgement and any scan that was already in flight.
static CHOICES: Mutex<Vec<core::Switch>> = Mutex::new(Vec::new());

fn finish_scan(apps: &mut [SteamVrApp], choices: &mut Vec<core::Switch>, pending: &[core::Switch], running: bool) {
    choices.retain(|choice| {
        let Some(app) = apps.iter_mut().find(|app| app.key.eq_ignore_ascii_case(&choice.key)) else { return false };
        if !pending.contains(choice) && (!running || app.autolaunch == choice.on) {
            return false;
        }
        app.autolaunch = choice.on;
        true
    });
}

static READING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A screenshot's made-up files.
static FIXTURE: Mutex<Option<Arc<Read>>> = Mutex::new(None);

/// A screenshot's SteamVR (no file of the computer is read then).
pub fn set_fixture(read: Option<Read>) {
    *FIXTURE.locked() = read.map(Arc::new);
}

fn gather(seen: &[HeadsetSeen], own: Vec<PathBuf>) -> Read {
    let gone = |p: &PathBuf| !crate::vr_start::is_there(p);
    let mut missing: Vec<PathBuf> = own.iter().filter(|p| gone(p)).cloned().collect();
    let files = crate::vr_start::files();
    let steam = files.as_ref().and_then(|f| f.steam().map(Path::to_path_buf)).or_else(|| orbiters_core::vrchat_start::steam_exe().and_then(|p| p.parent().map(Path::to_path_buf)));
    let libraries = steam.as_deref().map(tool_origin::steam_libraries).unwrap_or_default();
    let programs = tool_origin::installed_programs();
    let ours = crate::controller::video_cacher::destination();
    let from = |path: Option<&Path>, app: Option<u32>| tool_origin::origin(path, &ours, app, &libraries, &programs);
    let mut origins: Vec<(String, Origin)> = own.iter().map(|p| (core::tool_id(p), from(Some(p), None))).collect();
    let Some(files) = files else { return Read { looked: own, missing, origins, libraries, ..Read::default() } };
    let known = core::known_headsets(&files.sources(seen));
    let appconfig = std::fs::read_to_string(files.config.join("appconfig.json")).unwrap_or_default();
    let switches = files.vrappconfig();
    let apps = core::steamvr_apps(&appconfig, |p| std::fs::read_to_string(p).ok(), |key| core::autolaunch_in(&switches, key));
    let lists_face = apps.iter().any(|a| a.key.eq_ignore_ascii_case("benaclejames.vrcft"));
    let face = crate::vr_start::face_tracking(&files, lists_face, &[]);
    let forced = std::fs::read_to_string(files.settings())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v["steamvr"]["forcedDriver"].as_str().map(str::to_owned))
        .filter(|f| !f.is_empty());
    origins.extend(apps.iter().map(|a| (a.key.clone(), from(a.binary.as_deref(), a.steam_app))));
    origins.extend(face.iter().map(|f| (f.id.clone(), from(Some(&f.path), None))));
    missing.extend(apps.iter().filter_map(|a| a.binary.clone()).filter(gone));
    Read { known, listed: !apps.is_empty(), apps, face, forced, steam: files.steam().map(Path::to_path_buf), looked: own, missing, origins, libraries }
}

/// SteamVR's files as last read; read again on a thread when old or when N4N0's own record changed.
pub fn read(ctx: &egui::Context, cx: &Cx) -> Arc<Read> {
    let vr = &cx.snap.settings.vr_start;
    let seen = &vr.headsets;
    if let Some(fixture) = FIXTURE.locked().clone() {
        return fixture;
    }
    let cache = READ.locked().clone();
    let stale = cache.as_ref().is_none_or(|(at, r, s)| at.elapsed() > READ_EVERY || s.as_slice() != seen || vr.tools.iter().any(|t| !r.looked.contains(&t.path)));
    if stale && !READING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        let seen = seen.to_vec();
        let own = vr.tools.iter().map(|t| t.path.clone()).collect();
        let pending = vr.steamvr_pending.clone();
        let running = cx.snap.steamvr.running;
        let before = CHOICES.locked().clone();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name("vr-start-read".into()).spawn(move || {
            let mut read = gather(&seen, own);
            let mut choices = CHOICES.locked();
            let mut protect = pending;
            protect.extend(choices.iter().filter(|s| !before.contains(s)).cloned());
            finish_scan(&mut read.apps, &mut choices, &protect, running);
            *READ.locked() = Some((Instant::now(), Arc::new(read), seen));
            drop(choices);
            READING.store(false, std::sync::atomic::Ordering::Release);
            ctx.request_repaint();
        });
        if started.is_err() {
            READING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    cache.map(|c| c.1).unwrap_or_default()
}

// ------------------------------------------------------------------------------------------------------------- the tools

/// A program of the Tools row.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// SteamVR's application key, or N4N0's tool id.
    pub key: String,
    pub name: String,
    /// Its icon: a program's, or a picture.
    pub icon: Option<PathBuf>,
    pub on: bool,
    /// One of SteamVR's startup applications (its switch is SteamVR's).
    pub steamvr: bool,
    /// SteamVR's, with a program of its own N4N0 can start with Desktop play.
    pub binary: bool,
    pub vr: bool,
    pub desktop: bool,
    pub close: bool,
    /// One of N4N0's own (in the settings: it can be removed).
    pub own: bool,
    /// Not on this computer now: its tick stays, and it starts again once it is back.
    pub missing: bool,
    /// Its switch was found off in SteamVR and put back on: said in Settings until the person answers.
    pub restored: bool,
    /// Its program's file, when it has one.
    pub program: Option<PathBuf>,
}

/// The Tools row's programs: SteamVR's startup applications (a switch waiting shown as chosen) and N4N0's own, with
/// VRCFaceTracking when found and not listed yet. A toggle must never move a neighbour under the pointer.
pub fn tools(read: &Read, vr: &VrStartSettings) -> Vec<Tool> {
    let steamvr = |app: &SteamVrApp, missing: bool| {
        // The person's own choice; SteamVR's switch only for a tool never chosen here.
        let on = core::chosen_on(vr, &app.key).unwrap_or(app.autolaunch);
        let icon = app.binary.clone().or_else(|| read.steam.as_deref().zip(app.steam_app).and_then(|(steam, n)| core::steam_icon(steam, n)));
        let desktop = vr.desktop_too.iter().any(|k| k.eq_ignore_ascii_case(&app.key));
        Tool { key: app.key.clone(), name: app.name.clone(), icon, on: on || desktop, steamvr: true, binary: app.binary.is_some(), vr: on, desktop, close: false, own: false, missing, restored: on && !missing && vr.restored.iter().any(|k| k.eq_ignore_ascii_case(&app.key)), program: app.binary.clone() }
    };
    let gone = |p: &PathBuf| read.missing.contains(p);
    let mut out: Vec<Tool> = read.apps.iter().map(|app| steamvr(app, app.binary.as_ref().is_some_and(gone))).collect();
    // Ticked, and SteamVR lists it no more: still here, last of SteamVR's, so that its tick is seen and can be taken off.
    out.extend(vr.chosen.iter().filter(|c| !read.apps.iter().any(|a| a.key.eq_ignore_ascii_case(&c.key))).map(|c| steamvr(&c.as_app(), read.listed)).filter(|t| t.on));
    let steamvrs = out.len();
    // Keep picked programs accessible for right-click options even on a crowded row.
    // Reverse presentation only, never the configured launch order. Keep the detected
    // face tracker in the same slot when first enabled.
    let face = read.face.iter().filter(|f| !vr.tools.iter().any(|t| t.id == f.id));
    let detected = |t: &OwnTool| read.face.as_ref().is_some_and(|f| f.id == t.id);
    let own = vr.tools.iter().rev().filter(|t| !detected(t));
    let tracker = vr.tools.iter().filter(|t| detected(t)).chain(face);
    for t in own.chain(tracker) {
        let own = vr.tools.iter().any(|o| o.id == t.id);
        out.push(Tool { key: t.id.clone(), name: t.name.clone(), icon: Some(t.path.clone()), on: !t.off && (t.vr || t.desktop), steamvr: false, binary: true, vr: t.starts_with(false), desktop: t.starts_with(true), close: t.close_with_vrchat, own, missing: gone(&t.path), restored: false, program: Some(t.path.clone()) });
    }
    out.rotate_left(steamvrs);
    out
}

/// What a change of the Tools row sends: a settings patch.
fn patch(cx: &Cx, vr: serde_json::Value) {
    cx.ctl.patch_settings(serde_json::json!({ "vr_start": vr }));
}

fn switch(vr: &VrStartSettings, key: &str, on: bool) -> Vec<core::Switch> {
    let mut choices = CHOICES.locked();
    *choices = core::with_switch(&choices, key, on);
    if let Some((_, read, _)) = READ.locked().as_mut() {
        if let Some(app) = Arc::make_mut(read).apps.iter_mut().find(|a| a.key.eq_ignore_ascii_case(key)) {
            app.autolaunch = on;
        }
    }
    core::with_switch(&vr.steamvr_pending, key, on)
}

/// N4N0's own record with the SteamVR application `key` ticked for VR or not.
fn chosen(read: &Read, vr: &VrStartSettings, key: &str, on: bool) -> Vec<core::Chosen> {
    let app = read.apps.iter().find(|a| a.key.eq_ignore_ascii_case(key)).cloned();
    let app = app.or_else(|| vr.chosen.iter().find(|c| c.key.eq_ignore_ascii_case(key)).map(core::Chosen::as_app));
    app.map_or_else(|| vr.chosen.clone(), |app| core::choose(&vr.chosen, &app, on))
}

/// The program turned on or off: SteamVR's own switch for its applications; N4N0's own on and off.
pub fn toggle(cx: &Cx, read: &Read, tool: &Tool) {
    let vr = &cx.snap.settings.vr_start;
    if tool.steamvr {
        let mut send = serde_json::json!({ "steamvr_pending": switch(vr, &tool.key, !tool.on), "chosen": chosen(read, vr, &tool.key, !tool.on), "restored": core::without(&vr.restored, &tool.key) });
        // Off: off with Desktop play too.
        if tool.on && tool.desktop {
            send["desktop_too"] = serde_json::json!(vr.desktop_too.iter().filter(|k| !k.eq_ignore_ascii_case(&tool.key)).collect::<Vec<_>>());
        }
        return patch(cx, send);
    }
    let mut list = vr.tools.clone();
    match list.iter_mut().find(|t| t.id == tool.key) {
        Some(t) => {
            t.off = tool.on;
            if !t.off && !t.vr && !t.desktop {
                (t.vr, t.desktop) = (true, true);
            }
        }
        None => list.extend(read.face.iter().filter(|f| f.id == tool.key).map(|f| OwnTool { off: false, ..f.clone() })),
    }
    patch(cx, serde_json::json!({ "tools": list }));
}

/// One of the options of a right press on a program.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Option_ {
    Vr,
    Desktop,
    Close,
    Remove,
}

fn options_of(tool: &Tool) -> Vec<Option_> {
    // One Play on a Mac: the button's own press is its on and off.
    let mut out = Vec::new();
    if VR_HERE {
        out.push(Option_::Vr);
        if tool.binary {
            out.push(Option_::Desktop);
        }
    }
    if !tool.steamvr {
        out.push(Option_::Close);
    }
    if tool.own {
        out.push(Option_::Remove);
    }
    out
}

fn on_off(on: bool) -> &'static str {
    if on { tr("On") } else { tr("Off") }
}

fn option_item<'a>(tool: &Tool, o: &Option_) -> Item<'a> {
    let tick = |on: bool| if on { theme::accent() } else { theme::fg_3() };
    match o {
        Option_::Vr => Item::new(if tool.steamvr { tr("With Play in VR (SteamVR starts it)") } else { tr("With Play in VR") }).detail(on_off(tool.vr)).dot(tick(tool.vr)),
        Option_::Desktop => Item::new(tr("With Play in Desktop")).detail(on_off(tool.desktop)).dot(tick(tool.desktop)),
        Option_::Close => Item::new(tr("Close it when VRChat ends")).detail(on_off(tool.close)).dot(tick(tool.close)),
        Option_::Remove => Item::new(tr("Remove from the list")).icon(icons::TRASH).danger(),
    }
}

fn change_option(t: &mut OwnTool, option: Option_) {
    match option {
        Option_::Vr | Option_::Desktop => {
            // A paused tool remembers its modes for the main button. Selecting one mode explicitly
            // starts from the two Off values the menu shows.
            let (vr, desktop) = (t.starts_with(false), t.starts_with(true));
            (t.vr, t.desktop) = if option == Option_::Vr { (!vr, desktop) } else { (vr, !desktop) };
            t.off = !t.vr && !t.desktop;
        }
        Option_::Close => t.close_with_vrchat = !t.close_with_vrchat,
        Option_::Remove => unreachable!(),
    }
}

fn apply_option(cx: &Cx, read: &Read, tool: &Tool, o: Option_) {
    let vr = &cx.snap.settings.vr_start;
    if tool.steamvr {
        match o {
            Option_::Vr => patch(cx, serde_json::json!({ "steamvr_pending": switch(vr, &tool.key, !tool.vr), "chosen": chosen(read, vr, &tool.key, !tool.vr), "restored": core::without(&vr.restored, &tool.key) })),
            Option_::Desktop => {
                let mut list: Vec<String> = vr.desktop_too.iter().filter(|k| !k.eq_ignore_ascii_case(&tool.key)).cloned().collect();
                if !tool.desktop {
                    list.push(tool.key.clone());
                }
                patch(cx, serde_json::json!({ "desktop_too": list, "chosen": chosen(read, vr, &tool.key, tool.vr) }));
            }
            _ => {}
        }
        return;
    }
    let mut list = vr.tools.clone();
    if !list.iter().any(|t| t.id == tool.key) {
        if let Some(face) = read.face.clone().filter(|f| f.id == tool.key) {
            list.push(face);
        }
    }
    if o == Option_::Remove {
        list.retain(|t| t.id != tool.key);
    } else if let Some(t) = list.iter_mut().find(|t| t.id == tool.key) {
        change_option(t, o);
    }
    patch(cx, serde_json::json!({ "tools": list }));
}

/// "+": a program or a shortcut to it (an app on a Mac), chosen in the system's own picker (on a thread: the picker waits for the person).
static PICKING: Mutex<Option<Job<Option<PathBuf>>>> = Mutex::new(None);

fn pick(ctx: &egui::Context) {
    let mut picking = PICKING.locked();
    if picking.as_mut().is_some_and(|j| j.running()) {
        return;
    }
    *picking = Some(Job::spawn(ctx, || {
        let picker = rfd::FileDialog::new().set_title(tr("Choose a program to start with VRChat"));
        if cfg!(target_os = "macos") {
            picker.set_directory("/Applications").add_filter(tr("Apps"), &["app"]).pick_file()
        } else {
            picker.add_filter(tr("Programs and shortcuts"), &["exe", "lnk"]).pick_file()
        }
    }));
}

/// Why the last program picked was not taken, and since when (shown a while: a toast on Home, a line in Settings).
static PICK_ERROR: Mutex<Option<(Instant, &'static str)>> = Mutex::new(None);

/// A program picked with "+" since the last frame, added to N4N0's own (once). Returns why it was not, the frame it was
/// picked.
pub fn picked(cx: &Cx) -> Option<&'static str> {
    let path = {
        let mut picking = PICKING.locked();
        let job = picking.as_mut()?;
        let found = job.poll().map(Option::take)?;
        *picking = None;
        found
    };
    let tool = crate::vr_start::tool_from(&path?);
    let Some(tool) = tool else {
        let why = if cfg!(target_os = "macos") { tr("That is not an app: choose one from your Applications folder.") } else { tr("That is not a program: choose an .exe file or a shortcut to one.") };
        *PICK_ERROR.locked() = Some((Instant::now(), why));
        return Some(why);
    };
    *PICK_ERROR.locked() = None;
    let mut list = cx.snap.settings.vr_start.tools.clone();
    if !list.iter().any(|t| t.id == tool.id) {
        list.push(tool);
        patch(cx, serde_json::json!({ "tools": list }));
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------- icons

/// Textures of programs' icons and pictures, by path (none: it could not be read).
static TEXTURES: Mutex<Option<HashMap<PathBuf, Option<egui::TextureHandle>>>> = Mutex::new(None);

/// Whether cached program/icon textures are held in the global VR start cache.
pub(in crate::pages) fn has_textures() -> bool {
    TEXTURES.locked().as_ref().is_some_and(|m| m.values().any(Option::is_some))
}

/// Drops all cached VR start icon/picture textures so they do not leak forever in VRAM.
pub(in crate::pages) fn clear_textures() -> bool {
    let mut guard = TEXTURES.locked();
    let had = guard.as_ref().is_some_and(|m| !m.is_empty());
    *guard = None;
    had
}

fn texture(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let mut all = TEXTURES.locked();
    let all = all.get_or_insert_with(HashMap::new);
    if let Some(found) = all.get(path) {
        return found.clone();
    }
    let program = if cfg!(target_os = "macos") { "app" } else { "exe" };
    let image = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(program)) { program_icon(path) } else { picture(path) };
    let handle = image.map(|image| ctx.load_texture(format!("vr-start-icon:{}", path.display()), image, egui::TextureOptions::LINEAR));
    all.insert(path.to_path_buf(), handle.clone());
    handle
}

fn picture(path: &Path) -> Option<egui::ColorImage> {
    let image = image::open(path).ok()?.thumbnail(64, 64).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()))
}

/// A program's own icon, as Windows shows it (48 px).
#[cfg(windows)]
fn program_icon(path: &Path) -> Option<egui::ColorImage> {
    use windows::core::HSTRING;
    use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ};
    use windows::Win32::UI::Shell::SHDefExtractIconW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
    const SIZE: u32 = 48;
    // SAFETY: an icon of the file, its bitmaps read into a buffer of their size, everything made here given back.
    unsafe {
        let mut icon = HICON::default();
        SHDefExtractIconW(&HSTRING::from(path.as_os_str()), 0, 0, Some(&mut icon), None, SIZE).ok().ok()?;
        let mut info = ICONINFO::default();
        let got = GetIconInfo(icon, &mut info);
        let _ = DestroyIcon(icon);
        got.ok()?;
        let free = |info: &ICONINFO| {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        };
        let mut bitmap = BITMAP::default();
        if info.hbmColor.is_invalid() || GetObjectW(HGDIOBJ(info.hbmColor.0), std::mem::size_of::<BITMAP>() as i32, Some(std::ptr::addr_of_mut!(bitmap).cast())) == 0 {
            free(&info);
            return None;
        }
        let (w, h) = (bitmap.bmWidth.max(1) as usize, bitmap.bmHeight.unsigned_abs().max(1) as usize);
        let mut header = BITMAPINFO::default();
        header.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bgra = vec![0u8; w * h * 4];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, info.hbmColor, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        free(&info);
        if lines == 0 {
            return None;
        }
        // An icon without alpha (old ones) is opaque where it is drawn.
        let has_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
        let rgba: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], if has_alpha { p[3] } else { 255 }]).collect();
        Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
    }
}

/// An app's own icon, as the Finder shows it.
#[cfg(target_os = "macos")]
fn program_icon(path: &Path) -> Option<egui::ColorImage> {
    crate::vr_start::mac::icon(path)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn program_icon(_path: &Path) -> Option<egui::ColorImage> {
    None
}

// ------------------------------------------------------------------------------------------------------------ headsets

fn maker_tint(maker: Maker) -> Color32 {
    match maker {
        Maker::Meta => Color32::from_rgb(0x1E, 0x8C, 0xFF),
        Maker::Valve => Color32::from_rgb(0xF0, 0x55, 0x5A),
        Maker::Htc => Color32::from_rgb(0x2B, 0xC0, 0xC8),
        Maker::Pico => Color32::from_rgb(0x6E, 0x8B, 0xFF),
        Maker::Bigscreen => Color32::from_rgb(0xA0, 0x7B, 0xFF),
        Maker::Varjo => theme::fg(),
        Maker::Other => theme::fg_2(),
    }
}

/// A headset's mark in its round button: its maker's logo where the icon font has it, else its maker's initials.
fn maker_mark(p: &egui::Painter, c: Pos2, maker: Maker, color: Color32) {
    let letters = match maker {
        Maker::Meta => return widgets::icon(p, c, META_LOGO, 17.0, color),
        Maker::Valve => return widgets::icon(p, c, STEAM_LOGO, 16.0, color),
        Maker::Other => return widgets::icon(p, c, icons::VIRTUAL_REALITY, 16.0, color),
        Maker::Htc => "HTC",
        Maker::Pico => "P",
        Maker::Bigscreen => "B",
        Maker::Varjo => "V",
    };
    let size = if letters.len() > 1 { 8.5 } else { 12.0 };
    widgets::text(p, c, Align2::CENTER_CENTER, &Txt::new(letters, size).weight(weight::BOLD).color(color));
}

/// "today", "yesterday", or the date.
fn when(last_used: i64) -> String {
    if last_used <= 0 {
        return tr("some time ago").to_string();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let days = (now - last_used).max(0) / 86400;
    match days {
        0 => tr("today").to_string(),
        1 => tr("yesterday").to_string(),
        n => orbiters_i18n::tr!("{n} days ago", n = n),
    }
}

/// The favourite's name, for Play in VR's second line: `None` while SteamVR decides.
pub fn favourite_name(read: &Read, vr: &VrStartSettings) -> Option<String> {
    let favourite = vr.favourite.as_deref()?;
    Some(read.known.iter().find(|k| k.driver == favourite).map_or_else(|| core::model_name("", "", Maker::of("", "", favourite)), |k| k.model.clone()))
}

/// Play in VR's second line with a favourite headset: "As blackorbit · Meta Quest Pro", or "On Meta Quest Pro".
pub fn play_line(whose: Option<&str>, headset: Option<&str>) -> Option<String> {
    match (whose, headset) {
        (Some(w), Some(h)) => Some(format!("{w} · {h}")),
        (None, Some(h)) => Some(orbiters_i18n::tr!("On {headset}", headset = h)),
        (w, None) => w.map(str::to_owned),
    }
}

// ------------------------------------------------------------------------------------------------------------- the row

/// Whether the Headset part shows: two or more headsets to choose from, or a favourite set.
fn headsets_shown(read: &Read, vr: &VrStartSettings) -> bool {
    read.known.len() >= 2 || vr.favourite.is_some()
}

/// The row's parts as laid out at a width: each part's width, whether Tools goes on a line of its own, and how many tools
/// fit before a "more" button.
struct Layout {
    headset_caption: f32,
    tools_caption: f32,
    headsets: usize,
    wrap: bool,
    shown_tools: usize,
    more: bool,
}

fn layout(ui: &Ui, read: &Read, vr: &VrStartSettings, tools: usize, width: f32, fix: f32, show_quit: bool) -> Option<Layout> {
    if !crate::vr_start::HERE {
        return None;
    }
    let headsets = if VR_HERE && headsets_shown(read, vr) { read.known.len().max(usize::from(vr.favourite.is_some())) } else { 0 };
    let caption = |t: &str| widgets::text_size(ui, &Txt::new(t, 12.5).weight(weight::MEDIUM)).x + 10.0;
    let headset_caption = caption(tr("Headset"));
    let tools_caption = caption(tr("Tools"));
    let dots = |n: usize| n as f32 * (DOT + GAP);
    let head_w = if headsets > 0 { headset_caption + dots(headsets) } else { 0.0 };
    let bar = if headsets > 0 { 20.0 } else { 0.0 };
    // The tools, "+" after them, and the Close all button when any tracked app is running.
    let tools_w = |n: usize| tools_caption + fix + dots(n + 1 + usize::from(show_quit)) + GAP;
    let wrap = headsets > 0 && head_w + bar + tools_w(tools.min(1)) > width;
    let room = if wrap || headsets == 0 { width } else { width - head_w - bar };
    let mut shown = tools;
    let mut more = false;
    while shown > 0 && tools_w(shown + usize::from(more)) > room {
        more = true;
        shown -= 1;
    }
    Some(Layout { headset_caption, tools_caption, headsets, wrap, shown_tools: shown, more })
}

/// The row's height at this width (with the room above it), 0 when it does not show.
pub fn height(ui: &Ui, cx: &Cx, width: f32) -> f32 {
    let vr = &cx.snap.settings.vr_start;
    let read = read(ui.ctx(), cx);
    let tools = tools(&read, vr);
    match layout(ui, &read, vr, tools.len(), width, fix_width(ui, cx), quit_visible(cx.snap)) {
        Some(l) if l.wrap => ROW_TOP + ROW_H * 2.0 + LINE_GAP,
        Some(_) => ROW_TOP + ROW_H,
        None => 0.0,
    }
}

/// "Fix video players" (batch 1218 O1, live progress in batch 1219 item 4): one press downloads, installs, starts
/// VRCVideoCacher, and enables it by default to start with VRChat. Shows live Downloading % -> Installing -> Starting -> Ready.
struct FixChip {
    label: String,
    icon: &'static str,
    tone: Option<Color32>,
    enabled: bool,
    fraction: Option<f32>,
    /// A cross at its end stops it.
    stops: bool,
}

const STOP_W: f32 = 18.0;

fn fix_chip(cx: &Cx) -> Option<FixChip> {
    use crate::parts::video_cacher::Status;
    let status = cx.snap.video_cacher;
    if !status.shown() {
        return None;
    }
    let (icon, tone, enabled) = match status {
        Status::Downloading { .. } => (icons::DOWNLOAD_SIMPLE, Some(theme::accent()), false),
        Status::Installing | Status::InSteam => (icons::DOWNLOAD_SIMPLE, Some(theme::accent()), false),
        Status::Starting => (icons::PLAY, Some(theme::accent()), false),
        Status::Ready => (icons::CHECK_CIRCLE, Some(theme::OK), false),
        Status::Failed(_) => (icons::WARNING_CIRCLE, Some(theme::WARN), true),
        _ => (icons::FILM_STRIP, Some(theme::accent()), true),
    };
    Some(FixChip { label: status.short_label(), icon, tone, enabled, fraction: status.fraction(), stops: status.can_stop() })
}

fn fix_width(ui: &Ui, cx: &Cx) -> f32 {
    fix_chip(cx).map_or(0.0, |c| {
        let w = if c.enabled {
            let mut chip = widgets::Chip::new(&c.label).icon(c.icon).enabled(true).id_salt("vr-start-fix-video");
            if let Some(t) = c.tone {
                chip = chip.tone(t);
            }
            chip.width(ui)
        } else {
            let text = Txt::new(&c.label, 12.0).weight(weight::MEDIUM);
            (widgets::text_size(ui, &text).x + 38.0 + if c.stops { STOP_W } else { 0.0 }).ceil()
        };
        w + GAP
    })
}

/// What pointing at "Fix video players" says: what it does, live progress, or why the last try failed.
pub fn fix_hint(status: crate::parts::video_cacher::Status) -> String {
    status.detail_label()
}

/// A round button at `c`: its look drawn by `draw` (hover 0..1); a press and its response.
fn round(ui: &mut Ui, id: Id, c: Pos2, label: &str, draw: impl FnOnce(&egui::Painter, Pos2, f32)) -> (bool, egui::Response) {
    let rect = Rect::from_center_size(c, vec2(DOT, DOT));
    let resp = ui.interact(rect, id, Sense::click());
    widgets::note_control(ui.ctx(), label, rect, true);
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let down = anim::toggle(ui.ctx(), id.with("down"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let c = c - vec2(0.0, 1.0 * hover);
    let p = ui.painter().clone();
    draw(&p, c, hover.max(down));
    let pressed = widgets::activated(&resp);
    (pressed, resp.on_hover_cursor(CursorIcon::PointingHand))
}

/// Whether at least one local app that desktop Home "Close all" can close is running.
pub(crate) fn any_closable_app_running(snap: &crate::state::Snapshot) -> bool {
    #[cfg(target_os = "macos")]
    {
        // On a Mac `desktop_game` is only ever the game Home started (`Play::home_game`, which outlives this N4N0). What that start negotiated is not asked for: it is
        // in memory alone, so Close was gone for good once N4N0 was started again beside its own game (the real session of 2026-12-21).
        snap.launcher.desktop_game.is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        (snap.vrchat.running && !snap.vrchat.remote) || snap.steamvr.running || snap.virtual_desktop_active
    }
}

/// Whether the desktop Home "Close all" control (or its active cancel state) should render.
fn quit_visible(snap: &crate::state::Snapshot) -> bool {
    any_closable_app_running(snap) || snap.quit_all.state.under_way()
}

/// Stages the desktop "Close all" bar expanded for deterministic screenshot scenes.
pub fn arm_quit_for_fixture(ctx: &egui::Context, visit: u64, selection: crate::parts::quit_all::Selection) {
    let key = Id::unique("home-quit-everything").with("choice");
    ctx.data_mut(|d| d.insert_temp(key, (visit, Instant::now(), selection)));
}

/// Keep the power button at the end of the first line. Expanding replaces the
/// row in place, so neither wrapping nor translated captions move its target.
fn quit_row(ui: &mut Ui, cx: &Cx, rect: Rect, y: f32) -> bool {
    use crate::overlay::orbit::panels::quit_expand::{chosen, stage_name};
    #[cfg(not(target_os = "macos"))]
    use crate::overlay::orbit::panels::quit_expand::stages;
    use crate::parts::quit_all::Selection;
    use orbiters_i18n::tr_ctx;
    let id = Id::unique("home-quit-everything");
    let key = id.with("choice");
    if !quit_visible(cx.snap) {
        ui.ctx().data_mut(|d| d.remove::<(u64, Instant, Selection)>(key));
        return false;
    }
    let quit = &cx.snap.quit_all;
    let vd = cx.snap.virtual_desktop_active;
    let timeout = crate::overlay::orbit::ARM_FOR;
    let armed = ui.ctx().data(|d| d.get_temp::<(u64, Instant, Selection)>(key))
        .filter(|(visit, at, _)| (*visit == cx.visit || *visit == u64::MAX) && at.elapsed() < timeout && !quit.state.under_way());
    let right = rect.right() - 3.0;
    let center = pos2(right - DOT / 2.0, y);
    let Some((_, mut since, mut selection)) = armed else {
        ui.ctx().data_mut(|d| d.remove::<(u64, Instant, Selection)>(key));
        // On a Mac it closes the one game Home started, nothing else, and once VRChat is asked no press takes it back: said so (second
        // Mac pass, 2026-12-21; it said "Quit everything", Windows' words for VRChat, SteamVR and Virtual Desktop).
        let label = if quit.state.can_cancel_on_desktop() {
            tr("Press to cancel")
        } else if cfg!(target_os = "macos") && quit.state == crate::parts::quit_all::State::ClosingVrchat {
            tr("Closing VRChat…")
        } else if cfg!(target_os = "macos") {
            tr("Close VRChat")
        } else {
            tr("Quit everything")
        };
        let (pressed, resp) = round(ui, id, center, label, |p, c, hover| {
            p.circle_filled(c, DOT * 0.5, theme::mix(theme::control(), theme::DANGER, hover * 0.25));
            widgets::icon(p, c, icons::POWER, 16.0, theme::DANGER);
        });
        resp.on_hover_text(quit.ended.map_or(label, |end| end.says()));
        if pressed {
            if quit.state.can_cancel_on_desktop() {
                cx.ctl.cancel_quit();
            } else if !quit.state.under_way() {
                ui.ctx().data_mut(|d| d.insert_temp(key, (cx.visit, Instant::now(), Selection::all(vd))));
                ui.ctx().request_repaint();
            }
        }
        return false;
    };
    selection.virtual_desktop &= vd;
    #[cfg(target_os = "macos")]
    {
        selection.steamvr = false;
        selection.virtual_desktop = false;
    }
    let confirm = widgets::Button::new(if selection.any() { tr_ctx("quit", "Close") } else { tr("Choose") })
        .icon(icons::POWER).variant(widgets::Variant::Danger).size(widgets::Size::Sm).enabled(selection.any()).id_salt("home-quit-confirm");
    let w = confirm.desired_width(ui).max(94.0);
    let at = Rect::from_min_size(pos2(right + 3.0 - w, y - ROW_H / 2.0), vec2(w, ROW_H));
    if confirm.confirm_at(ui, at) && selection.any() {
        ui.ctx().data_mut(|d| d.remove::<(u64, Instant, Selection)>(key));
        cx.ctl.quit_everything(selection);
        return true;
    }
    let mut x = at.left() - 12.0;
    #[cfg(not(target_os = "macos"))]
    let stages = stages(vd);
    #[cfg(target_os = "macos")]
    let stages = [crate::parts::quit_all::Stage::Vrchat];
    for (i, &stage) in stages.iter().rev().enumerate() {
        if i > 0 {
            widgets::icon(ui.painter(), pos2(x - 8.0, y), icons::CARET_RIGHT, 13.0, theme::fg_3());
            x -= 16.0;
        }
        let on = chosen(selection, stage);
        let name = stage_name(stage);
        let chip = widgets::Chip::new(name).icon(if on { icons::CHECK_CIRCLE } else { icons::CIRCLE })
            .tone(if on { theme::DANGER } else { theme::fg_3() }).id_salt(("home-quit-stage", name));
        let w = chip.width(ui);
        x -= w;
        if chip.show_at(ui, Rect::from_min_size(pos2(x, y - DOT / 2.0), vec2(w, DOT))).pressed {
            selection.toggle(stage);
            since = Instant::now();
        }
    }
    let cancel_center = pos2(x - 8.0 - DOT * 0.5, y);
    let (cancel_pressed, cancel_resp) = round(ui, id.with("cancel"), cancel_center, tr("Cancel"), |p, c, hover| {
        p.circle_filled(c, DOT * 0.5, theme::mix(theme::control(), theme::ink_600(), hover));
        widgets::icon(p, c, icons::X, 14.0, theme::mix(theme::fg_2(), theme::fg(), hover));
    });
    cancel_resp.on_hover_text(tr("Cancel closing"));
    if cancel_pressed || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.ctx().data_mut(|d| d.remove::<(u64, Instant, Selection)>(key));
        ui.ctx().request_repaint();
        return true;
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, (cx.visit, since, selection)));
    ui.ctx().request_repaint_after(timeout.saturating_sub(since.elapsed()));
    true
}

/// The row in `rect` (from [`height`]'s room down).
/// A program picked with "+" is taken in by [`picked`], called by the page before (a frame's `Cx` is shared there).
pub fn row(ui: &mut Ui, cx: &Cx, rect: Rect) {
    let vr = cx.snap.settings.vr_start.clone();
    let read = read(ui.ctx(), cx);
    let tools = tools(&read, &vr);
    let Some(l) = layout(ui, &read, &vr, tools.len(), rect.width(), fix_width(ui, cx), quit_visible(cx.snap)) else { return };
    let caption = |t: &str| Txt::new(t, 12.5).weight(weight::MEDIUM).color(theme::fg_3());
    let mut x = rect.left() + 2.0;
    let mut y = rect.top() + ROW_TOP + ROW_H * 0.5;
    if quit_row(ui, cx, rect, y) {
        return;
    }
    if l.headsets > 0 {
        widgets::text(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, &caption(tr("Headset")));
        x += l.headset_caption;
        let mut shown: Vec<Known> = read.known.clone();
        // A favourite no record names any more still shows, to be cleared.
        if let Some(f) = vr.favourite.as_ref().filter(|f| !shown.iter().any(|k| &k.driver == *f)) {
            let maker = Maker::of("", "", f);
            shown.push(Known { driver: f.clone(), maker, model: core::model_name("", "", maker), models: vec![], last_used: 0, virtual_desktop: false });
        }
        for k in &shown {
            let favourite = vr.favourite.as_deref() == Some(k.driver.as_str());
            let c = pos2(x + DOT * 0.5, y);
            let label = if favourite { orbiters_i18n::tr!("{model}, your favourite headset", model = k.model) } else { k.model.clone() };
            let tint = maker_tint(k.maker);
            let (pressed, resp) = round(ui, Id::unique(("vr-start-headset", &k.driver)), c, &label, |p, c, hover| {
                p.circle_filled(c, DOT * 0.5, theme::mix(theme::control(), theme::ink_600(), hover));
                if favourite {
                    p.circle_stroke(c, DOT * 0.5 - 1.0, egui::Stroke::new(2.0, tint));
                }
                maker_mark(p, c, k.maker, if favourite || hover > 0.5 { tint } else { theme::alpha(tint, 0.62) });
            });
            let mut hint = format!("{} · {}", k.model, orbiters_i18n::tr!("last used {when}", when = when(k.last_used)));
            if k.models.len() > 1 {
                hint.push('\n');
                hint.push_str(&orbiters_i18n::tr!("Also seen on this driver: {models}", models = k.models[1..].join(", ")));
            }
            if k.virtual_desktop {
                hint.push('\n');
                hint.push_str(tr("Reached through Virtual Desktop."));
            }
            hint.push('\n');
            hint.push_str(match (favourite, read.forced.as_deref()) {
                (_, Some(_)) if !favourite || read.forced.as_deref() != Some(k.driver.as_str()) => tr("SteamVR is set to always use one driver's headset (its forcedDriver setting): no favourite can change that."),
                (true, _) => tr("Your favourite: Play in VR starts SteamVR on it when it is connected, else on the headset that is. Press again to let SteamVR decide."),
                (false, _) => tr("Press to make it your favourite: Play in VR starts SteamVR on it when it is connected."),
            });
            resp.on_hover_text(hint);
            if pressed {
                let next = if favourite { serde_json::Value::Null } else { serde_json::json!(k.driver) };
                patch(cx, serde_json::json!({ "favourite": next }));
            }
            x += DOT + GAP;
        }
        if l.wrap {
            x = rect.left() + 2.0;
            y += ROW_H + LINE_GAP;
        } else {
            // The thin bar between the two parts.
            let bx = x + 4.0;
            ui.painter().line_segment([pos2(bx, y - 8.0), pos2(bx, y + 8.0)], egui::Stroke::new(1.0, theme::alpha(theme::fg_3(), 0.5)));
            x += 20.0 - GAP + 6.0;
        }
    }
    widgets::text(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, &caption(tr("Tools")));
    x += l.tools_caption;
    // First in the list (batch 1218 O1, batch 1219 item 4): "Fix video players" with live Downloading -> Installing -> Starting -> Ready feedback.
    if let Some(c) = fix_chip(cx) {
        let hint = fix_hint(cx.snap.video_cacher);
        if c.enabled {
            let mut chip = widgets::Chip::new(&c.label).icon(c.icon).enabled(true).id_salt("vr-start-fix-video");
            if let Some(t) = c.tone {
                chip = chip.tone(t);
            }
            let w = chip.width(ui);
            let at = Rect::from_min_size(pos2(x, y - DOT * 0.5), vec2(w, DOT));
            let done = chip.show_at(ui, at);
            if done.pressed && cx.snap.video_cacher.can_install() {
                cx.ctl.install_video_cacher();
            }
            done.response.on_hover_text(hint);
            x += w + GAP;
        } else {
            let tone = c.tone.unwrap_or_else(theme::accent);
            let ready = cx.snap.video_cacher == crate::parts::video_cacher::Status::Ready;
            let text = Txt::new(&c.label, 12.0).weight(weight::MEDIUM).color(theme::fg());
            let w = (widgets::text_size(ui, &text).x + 38.0 + if c.stops { STOP_W } else { 0.0 }).ceil();
            let at = Rect::from_min_size(pos2(x, y - DOT * 0.5), vec2(w, DOT));
            let r = theme::radius(DOT * 0.5);
            let p = ui.painter();
            p.rect_filled(at, r, if ready { theme::alpha(theme::OK, 0.16) } else { theme::control() });
            if let Some(frac) = c.fraction.filter(|f| *f > 0.0) {
                let clip = Rect::from_min_size(at.min, vec2(at.width() * frac, at.height()));
                p.with_clip_rect(clip).rect_filled(at, r, theme::alpha(tone, 0.26));
            }
            p.rect_stroke(at.shrink(0.5), r, egui::Stroke::new(1.0, theme::alpha(tone, if ready { 0.65 } else { 0.45 })), egui::StrokeKind::Inside);
            widgets::icon(p, pos2(at.left() + 14.0, at.center().y), c.icon, 13.5, tone);
            widgets::text(p, pos2(at.left() + 26.0, at.center().y), Align2::LEFT_CENTER, &text);
            if c.stops {
                widgets::icon(p, pos2(at.right() - 15.0, at.center().y), icons::X, 13.0, theme::fg());
                let stop = ui.interact(at, Id::unique("vr-start-fix-video-stop"), Sense::click());
                widgets::note_control(ui.ctx(), tr("Stop"), at, true);
                if widgets::activated(&stop) {
                    cx.ctl.stop_download(crate::controller::downloads::VIDEO_CACHER);
                }
                stop.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{}\n{hint}", tr("Stop")));
            } else {
                let _ = ui.interact(at, Id::unique("vr-start-fix-video-status"), Sense::hover()).on_hover_text(hint);
            }
            x += w + GAP;
        }
    }
    for tool in tools.iter().take(l.shown_tools) {
        let c = pos2(x + DOT * 0.5, y);
        tool_button(ui, cx, &read, tool, c);
        x += DOT + GAP;
    }
    if l.more {
        let c = pos2(x + DOT * 0.5, y);
        let hidden = tools.len() - l.shown_tools;
        let id = Id::unique("vr-start-more");
        let (pressed, resp) = round(ui, id, c, &orbiters_i18n::tr!("{n} more programs", n = hidden), |p, c, hover| {
            p.circle_filled(c, DOT * 0.5, theme::mix(theme::control(), theme::ink_600(), hover));
            widgets::text(p, c, Align2::CENTER_CENTER, &Txt::new(format!("+{hidden}"), 11.5).weight(weight::SEMIBOLD).color(theme::fg_2()));
        });
        let anchor = resp.rect;
        resp.on_hover_text(tr("Every program that can start with VRChat: press one to turn it on or off."));
        // (Their icons are read as the list opens.)
        let open = pressed || popup::is_open(ui.ctx(), id.with("list"));
        let items: Vec<Item<'_>> = tools
            .iter()
            .map(|t| {
                let icon = t.icon.as_deref().filter(|_| open).and_then(|p| texture(ui.ctx(), p));
                let picture = icon.map_or_else(|| popup::Picture::Letter(initial(&t.name)), |i| popup::Picture::Icon(i.id()));
                Item::new(&t.name).picture(picture).detail(on_off(t.on)).dot(if t.on { theme::accent() } else { theme::fg_3() })
            })
            .collect();
        let width = popup::list_width(ui, &items).max(220.0);
        if let Some(i) = popup::list_from(ui.ctx(), id.with("list"), anchor, pressed, &items, None, width) {
            toggle(cx, &read, &tools[i]);
        }
        x += DOT + GAP;
    }
    let c = pos2(x + DOT * 0.5, y);
    let (pressed, resp) = round(ui, Id::unique("vr-start-add"), c, tr("Add a program"), |p, c, hover| {
        p.circle_stroke(c, DOT * 0.5 - 0.5, egui::Stroke::new(1.0, theme::alpha(theme::fg_3(), 0.6 + 0.4 * hover)));
        widgets::icon(p, c, icons::PLUS, 14.0, theme::mix(theme::fg_3(), theme::fg(), hover));
    });
    resp.on_hover_text(if cfg!(target_os = "macos") { tr("Add an app to start with VRChat.") } else { tr("Add a program to start with VRChat: choose it, or a shortcut to it.") });
    if pressed {
        pick(ui.ctx());
    }
}

/// What stands for a program without an icon.
fn initial(name: &str) -> char {
    name.chars().next().and_then(|c| c.to_uppercase().next()).unwrap_or('?')
}

fn tool_button(ui: &mut Ui, cx: &Cx, read: &Read, tool: &Tool, c: Pos2) {
    let tex = tool.icon.as_deref().and_then(|p| texture(ui.ctx(), p));
    let label = format!("{}, {}", tool.name, on_off(tool.on));
    let id = Id::unique(("vr-start-tool", &tool.key));
    let (pressed, resp) = round(ui, id, c, &label, |p, c, hover| {
        if tool.on {
            p.circle_filled(c, DOT * 0.5, theme::mix(theme::control(), theme::ink_600(), hover));
            p.circle_stroke(c, DOT * 0.5 - 0.75, egui::Stroke::new(1.5, theme::accent()));
        } else {
            p.circle_stroke(c, DOT * 0.5 - 0.5, egui::Stroke::new(1.0, theme::alpha(theme::fg_3(), 0.45 + 0.3 * hover)));
        }
        let tint = if tool.on { Color32::WHITE } else { Color32::from_white_alpha((90.0 + 90.0 * hover) as u8) };
        match &tex {
            Some(t) => {
                let r = Rect::from_center_size(c, vec2(18.0, 18.0));
                p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
            }
            None => {
                widgets::text(p, c, Align2::CENTER_CENTER, &Txt::new(initial(&tool.name), 12.0).weight(weight::BOLD).color(if tool.on { theme::fg() } else { theme::fg_3() }));
            }
        }
    });
    let mut hint = tool.name.clone();
    hint.push('\n');
    hint.push_str(&match (tool.on, tool.steamvr) {
        (true, true) if tool.vr && tool.desktop => tr("Starts with VRChat in VR (SteamVR starts it) and on the desktop.").to_string(),
        (true, true) if tool.vr => tr("Starts with VRChat in VR: SteamVR starts it.").to_string(),
        (true, true) => tr("Starts with VRChat on the desktop.").to_string(),
        (true, false) if !VR_HERE => tr("Starts with VRChat.").to_string(),
        (true, false) => match (tool.vr, tool.desktop) {
            (true, true) => tr("Starts with VRChat, in VR and on the desktop.").to_string(),
            (true, false) => tr("Starts with VRChat in VR.").to_string(),
            _ => tr("Starts with VRChat on the desktop.").to_string(),
        },
        (false, _) => tr("Does not start with VRChat: press to turn it on.").to_string(),
    });
    if tool.missing {
        hint.push('\n');
        hint.push_str(missing_note(tool));
    }
    hint.push('\n');
    hint.push_str(tr("Right-click for its options."));
    if pressed {
        toggle(cx, read, tool);
    }
    let options = options_of(tool);
    if let Some(o) = popup::context_menu(ui, &resp, ("vr-start-tool-menu", &tool.key), || options.clone(), |o| option_item(tool, o)) {
        apply_option(cx, read, tool, o);
    }
    resp.on_hover_text(hint);
}

/// What a ticked tool that is not here says.
fn missing_note(tool: &Tool) -> &'static str {
    if tool.on {
        tr("Not found on this computer, so it does not start. It stays selected for when it is back.")
    } else {
        tr("Not found on this computer.")
    }
}

// --------------------------------------------------------------------------------------------------------- in Settings

/// Settings' plain list of the same choices: the headsets (one favourite at most) and the programs, with toggles.
pub fn settings_list(ui: &mut Ui, cx: &Cx) {
    picked(cx);
    let vr = cx.snap.settings.vr_start.clone();
    let read = read(ui.ctx(), cx);
    let caption = |ui: &mut Ui, t: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(t, 13.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
    };
    if VR_HERE {
        caption(ui, tr("Favourite headset"));
    }
    if VR_HERE && read.known.is_empty() {
        widgets::field(ui, tr("No headset seen yet"), Some(tr("SteamVR's headsets show here once SteamVR used them on this computer.")), 40.0, |_| {});
    }
    for k in read.known.iter().filter(|_| VR_HERE) {
        let mut on = vr.favourite.as_deref() == Some(k.driver.as_str());
        let note = orbiters_i18n::tr!("last used {when}", when = when(k.last_used));
        widgets::field(ui, &k.model, Some(&note), 40.0, |ui| {
            if widgets::toggle(ui, ("vr-start-fav", &k.driver), &mut on) {
                patch(cx, serde_json::json!({ "favourite": if on { serde_json::json!(k.driver) } else { serde_json::Value::Null } }));
            }
        });
    }
    if VR_HERE {
        widgets::separator(ui);
    }
    caption(ui, tr("Programs that start with VRChat"));
    let tools = tools(&read, &vr);
    for tool in &tools {
        let mut on = tool.on;
        let note = if tool_uninstall::under_way(&tool.key) {
            tr("Being uninstalled…")
        } else if tool.missing {
            missing_note(tool)
        } else if tool.restored {
            tr("It was off in SteamVR. Orbiters - N4N0 turned it back on, as you selected it here.")
        } else if tool.steamvr {
            tr("SteamVR starts it with itself (its own startup setting).")
        } else {
            tr("Orbiters - N4N0 starts it with VRChat.")
        };
        let from = tool_uninstall::from_words(&read.origin(&tool.key)).filter(|_| !tool.missing);
        let note = from.map_or_else(|| note.to_string(), |from| format!("{note} {from}"));
        widgets::field(ui, &tool.name, Some(&note), 88.0, |ui| {
            if widgets::toggle(ui, ("vr-start-tool", &tool.key), &mut on) {
                toggle(cx, &read, tool);
            }
            ui.add_space(8.0);
            // A program that is gone has nothing to uninstall: only its place here goes. So does a Mac app's: the Finder removes apps.
            let only_here = tool.missing || cfg!(target_os = "macos");
            let label = if only_here { tr("Remove from the list") } else { tr("Uninstall") };
            if tool.missing && !tool.own && read.apps.iter().any(|a| a.key == tool.key) {
                return; // SteamVR's own list still has it: nothing here could take it off.
            }
            let bin = widgets::IconButton::new(icons::TRASH, label).size(32.0, 16.0).danger().show(ui);
            if widgets::pressed_fresh(&bin) {
                if only_here {
                    tool_uninstall::forget(cx, &read, tool);
                } else {
                    tool_uninstall::ask(tool, &read, bin.rect);
                }
            }
        });
        if tool.restored {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if widgets::Button::new(tr("Turn off")).size(widgets::Size::Sm).id_salt(("vr-start-restored-off", &tool.key)).show(ui).clicked() {
                    toggle(cx, &read, tool);
                }
                if widgets::Button::new(tr("Keep it on")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt(("vr-start-restored-keep", &tool.key)).show(ui).clicked() {
                    patch(cx, serde_json::json!({ "restored": core::without(&vr.restored, &tool.key) }));
                }
            });
            ui.add_space(10.0);
        }
    }
    tool_uninstall::show(ui, cx, &read);
    if cfg!(target_os = "macos") && !tools.is_empty() {
        crate::pages::auto_accept::para(ui, tr("Removing an app here only takes it off this list: it stays installed."), 12.5, theme::fg_3());
        ui.add_space(10.0);
    }
    let add = widgets::Button::new(tr("Add a program")).icon(icons::PLUS).size(widgets::Size::Sm).show(ui);
    if add.clicked() {
        pick(ui.ctx());
    }
    let error = PICK_ERROR.locked().filter(|(at, _)| at.elapsed() < Duration::from_secs(10));
    if let Some((_, why)) = error {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(why, 12.5).color(theme::WARN), r.width());
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::vr_start::Switch;

    fn app(key: &str, on: bool, binary: bool) -> SteamVrApp {
        SteamVrApp { key: key.into(), name: key.into(), binary: binary.then(|| PathBuf::from(format!("C:\\{key}.exe"))), arguments: String::new(), steam_app: None, autolaunch: on }
    }

    #[cfg(windows)]
    #[test]
    fn t4_the_tools_row_shows_switches_waiting_as_chosen_in_manifest_order() {
        let read = Read { apps: vec![app("a", false, true), app("b", true, false)], ..Default::default() };
        let mut vr = VrStartSettings { steamvr_pending: vec![Switch { key: "A".into(), on: true }], ..Default::default() };
        vr.tools.push(OwnTool { off: true, ..OwnTool::at(Path::new("C:\\x\\Face.exe"), vec![]) });
        let list = tools(&read, &vr);
        let names: Vec<(&str, bool)> = list.iter().map(|t| (t.name.as_str(), t.on)).collect();
        assert_eq!(names, [("Face", false), ("a", true), ("b", true)]);
        assert!(list[0].own && !list[0].steamvr);
    }

    /// A window's press of `key`, through the patch it sends.
    fn press(controller: &crate::controller::Shared, read: &Read, key: &str) {
        let ctl: crate::backend::Ctl = Arc::new(crate::backend::Local::new(controller.clone()));
        let snap = crate::state::Snapshot::new(controller.with_settings(|s| s.clone()));
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        let tool = tools(read, &snap.settings.vr_start).into_iter().find(|t| t.key == key).unwrap();
        toggle(&cx, read, &tool);
        CHOICES.locked().clear();
        // SteamVR took the switch: nothing waits any more.
        controller.update_settings(|s| s.vr_start.steamvr_pending.clear());
    }

    /// SteamVR's list with every switch off, as it was found on 2026-12-20 (a copy put back over SteamVR's files).
    fn lost() -> Read {
        Read { apps: vec![app("kept", false, true), app("other", false, true)], ..Default::default() }
    }

    fn ticked(read: &Read, settings: &orbiters_core::settings::Settings) -> Vec<String> {
        tools(read, &settings.vr_start).into_iter().filter(|t| t.on).map(|t| t.key).collect()
    }

    #[test]
    fn a_tick_survives_an_app_update_when_steamvr_lost_its_switch() {
        let controller = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        press(&controller, &lost(), "kept");
        // The new program reads what the old one wrote.
        let updated = controller.with_settings(crate::vr_start::written_and_read_again);
        assert_eq!(ticked(&lost(), &updated), ["kept"]);
        let controller = crate::controller::Controller::new(updated);
        press(&controller, &lost(), "kept");
        assert!(ticked(&lost(), &controller.with_settings(|s| s.clone())).is_empty(), "the person's own press takes it off");
    }

    #[test]
    fn a_tick_survives_an_account_change_when_steamvr_lost_its_switch() {
        let controller = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        controller.test_another_account("one");
        press(&controller, &lost(), "kept");
        controller.test_another_account("two");
        assert_eq!(ticked(&lost(), &controller.with_settings(|s| s.clone())), ["kept"]);
    }

    #[test]
    fn a_tick_survives_steamvr_not_listing_the_tool() {
        let controller = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        press(&controller, &lost(), "kept");
        let read = Read { apps: vec![app("other", false, true)], ..Default::default() };
        assert_eq!(ticked(&read, &controller.with_settings(|s| s.clone())), ["kept"]);
    }

    #[test]
    fn a_tool_that_is_gone_keeps_its_tick_and_says_so() {
        let face = OwnTool::at(Path::new("C:/Gone/Face.exe"), vec![]);
        let vr = VrStartSettings { tools: vec![face.clone()], chosen: core::choose(&[], &app("a", true, false), true), ..Default::default() };
        let read = Read { apps: vec![app("b", false, true)], listed: true, missing: vec![face.path], ..Default::default() };
        let list = tools(&read, &vr);
        assert_eq!(list.iter().map(|t| (t.name.as_str(), t.on, t.missing)).collect::<Vec<_>>(), [("Face", true, true), ("b", false, false), ("a", true, true)]);
        assert_ne!(missing_note(&list[0]), missing_note(&list[1]));
        assert!(!tools(&Read::default(), &vr).iter().any(|t| t.missing), "nothing is said to be gone before SteamVR's list was read");
    }

    /// SteamVR's own settings turned a tool off while N4N0 was closed: the tick is back, said once, and one press turns it off.
    #[test]
    fn a_tick_put_back_is_said_until_the_person_answers() {
        let controller = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        press(&controller, &lost(), "kept");
        controller.update_settings(|s| {
            let was = s.vr_start.clone();
            core::observe(&was, &lost().apps, None, &[]).keep(&was, &mut s.vr_start);
        });
        let vr = controller.with_settings(|s| s.vr_start.clone());
        assert_eq!(tools(&lost(), &vr).iter().map(|t| (t.on, t.restored)).collect::<Vec<_>>(), [(true, true), (false, false)]);
        press(&controller, &lost(), "kept");
        let vr = controller.with_settings(|s| s.vr_start.clone());
        assert!(tools(&lost(), &vr).iter().all(|t| !t.on && !t.restored) && vr.restored.is_empty());
    }

    #[test]
    fn a_scan_cannot_put_back_the_old_switch_during_or_after_steamvr_acknowledgement() {
        let mut choices = core::with_switch(&[], "A", true);
        let mut apps = [app("a", false, true)];
        finish_scan(&mut apps, &mut choices, &core::with_switch(&[], "A", true), false);
        assert!(apps[0].autolaunch);
        apps[0].autolaunch = false;
        finish_scan(&mut apps, &mut choices, &[], true);
        assert!(apps[0].autolaunch);
        finish_scan(&mut apps, &mut choices, &[], true);
        assert!(choices.is_empty(), "a matching fresh read ends the override");
        apps[0].autolaunch = false;
        finish_scan(&mut apps, &mut choices, &[], true);
        assert!(!apps[0].autolaunch, "later external changes are visible");
    }

    #[test]
    fn changing_a_tool_keeps_every_icon_and_overflow_entry_in_its_slot() {
        let read = Read { apps: vec![app("a", true, true), app("b", true, true), app("c", false, true)], ..Default::default() };
        let mut vr = VrStartSettings::default();
        let keys = |s: &VrStartSettings| tools(&read, s).into_iter().map(|t| t.key).collect::<Vec<_>>();
        let before = keys(&vr);
        vr.steamvr_pending = core::with_switch(&[], "a", false);
        assert_eq!(keys(&vr), before, "pressing the same spot twice must change only a");
        vr.steamvr_pending = core::with_switch(&vr.steamvr_pending, "c", true);
        assert_eq!(keys(&vr), before, "the overflow shares the same order");
    }

    #[test]
    fn a_paused_program_has_no_active_launch_modes_in_its_menu() {
        let tool = OwnTool { off: true, ..OwnTool::at(Path::new("C:/Tools/Face.exe"), vec![]) };
        let mut vr = VrStartSettings { tools: vec![tool], ..Default::default() };
        let t = tools(&Read::default(), &vr).remove(0);
        assert!(!t.on && !t.vr && !t.desktop, "off cannot show With Play in Desktop as On");
        change_option(&mut vr.tools[0], Option_::Vr);
        assert!(vr.tools[0].starts_with(false) && !vr.tools[0].starts_with(true));
        change_option(&mut vr.tools[0], Option_::Vr);
        change_option(&mut vr.tools[0], Option_::Desktop);
        assert!(vr.tools[0].starts_with(true) && !vr.tools[0].starts_with(false));
    }

    #[test]
    fn a_newly_picked_tool_stays_reachable_when_paused_even_with_a_full_manifest() {
        let read = Read { apps: (0..13).map(|i| app(&format!("overlay{i}"), true, true)).collect(), ..Default::default() };
        let mut vr = VrStartSettings::default();
        vr.tools.push(OwnTool::at(Path::new("C:/Old.exe"), vec![]));
        vr.tools.push(OwnTool::at(Path::new("C:/New.exe"), vec![]));
        assert_eq!(tools(&read, &vr)[0].name, "New");
        vr.tools[1].off = true;
        let paused = tools(&read, &vr);
        assert_eq!(paused[0].name, "New");
        assert!(!paused[0].on);
        assert_eq!(paused[1].name, "Old");
        assert_eq!(vr.tools[0].name, "Old", "presentation must not reorder starts");
    }

    #[test]
    fn t2_vrcfacetracking_found_is_offered_once() {
        let face = OwnTool { off: true, ..OwnTool::at(Path::new("C:\\Steam\\steamapps\\common\\VRCFaceTracking\\VRCFaceTracking.exe"), vec![]) };
        let read = Read { face: Some(face.clone()), ..Default::default() };
        let listed = tools(&read, &VrStartSettings::default());
        assert_eq!((listed.len(), listed[0].own, listed[0].on), (1, false, false));
        let added = VrStartSettings { tools: vec![OwnTool { off: false, ..face }], ..Default::default() };
        let listed = tools(&read, &added);
        assert_eq!((listed.len(), listed[0].own, listed[0].on), (1, true, true));
    }

    #[test]
    fn h2_the_headset_part_shows_with_a_choice_or_a_favourite() {
        let one = Known { driver: "oculus".into(), maker: Maker::Meta, model: "Meta Quest Pro".into(), models: vec![], last_used: 0, virtual_desktop: true };
        let mut read = Read { known: vec![one.clone()], ..Default::default() };
        let mut vr = VrStartSettings::default();
        assert!(!headsets_shown(&read, &vr));
        vr.favourite = Some("oculus".into());
        assert!(headsets_shown(&read, &vr));
        vr.favourite = None;
        read.known.push(Known { driver: "lighthouse".into(), maker: Maker::Valve, model: "Valve Index".into(), ..one });
        assert!(headsets_shown(&read, &vr));
    }

    #[test]
    fn h10_play_in_vr_says_the_favourite() {
        assert_eq!(play_line(Some("As junowave"), Some("Meta Quest Pro")).as_deref(), Some("As junowave · Meta Quest Pro"));
        assert_eq!(play_line(None, Some("Meta Quest Pro")).as_deref(), Some("On Meta Quest Pro"));
        assert_eq!(play_line(Some("As junowave"), None).as_deref(), Some("As junowave"));
        let read = Read { known: vec![Known { driver: "oculus".into(), maker: Maker::Meta, model: "Meta Quest Pro".into(), models: vec![], last_used: 0, virtual_desktop: true }], ..Default::default() };
        let vr = VrStartSettings { favourite: Some("oculus".into()), ..Default::default() };
        assert_eq!(favourite_name(&read, &vr).as_deref(), Some("Meta Quest Pro"));
        assert_eq!(favourite_name(&read, &VrStartSettings::default()), None);
    }

    #[test]
    fn quit_row_cancel_collapses_without_closing_anything() {
        use crate::parts::quit_all::{Selection, State as QuitState};
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let controller = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let ctl: crate::backend::Ctl = Arc::new(crate::backend::Local::new(controller.clone()));
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        #[cfg(target_os = "macos")]
        {
            snap.launcher.desktop_game = Some(42);
            snap.launcher.home_features = Some(Default::default());
        }
        snap.virtual_desktop_active = true;
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let row_rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(760.0, ROW_TOP + ROW_H));
        let y = row_rect.top() + ROW_TOP + ROW_H * 0.5;
        arm_quit_for_fixture(&ctx, 1, Selection::all(true));
        let run_frame = |events: Vec<Event>, toasts: &mut orbiters_ui::toast::Toasts| -> (bool, Option<Pos2>) {
            let mut armed_now = false;
            let mut found = None;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 200.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let cx = Cx { ctl: &ctl, snap: &snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                armed_now = quit_row(ui, &cx, row_rect, y);
                let cancel_id = Id::unique("home-quit-everything").with("cancel");
                if let Some(r) = ui.ctx().read_response(cancel_id).map(|r| r.rect) {
                    found = Some(r.center());
                }
            });
            output.textures_delta.clear();
            (armed_now, found)
        };
        let (expanded_before, cancel_pos) = run_frame(vec![], &mut toasts);
        assert!(expanded_before, "Close all bar is expanded");
        let pos = cancel_pos.expect("Cancel button rect registered");
        run_frame(vec![Event::PointerMoved(pos)], &mut toasts);
        run_frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }], &mut toasts);
        run_frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }], &mut toasts);
        let (expanded_after, _) = run_frame(vec![], &mut toasts);
        assert!(!expanded_after, "Clicking Cancel collapses Close all bar");
        assert_eq!(controller.view().quit_all.state, QuitState::Idle, "Cancel never closes any app");
    }

    #[test]
    fn quit_row_is_hidden_when_idle_and_auto_disarms_when_all_apps_stop() {
        use crate::parts::quit_all::Selection;
        use egui::RawInput;

        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let controller = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let ctl: crate::backend::Ctl = Arc::new(crate::backend::Local::new(controller));
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let row_rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(760.0, ROW_TOP + ROW_H));
        let y = row_rect.top() + ROW_TOP + ROW_H * 0.5;
        let quit_id = Id::unique("home-quit-everything");
        let key = quit_id.with("choice");

        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert!(!any_closable_app_running(&snap));
        // Remote-only VRChat is not closable locally.
        snap.vrchat.running = true;
        snap.vrchat.remote = true;
        assert!(!any_closable_app_running(&snap));
        snap.vrchat.running = false;
        snap.vrchat.remote = false;

        // Pre-armed while idle: renders nothing and clears armed state immediately.
        arm_quit_for_fixture(&ctx, 1, Selection::all(false));
        let run = |snap: &crate::state::Snapshot, toasts: &mut orbiters_ui::toast::Toasts| -> (bool, bool, bool) {
            let mut expanded = false;
            let mut power_seen = false;
            let mut armed_left = false;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 200.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let cx = Cx { ctl: &ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                expanded = quit_row(ui, &cx, row_rect, y);
                power_seen = ui.ctx().read_response(quit_id).is_some();
                armed_left = ui.ctx().data(|d| d.get_temp::<(u64, Instant, Selection)>(key)).is_some();
            });
            out.textures_delta.clear();
            (expanded, power_seen, armed_left)
        };
        let (expanded, power_seen, armed_left) = run(&snap, &mut toasts);
        assert!(!expanded, "expanded bar must not render when idle");
        assert!(!power_seen, "power button must not render when idle");
        assert!(!armed_left, "armed state must be cleared automatically when idle");

        // Local VRChat running -> visible & expandable; then stops -> auto-disarms cleanly.
        snap.vrchat.running = true;
        #[cfg(target_os = "macos")]
        {
            snap.launcher.desktop_game = Some(42);
            snap.launcher.home_features = Some(Default::default());
        }
        assert!(any_closable_app_running(&snap));
        arm_quit_for_fixture(&ctx, 1, Selection::all(false));
        let (expanded_active, _, armed_active) = run(&snap, &mut toasts);
        assert!(expanded_active && armed_active, "expanded bar renders while a tracked app is running");

        snap.vrchat.running = false;
        snap.launcher.desktop_game = None;
        let (expanded_after_stop, _, armed_after_stop) = run(&snap, &mut toasts);
        assert!(!expanded_after_stop && !armed_after_stop, "all tracked apps stopping auto-disarms Close all");

        #[cfg(windows)]
        {
            // SteamVR or Virtual Desktop alone also enables Close all.
            snap.steamvr.running = true;
            assert!(any_closable_app_running(&snap));
            snap.steamvr.running = false;
            snap.virtual_desktop_active = true;
            assert!(any_closable_app_running(&snap));
        }
    }

    /// Batch 1222: a Mac had no Tools row at all (it was a headset's). Its apps show, with what a Mac has: no headset, one Play.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_has_its_tools_row_without_a_headset_s_part() {
        let bundle = "/System/Library/CoreServices/Finder.app";
        let vr = VrStartSettings { tools: vec![OwnTool::at(Path::new(bundle), vec![])], favourite: Some("oculus".into()), ..Default::default() };
        let read = gather(&[], vec![bundle.into(), "/Applications/No Such.app".into()]);
        assert_eq!(read.missing, [PathBuf::from("/Applications/No Such.app")], "an app is a folder, and there");
        let tool = tools(&read, &vr).remove(0);
        assert!(tool.on && !tool.missing && tool.desktop);
        assert_eq!(options_of(&tool), [Option_::Close, Option_::Remove]);
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut shown = None;
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 200.0))), ..Default::default() }, |ui| {
            shown = layout(ui, &read, &vr, 1, 760.0, 0.0, false).map(|l| (l.headsets, l.shown_tools, l.more));
        });
        out.textures_delta.clear();
        assert_eq!(shown, Some((0, 1, false)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_home_quit_needs_a_home_game() {
        use crate::parts::quit_all::State;
        assert!(State::Starting.can_cancel_on_desktop());
        assert!(!State::ClosingVrchat.can_cancel_on_desktop());
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert!(!quit_visible(&snap), "no game of Home's");
        snap.launcher.desktop_game = Some(42);
        assert!(snap.launcher.home_features.is_none() && quit_visible(&snap), "N4N0 started again beside Home's game: what its start negotiated is forgotten, Close is not");
        snap.launcher.home_features = Some(Default::default());
        assert!(quit_visible(&snap));
        snap.launcher.desktop_game = None;
        snap.vrchat.running = true;
        snap.vrchat.remote = true;
        assert!(!quit_visible(&snap));
    }
}
