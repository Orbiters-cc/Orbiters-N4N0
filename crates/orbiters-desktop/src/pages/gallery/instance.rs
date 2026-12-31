use super::*;

/// Merges two `(user_id, display_name)` rosters, deduplicating by `user_id` or display name and keeping any known id.
pub(in crate::pages) fn merge_instance_roster(
    primary: Vec<(Option<String>, String)>,
    secondary: Vec<(Option<String>, String)>,
) -> Vec<(Option<String>, String)> {
    let mut out = primary;
    for (id, name) in secondary {
        if name.is_empty() {
            continue;
        }
        let same = |o: &(Option<String>, String)| match (&o.0, &id) {
            (Some(a), Some(b)) => a == b,
            _ => o.1.eq_ignore_ascii_case(&name),
        };
        match out.iter_mut().find(|o| same(o)) {
            Some(existing) if existing.0.is_none() => existing.0 = id,
            Some(_) => {}
            None => out.push((id, name)),
        }
    }
    out.sort_by(|a, b| orbiters_i18n::sort_key(&a.1).cmp(&orbiters_i18n::sort_key(&b.1)).then_with(|| a.1.cmp(&b.1)));
    out
}

/// Resolved source for a person's profile picture from already-known app state (zero extra VRChat requests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::pages) enum PersonPicture {
    /// A VRChat profile picture URL loaded through the shared `Picture::Profile` cache/loader.
    Vrchat { user: Option<String>, url: String },
    /// An Orbiters remote avatar URL loaded through `Picture::Remote`.
    Remote { key: String, url: String },
    /// Only a VRChat user id is known (used for local `profile_pictures::kept_of` cache lookup).
    UserOnly(String),
}

/// Resolves what the app already knows about a person's picture without making new VRChat requests.
/// Uses the signed-in user, Home's friends list, recent invites, shared-capture author, or known user id.
pub(in crate::pages) fn resolve_person_picture(
    snap: &crate::state::Snapshot,
    entry: &Entry,
    id: Option<&str>,
    name: &str,
) -> Option<PersonPicture> {
    let matches_person = |cand_id: &str, cand_name: &str| {
        id.is_some_and(|want| !cand_id.is_empty() && want == cand_id)
            || (!cand_name.is_empty() && cand_name.eq_ignore_ascii_case(name))
    };
    let mut found_uid: Option<String> = id
        .filter(|u| orbiters_core::vrchat_accounts::is_user_id(u))
        .map(str::to_owned);
    // 1. The signed-in / local VRChat user themselves.
    if let Some(me) = snap.launcher.me.as_ref().filter(|m| matches_person(&m.id, &m.name)) {
        let url = (!me.look.icon.is_empty()).then(|| me.look.icon.clone()).or_else(|| {
            snap.vrchat_login
                .user
                .as_ref()
                .or(snap.vrchat_login.known.as_ref())
                .filter(|u| u.id == me.id && !u.picture().is_empty())
                .map(|u| u.picture().to_owned())
        });
        if let Some(url) = url {
            return Some(PersonPicture::Vrchat { user: Some(me.id.clone()), url });
        }
        if orbiters_core::vrchat_accounts::is_user_id(&me.id) {
            found_uid.get_or_insert_with(|| me.id.clone());
        }
    }
    if let Some(u) = snap.vrchat_login.user.as_ref().or(snap.vrchat_login.known.as_ref()).filter(|u| matches_person(&u.id, &u.display_name)) {
        if !u.picture().is_empty() {
            return Some(PersonPicture::Vrchat { user: Some(u.id.clone()), url: u.picture().to_owned() });
        }
        if orbiters_core::vrchat_accounts::is_user_id(&u.id) {
            found_uid.get_or_insert_with(|| u.id.clone());
        }
    }
    // 2. Friends list (same data Home's friends list and friend modal use).
    if let Some(f) = snap.launcher.friends.iter().find(|f| matches_person(&f.id, &f.name)) {
        if !f.look.icon.is_empty() {
            return Some(PersonPicture::Vrchat { user: Some(f.id.clone()), url: f.look.icon.clone() });
        }
        if orbiters_core::vrchat_accounts::is_user_id(&f.id) {
            found_uid.get_or_insert_with(|| f.id.clone());
        }
    }
    // 3. Recent invites (may include icon even while friends list is still syncing).
    if let Some(inv) = snap.launcher.invites.iter().find(|i| matches_person(&i.from_id, &i.from_name)) {
        let uid = orbiters_core::vrchat_accounts::is_user_id(&inv.from_id)
            .then(|| inv.from_id.clone())
            .or_else(|| found_uid.clone());
        if !inv.from_icon.is_empty() {
            return Some(PersonPicture::Vrchat { user: uid, url: inv.from_icon.clone() });
        }
        if found_uid.is_none() {
            found_uid = uid;
        }
    }
    // 4. Shared capture's author, if this entry came from Orbiters.
    if let Some(from) = entry.remote.as_ref().and_then(|i| i.from.as_ref()).filter(|f| f.shown_name().eq_ignore_ascii_case(name)) {
        if let Some(url) = from.avatar_url.as_ref().filter(|u| !u.is_empty()) {
            return Some(PersonPicture::Remote { key: format!("person-{}", from.id), url: url.clone() });
        }
    }
    found_uid.map(PersonPicture::UserOnly)
}

/// Loads a person's profile picture texture through the gallery's shared picture cache and local disk cache.
pub(super) fn load_person_texture(
    ctx: &egui::Context,
    state: &mut State,
    scope: &crate::controller::vrchat_data::Scope,
    snap: &crate::state::Snapshot,
    entry: &Entry,
    id: Option<&str>,
    name: &str,
) -> Option<TextureHandle> {
    if let Some(t) = state.instance_fixture_people.get(name) {
        return Some(t.clone());
    }
    if state.fixture {
        return None;
    }
    match resolve_person_picture(snap, entry, id, name)? {
        PersonPicture::Vrchat { user, url } => {
            let live = url
                .starts_with("https://")
                .then(|| {
                    state.pictures.as_mut()?.get(
                        ctx,
                        &crate::worlds::Picture::Profile {
                            scope: scope.clone(),
                            url,
                            user: user.clone(),
                        },
                    )
                })
                .flatten();
            live.or_else(|| user.as_deref().and_then(|u| kept_face(ctx, state, scope, snap, u)))
        }
        PersonPicture::Remote { key, url } => url
            .starts_with("https://")
            .then(|| state.pictures.as_mut()?.get(ctx, &crate::worlds::Picture::Remote { world_id: key, url, large: false }))
            .flatten(),
        PersonPicture::UserOnly(user) => kept_face(ctx, state, scope, snap, &user),
    }
}

/// Resolves the world's thumbnail picture for `entry`, matching Visited worlds and Home's launcher.
pub(super) fn resolve_world_picture(
    snap: &crate::state::Snapshot,
    scope: &crate::controller::vrchat_data::Scope,
    entry: &Entry,
    infos: Option<&mut crate::worlds::Infos>,
    fixture: bool,
) -> Option<crate::worlds::Picture> {
    use crate::worlds::{Info, Picture};
    if let Some(url) = entry.remote.as_ref().and_then(|i| i.world.thumbnail_url.as_ref()).filter(|u| u.starts_with("https://")) {
        return Some(Picture::Remote { world_id: entry.world_id.clone(), url: url.clone(), large: false });
    }
    if entry.world_id.starts_with("wrld_") {
        // Known from Home's launcher (a friend currently there, or an invite to that world).
        let from_launcher = snap
            .launcher
            .friends
            .iter()
            .filter_map(|f| match &f.whereabouts {
                orbiters_core::launcher::Whereabouts::World(p) if p.world_id == entry.world_id && !p.world_picture.is_empty() => Some(p.world_picture.clone()),
                _ => None,
            })
            .chain(
                snap.launcher
                    .invites
                    .iter()
                    .filter_map(|i| i.place.as_ref().filter(|p| p.world_id == entry.world_id && !p.world_picture.is_empty()).map(|p| p.world_picture.clone())),
            )
            .next();
        if let Some(url) = from_launcher.filter(|u| u.starts_with("https://")) {
            return Some(Picture::World { scope: scope.clone(), world_id: entry.world_id.clone(), url });
        }
        // Visited worlds' Map Explorer thumbnail (cached on disk for 3 days).
        if !fixture {
            if let Some(infos) = infos {
                if let Some(Info::Listed(page)) = infos.get(&entry.world_id) {
                    if let Some(url) = page.world.thumbnail_url.clone().or_else(|| page.world.image_url.clone()).filter(|u| u.starts_with("https://")) {
                        return Some(Picture::Remote { world_id: entry.world_id.clone(), url, large: false });
                    }
                }
            }
        }
    }
    None
}

/// Cached disk fallback for a person's previously loaded profile picture (zero network requests).
pub(super) fn kept_face(
    ctx: &egui::Context,
    state: &mut State,
    scope: &crate::controller::vrchat_data::Scope,
    snap: &crate::state::Snapshot,
    user: &str,
) -> Option<TextureHandle> {
    if !orbiters_core::vrchat_accounts::is_user_id(user) {
        return None;
    }
    if state.kept_faces_scope.as_ref() != Some(scope) {
        state.kept_faces.clear();
        state.kept_faces_scope = Some(scope.clone());
    }
    let copy = match &snap.launcher.source {
        orbiters_core::launcher::Source::Database { account, .. } => Some(account.as_str()),
        _ => None,
    };
    state.kept_faces.get_or_read(user, std::time::Instant::now(), || {
        crate::worlds::profile_pictures::kept_of(scope.account(), copy, user)
            .map(|img| ctx.load_texture(format!("instance-kept-face:{user}"), img, egui::TextureOptions::LINEAR))
    })
}

/// Profile pictures read from the local copy for people without a live one (REC-13): at most [`KEPT_FACES_CAP`] are
/// kept (the longest unused go first, so opening many videos one after another no longer grows it), and a picture that
/// was missing is looked for again after [`KEPT_FACE_MISS_RETRY`], so one that arrived later shows.
pub(super) const KEPT_FACES_CAP: usize = 48;
pub(super) const KEPT_FACE_MISS_RETRY: std::time::Duration = std::time::Duration::from_secs(20);

pub(super) struct KeptFace<V> {
    value: Option<V>,
    read_at: std::time::Instant,
    used_at: std::time::Instant,
}

pub(super) struct KeptFaces<V> {
    pub(super) entries: HashMap<String, KeptFace<V>>,
}

impl<V> Default for KeptFaces<V> {
    fn default() -> Self {
        Self { entries: HashMap::new() }
    }
}

impl<V: Clone> KeptFaces<V> {
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    pub(super) fn get_or_read(&mut self, user: &str, now: std::time::Instant, read: impl FnOnce() -> Option<V>) -> Option<V> {
        if let Some(kept) = self.entries.get_mut(user) {
            if kept.value.is_some() || now.saturating_duration_since(kept.read_at) < KEPT_FACE_MISS_RETRY {
                kept.used_at = now;
                return kept.value.clone();
            }
        }
        let value = read();
        self.entries.insert(user.to_string(), KeptFace { value: value.clone(), read_at: now, used_at: now });
        while self.entries.len() > KEPT_FACES_CAP {
            let Some(oldest) = self.entries.iter().filter(|(u, _)| u.as_str() != user).min_by_key(|(_, k)| k.used_at).map(|(u, _)| u.clone()) else {
                break;
            };
            self.entries.remove(&oldest);
        }
        value
    }
}

/// The instance a group was taken in, in a popover that grows out of its button.
pub(super) fn instance_popover(ctx: &egui::Context, cx: &mut Cx, state: &mut State) {
    if let Some(roster) = state.roster_job.take() {
        if let Some(i) = state.instance.as_mut() {
            if !roster.is_empty() {
                i.entry.people = roster.iter().map(|(_, n)| n.clone()).collect();
                i.roster = roster;
            }
        }
    }
    let Some(inst) = state.instance.as_ref() else { return };
    let e = inst.entry.clone();
    let scope = crate::controller::vrchat_data::Scope::of(cx.snap);
    if !state.fixture && state.instance_scope.as_ref() != Some(&scope) {
        state.instance_scope = Some(scope.clone());
        state.instance_job = Job::default();
        state.instance_checked = false;
        state.instance_alive = None;
        state.instance_error = None;
    }
    if !state.fixture && !state.instance_checked {
        state.instance_checked = true;
        if let Some(instance) = e.instance.clone() {
            let backend = cx.ctl.clone();
            let world = e.world_id.clone();
            let req_scope = scope.clone();
            state.instance_job = Job::spawn(ctx, move || {
                use crate::controller::vrchat_data::{Request, Response};
                match backend.vrchat_data(req_scope, Request::Instance { world, instance })? {
                    Response::Instance(alive) => Ok(alive),
                    _ => Err(tr("Unexpected instance response.").into()),
                }
            });
        }
    }
    if let Some(result) = state.instance_job.take() {
        match result {
            Ok(alive) => state.instance_alive = alive,
            Err(e) => state.instance_error = Some(e),
        }
    }
    let Some(inst) = state.instance.as_ref() else { return };
    let id = Id::unique(("instance-popover", inst.serial));
    let (anchor, closing) = (inst.anchor, inst.closing);
    let current = cx.snap.vrchat.running && is_current(&cx.snap.vrchat.world, &e);
    let people: Vec<(Option<String>, String)> = if current {
        cx.snap
            .vrchat
            .world
            .players
            .iter()
            .map(|(k, name)| (orbiters_core::vrchat_accounts::is_user_id(k).then(|| k.clone()), name.clone()))
            .collect()
    } else if !inst.roster.is_empty() {
        inst.roster.clone()
    } else {
        e.people.iter().map(|n| (None, n.clone())).collect()
    };
    // Resolve world thumbnail and per-person profile textures using the app's shared caches and loaders.
    let world_tex: Option<TextureHandle> = if let Some(t) = state.instance_fixture_world.clone() {
        Some(t)
    } else {
        if !state.fixture && state.infos.is_none() && e.world_id.starts_with("wrld_") {
            state.infos = Some(crate::worlds::Infos::showing_old(ctx));
        }
        let pic = resolve_world_picture(cx.snap, &scope, &e, state.infos.as_mut(), state.fixture);
        pic.and_then(|p| state.pictures.as_mut()?.get(ctx, &p))
    };
    let people_tex: Vec<Option<TextureHandle>> = people
        .iter()
        .map(|(uid, name)| load_person_texture(ctx, state, &scope, cx.snap, &e, uid.as_deref(), name))
        .collect();
    let width = 380.0;
    let painter = orbiters_ui::front::painter(ctx, egui::LayerId::new(Order::Foreground, id));
    let widths: Vec<f32> = people.iter().map(|(_, n)| 34.0 + painter.layout_job(person_txt(n).job(f32::INFINITY)).size().x + 14.0).collect();
    let inner = width - 40.0;
    let (at, people_h) = widgets::flow(&widths, inner, widgets::CHIP_H, 8.0);
    let join = join_available(current, state.instance_alive) && e.instance.is_some();
    let h = 20.0 + 44.0 + 16.0 + 14.0 + 10.0 + people_h.max(20.0) + 18.0 + 22.0 + 16.0 + 40.0 + 20.0 + if state.instance_error.is_some() { 40.0 } else { 0.0 };
    let screen = ctx.content_rect();
    let base_x = (anchor.right() - width).clamp(screen.left() + 16.0, (screen.right() - width - 16.0).max(screen.left() + 16.0));
    let base_y = (anchor.bottom() + 8.0).clamp(screen.top() + 16.0, (screen.bottom() - h - 16.0).max(screen.top() + 16.0));
    let base = Rect::from_min_size(pos2(base_x, base_y), vec2(width, h));
    // Grows from the button's corner, and back into it.
    let pop = orbiters_ui::popup::popover(ctx, id, anchor, base, !closing);
    if pop.gone {
        state.instance = None;
        return;
    }
    let (rect, kk) = (pop.rect, pop.opacity);
    let mut close = false;
    let mut open_link = None;
    let mut retry = false;
    let area = orbiters_ui::front::area(ctx, id, Order::Foreground, !closing).fixed_pos(rect.min).fade_in(false).interactable(!closing).show(ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.multiply_opacity(kk);
        let p = ui.painter().clone();
        widgets::panel(&p, rect, 18.0);
        let mut y = rect.top() + 20.0;
        let x = rect.left() + 20.0;
        let (number, kind, region) = e.instance.as_deref().map(instance_parts).unwrap_or(("", mark("Instance not recorded"), ""));
        let tile = Rect::from_min_size(pos2(x, y + 2.0), vec2(40.0, 40.0));
        if let Some(tex) = world_tex.as_ref() {
            crate::pages::sessions::thumb_shape(&p, tile, CornerRadius::same(12), Some(tex), 1.0);
            p.rect_stroke(tile, theme::radius(12.0), egui::Stroke::new(1.0, theme::white(0.08)), egui::StrokeKind::Inside);
        } else {
            p.rect_filled(tile, theme::radius(12.0), theme::alpha(theme::accent(), 0.12));
            widgets::icon(&p, tile.center(), instance_glyph(kind), 19.0, theme::accent());
        }
        widgets::text_truncated(
            &p,
            pos2(tile.right() + 14.0, y + 12.0),
            Align2::LEFT_CENTER,
            &Txt::new(&e.world_name, 15.5).weight(weight::SEMIBOLD),
            inner - 54.0,
        );
        let mut meta = vec![tr_ctx("instance", kind).to_string()];
        if !number.is_empty() {
            meta.push(format!("#{number}"));
        }
        if !region.is_empty() {
            meta.push(region.to_uppercase());
        }
        widgets::text_truncated(
            &p,
            pos2(tile.right() + 14.0, y + 32.0),
            Align2::LEFT_CENTER,
            &Txt::new(meta.join(" · "), 12.0).color(theme::fg_3()),
            inner - 54.0,
        );
        y += 44.0 + 16.0;
        widgets::text(&p, pos2(x, y + 7.0), Align2::LEFT_CENTER, &Txt::caps(if current { tr("Here now") } else { tr("Who was there") }));
        y += 14.0 + 10.0;
        if people.is_empty() {
            widgets::text(&p, pos2(x, y + 10.0), Align2::LEFT_CENTER, &Txt::new(tr("Not recorded: VRCX or VRCX-0 keeps who was there"), 12.5).color(theme::fg_3()));
        } else {
            for (n, (_, name)) in people.iter().enumerate() {
                let cr = Rect::from_min_size(pos2(x, y) + at[n], vec2(widths[n].min(inner), widgets::CHIP_H));
                p.rect_filled(cr, theme::radius(cr.height() * 0.5), theme::control());
                widgets::avatar(&p, Rect::from_center_size(pos2(cr.left() + 16.0, cr.center().y), vec2(24.0, 24.0)), people_tex[n].as_ref(), name);
                widgets::text_truncated(&p, pos2(cr.left() + 34.0, cr.center().y), Align2::LEFT_CENTER, &person_txt(name), cr.width() - 46.0);
            }
        }
        y += people_h.max(20.0) + 18.0;
        let (dot, status) = if current {
            (Tone::Ok, tr("You are in this instance now"))
        } else if state.instance_alive == Some(true) {
            (Tone::Ok, tr("Still open: you can join it again"))
        } else if state.instance_alive == Some(false) {
            (Tone::Off, tr("Not open any more"))
        } else if state.instance_job.running() {
            (Tone::Info, tr("Checking whether it is still open…"))
        } else if e.instance.is_none() {
            (Tone::Off, tr("The instance was not recorded for this moment"))
        } else {
            (Tone::Off, tr("Joining works for instances still open"))
        };
        if state.instance_job.running() {
            feedback::spinner(&p, pos2(x + 5.0, y + 11.0), 5.0, 1.8, theme::CYAN);
        } else {
            widgets::status_dot(&p, pos2(x + 5.0, y + 11.0), dot, dot == Tone::Ok);
        }
        widgets::text_truncated(&p, pos2(x + 18.0, y + 11.0), Align2::LEFT_CENTER, &Txt::new(status, 12.5).color(theme::fg_2()), inner - 18.0);
        y += 22.0 + 16.0;
        if let Some(err) = &state.instance_error {
            widgets::text_truncated(&p, pos2(x, y + 10.0), Align2::LEFT_CENTER, &Txt::new(err, 12.0).color(theme::DANGER), inner - 110.0);
            // The whole of a long answer on hover.
            ui.interact(Rect::from_min_size(pos2(x, y), vec2(inner - 110.0, 20.0)), Id::unique("instance-error"), Sense::hover()).on_hover_text(err);
            let b = Button::new(tr("Try again")).size(Size::Sm).id_salt("instance-retry");
            let bw = b.desired_width(ui);
            if sharing::pressed(b.show_at(ui, Rect::from_min_size(pos2(rect.right() - 20.0 - bw, y - 6.0), vec2(bw, 32.0)))) {
                retry = true;
            }
            y += 40.0;
        }
        let br = Rect::from_min_size(pos2(x, y), vec2(inner, 40.0));
        // Green only while it can be joined: a closed or unknown instance keeps a quiet, disabled button.
        let open = Button::new(tr("Join in VRChat"))
            .icon(icons::ARROW_SQUARE_OUT)
            .variant(if join { Variant::Primary } else { Variant::Secondary })
            .enabled(join)
            .width(inner)
            .id_salt("instance-join");
        let open = if join { open } else { open.hint(tr("Only an instance that is still open can be joined")) };
        if sharing::pressed(open.show_at(ui, br)) {
            if let Some(instance) = &e.instance {
                open_link = Some(format!("https://vrchat.com/home/launch?worldId={}&instanceId={}", e.world_id, encode(instance)));
            }
        }
    });
    if area.response.clicked_elsewhere() && !ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| anchor.contains(p))) {
        close = true;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if retry {
        state.instance_error = None;
        state.instance_checked = false;
    }
    if let Some(link) = open_link {
        let r = crate::controller::open_url(&link);
        cx.run(ctx, r);
        close = true;
    }
    if close {
        if let Some(i) = state.instance.as_mut() {
            i.closing = true;
        }
    }
}

pub(super) fn person_txt(name: &str) -> Txt {
    Txt::new(name, 12.5).weight(weight::MEDIUM).color(theme::fg_2())
}

/// Runs of pictures of one instance, or of one world (or gallery) and day; `whole` groups (an event's gallery) span days.
pub(super) fn groups(entries: &[Entry], whole: impl Fn(&Entry) -> bool) -> Vec<std::ops::Range<usize>> {
    let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let same = groups.last().is_some_and(|g| {
            let a = &entries[g.start];
            a.world_id == e.world_id && a.instance == e.instance && (a.instance.is_some() || a.taken / 86400 == e.taken / 86400 || whole(a))
        });
        match groups.last_mut() {
            Some(g) if same => g.end = i + 1,
            _ => groups.push(i..i + 1),
        }
    }
    groups
}
pub(super) fn is_current(world: &WorldState, e: &Entry) -> bool {
    world.in_world && world.world_id.as_ref() == Some(&e.world_id) && e.instance.is_some() && world.instance == e.instance
}
pub(crate) fn join_available(current: bool, alive: Option<bool>) -> bool {
    alive.unwrap_or(current)
}

/// An instance id ("12345~friends(usr_…)~region(eu)") as its number, its kind and its region.
pub(super) fn instance_parts(instance: &str) -> (&str, &'static str, &str) {
    let number = instance.split('~').next().unwrap_or("");
    let region = instance.split('~').find_map(|p| p.strip_prefix("region(").and_then(|r| r.strip_suffix(')'))).unwrap_or("");
    (number, instance_type(instance), region)
}

pub(super) fn instance_type(instance: &str) -> &'static str {
    if instance.contains("~private(") {
        if instance.contains("~canRequestInvite") {
            mark("Invite+")
        } else {
            mark("Invite only")
        }
    } else if instance.contains("~friends(") {
        mark("Friends")
    } else if instance.contains("~hidden(") {
        mark("Friends+")
    } else if instance.contains("~group(") {
        mark("Group")
    } else {
        mark("Public")
    }
}

pub(super) fn instance_glyph(kind: &str) -> &'static str {
    match kind {
        "Friends" | "Friends+" => icons::USERS, // i18n: not shown (matches instance_type's English)
        "Invite only" | "Invite+" => icons::ENVELOPE_SIMPLE, // i18n: not shown
        "Group" => icons::USERS, // i18n: not shown
        "Public" => icons::GLOBE, // i18n: not shown
        _ => icons::INFO,
    }
}

pub(super) fn encode(value: &str) -> String {
    value.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

