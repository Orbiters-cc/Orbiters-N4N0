//! The live preview beside Create event, as the website's (`EventPreview.jsx`): what members will see, redrawn as the
//! organizer types. On Discord: the server's Events window with the scheduled event (`DiscordEventCard`), the bot's
//! announcement (`DiscordAnnouncementMessage`) and its Auto Invites messages (`EventDiscordInvitesPreview.jsx`); on
//! VRChat: the group's card in VRChat's calendar (`EventVrchatPreview.jsx`). Sizes and colours are the website's
//! (`eventPreview.css`, `index.css`), measured there from the Discord client and VRChat's site; the glyphs are its SVGs.
//! The cards mirror Discord's English client and the bot's English posts, so their own words stay English, as on the
//! website; only the words around them are translated.

use crate::worlds::{Picture, Pictures};
use egui::epaint::{CornerRadius, Shadow, Stroke};
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align, Color32, FontId, Galley, Rect, Sense, TextureHandle, Ui};
use orbiters_core::event_form::{self as ef, Channels, Community, Form, World};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::{fonts, svg_glyph, widgets};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Platform {
    #[default]
    Discord,
    Vrchat,
}

/// What the preview shows: the form as it is, and what the server told of the places it goes.
pub struct Look<'a> {
    pub form: &'a Form,
    pub group: Option<&'a Community>,
    pub channels: Option<&'a Channels>,
    pub worlds: &'a HashMap<String, World>,
    pub now: OffsetDateTime,
    /// This computer's time zone: every instant shown with its own date's offset.
    pub zone: &'a dyn ef::Zone,
}

// Discord's glyphs (`DiscordEventIcons.jsx`) and VRChat's day chevron.
const CALENDAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="1" width="2.4" height="3.4" rx="1.2"/><rect x="15.6" y="1" width="2.4" height="3.4" rx="1.2"/><path d="M2 6.6A2.6 2.6 0 0 1 4.6 4h14.8A2.6 2.6 0 0 1 22 6.6V8.2H2z"/><path fill-rule="evenodd" d="M2 10h20v9.9a2.6 2.6 0 0 1-2.6 2.6H4.6A2.6 2.6 0 0 1 2 19.9zm3.6 3.2a.6.6 0 0 0-.6.6v3.4a.6.6 0 0 0 .6.6H9a.6.6 0 0 0 .6-.6v-3.4a.6.6 0 0 0-.6-.6z"/></svg>"#;
const CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M5.3 5.3a1 1 0 0 1 1.4 0L12 10.6l5.3-5.3a1 1 0 1 1 1.4 1.4L13.4 12l5.3 5.3a1 1 0 0 1-1.4 1.4L12 13.4l-5.3 5.3a1 1 0 0 1-1.4-1.4l5.3-5.3-5.3-5.3a1 1 0 0 1 0-1.4Z"/></svg>"#;
const PIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 19" fill="currentColor"><path fill-rule="evenodd" d="M8 0a8 8 0 0 0-8 8c0 4.6 5.2 9.3 7.1 10.7a1.5 1.5 0 0 0 1.8 0C10.8 17.3 16 12.6 16 8a8 8 0 0 0-8-8Zm0 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z"/></svg>"#;
const USERS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><circle cx="16.5" cy="5" r="3.5"/><path d="M16.5 10c-1.3 0-2.5.4-3.4 1.1A6.9 6.9 0 0 1 16 16.5V18h7v-1.6c0-3.6-2.9-6.4-6.5-6.4Z"/><circle cx="8.5" cy="9.5" r="4"/><path d="M8.5 15C4.4 15 1 17.8 1 21.3V23h15v-1.7c0-3.5-3.4-6.3-7.5-6.3Z"/></svg>"#;
const MORE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><circle cx="3" cy="8" r="1.6"/><circle cx="8" cy="8" r="1.6"/><circle cx="13" cy="8" r="1.6"/></svg>"#;
const LINK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M10.6 13.4a4 4 0 0 0 5.7 0l3.5-3.5a4 4 0 0 0-5.7-5.7l-1.2 1.2"/><path d="M13.4 10.6a4 4 0 0 0-5.7 0l-3.5 3.5a4 4 0 0 0 5.7 5.7l1.2-1.2"/></svg>"#;
const BELL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M12 1.5a1.5 1.5 0 0 1 1.5 1.5v.7A7 7 0 0 1 19 10.5v4.2l1.7 2.6A1.1 1.1 0 0 1 19.8 19H4.2a1.1 1.1 0 0 1-.9-1.7L5 14.7v-4.2a7 7 0 0 1 5.5-6.8V3A1.5 1.5 0 0 1 12 1.5Z"/><path d="M9 20.5h6a3 3 0 0 1-6 0Z"/></svg>"#;
const CHEVRON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="5"><path d="m4 8 8 8 8-8"/></svg>"#;
/// The external-link glyph after Invite me (the website's `EventFormIcon` "link").
const OUT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><path d="M20 4l-9 9"/><path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/></svg>"#;
/// Orbiters' shield, the website's picture for a bot it does not know yet (`/assets/shield-icon.png`).
const SHIELD: &[u8] = include_bytes!("../../assets/event-bot-shield.png");

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// The panel: Live preview, Discord or VRChat, and what that platform shows.
pub fn panel(ui: &mut Ui, platform: &mut Platform, look: &Look, pictures: &mut Option<Pictures>) {
    let top = ui.cursor().min;
    let w = ui.available_width();
    let painter_at = ui.painter().clone();
    let bg = painter_at.add(egui::Shape::Noop);
    let lit = painter_at.add(egui::Shape::Noop);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(top + vec2(16.0, 16.0), vec2(w - 32.0, f32::INFINITY))).layout(egui::Layout::top_down(Align::Min)));
    inner.spacing_mut().item_spacing = vec2(0.0, 12.0);
    // The head: Live preview, then which platform.
    let options = [widgets::SegOption::new(Platform::Discord, "Discord"), widgets::SegOption::new(Platform::Vrchat, "VRChat")]; // i18n: not shown (the platforms' own names)
    let seg_w = widgets::segmented_width(&inner, &options, true);
    let (head, _) = inner.allocate_exact_size(vec2(w - 32.0, 32.0), Sense::hover());
    widgets::text_truncated(inner.painter(), pos2(head.left(), head.center().y), egui::Align2::LEFT_CENTER, &eyebrow(tr("Live preview")), head.width() - seg_w - 8.0);
    let mut seg = inner.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(head.right() - seg_w, head.top()), vec2(seg_w, 32.0))));
    widgets::segmented(&mut seg, "event-preview-platform", platform, &options, true);
    match platform {
        Platform::Discord => {
            discord_event(&mut inner, look, pictures);
            if look.form.announcement().is_some() {
                announcement(&mut inner, look, pictures);
            }
            if look.form.invites_on() && !look.form.invite_settings().get("channelId").and_then(Value::as_str).unwrap_or("").is_empty() {
                invites(&mut inner, look, pictures);
            }
        }
        Platform::Vrchat => vrchat(&mut inner, look, pictures),
    }
    let bottom = inner.min_rect().bottom() + 16.0;
    let rect = Rect::from_min_max(top, pos2(top.x + w, bottom));
    if *platform == Platform::Discord {
        // The website's panel: its soft surface, lit from the top right corner by the accent.
        let r = theme::radius(24.0);
        painter_at.set(bg, egui::Shape::rect_filled(rect, r, theme::surface_soft()));
        let glow = Rect::from_center_size(rect.right_top(), vec2(rect.width() * 1.2, rect.height() * 0.9));
        let mut mesh = egui::Mesh::default();
        radial(&mut mesh, glow, theme::alpha(theme::accent(), 0.14));
        // Inside the panel's rounded corners (batch 1215: cut to its rectangle, the light showed square past its top right one).
        painter_at.set(lit, egui::Shape::mesh(orbiters_ui::paint::clip_mesh_to_convex(&mesh, &orbiters_ui::paint::rounded_rect_points(rect, 24.0))));
    }
    ui.allocate_rect(rect, Sense::hover());
}

/// An ellipse of `color` fading to nothing at its edge (a fan of triangles).
fn radial(mesh: &mut egui::Mesh, ellipse: Rect, color: Color32) {
    let c = ellipse.center();
    let (rx, ry) = (ellipse.width() / 2.0, ellipse.height() / 2.0);
    let centre = mesh.vertices.len() as u32;
    mesh.colored_vertex(c, color);
    let n = 48;
    for i in 0..=n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        // The website's ellipse fades out over 62% of its size.
        mesh.colored_vertex(pos2(c.x + rx * 0.62 * a.cos(), c.y + ry * 0.62 * a.sin()), Color32::TRANSPARENT);
    }
    for i in 0..n {
        mesh.add_triangle(centre, centre + 1 + i, centre + 2 + i);
    }
}

fn eyebrow(text: &str) -> Txt {
    // The website's `ui-eyebrow`: 10 px, bold, tracked .15 em, upper case (not in Japanese).
    let japanese = text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c));
    let t = Txt::new(if japanese { text.to_string() } else { text.to_uppercase() }, 10.0).weight(700.0).color(theme::fg_3());
    if japanese { t } else { t.tracking(0.15) }
}

/// Text in the app's sans (Segoe UI, as the website's Discord previews fall back to without Discord's own font).
fn sans(ui: &Ui, text: &str, size: f32, weight: f32, color: Color32, line: f32, wrap: f32, rows: usize) -> Arc<Galley> {
    let mut job = Txt::new(text, size).weight(weight).color(color).line_height(line).job(wrap);
    // 0: as many rows as the text needs.
    job.wrap.max_rows = if rows == 0 { usize::MAX } else { rows };
    ui.painter().layout_job(job)
}

/// Text in Nunito, as VRChat's site sets it.
fn nunito(ui: &Ui, text: &str, size: f32, weight: f32, color: Color32, tracking: f32, line: f32, wrap: f32) -> Arc<Galley> {
    let format = TextFormat {
        font_id: FontId::new(size, fonts::nunito()),
        coords: fonts::nunito_coords(weight),
        color,
        extra_letter_spacing: tracking,
        line_height: Some(line),
        valign: Align::Center,
        ..Default::default()
    };
    let mut job = LayoutJob::single_section(text.to_string(), format);
    job.wrap.max_width = wrap;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

fn glyph(ui: &Ui, name: &'static str, svg: &str, rect: Rect, color: Color32) {
    svg_glyph::paint(ui.painter(), name, svg, rect, color);
}

fn shadow(ui: &Ui, rect: Rect, radius: f32) {
    // `box-shadow: 0 10px 28px #0005`.
    let s = Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(0x55) };
    ui.painter().add(s.as_shape(rect, CornerRadius::same(radius as u8)));
}

/// A round picture (the bot's, the group's), else `fallback`.
fn round_picture(ui: &Ui, rect: Rect, texture: Option<TextureHandle>) -> bool {
    let Some(t) = texture else { return false };
    let uv = super::launcher::cover_uv(t.size_vec2(), rect.size());
    orbiters_ui::paint::squircle_texture(ui.painter(), rect, [rect.width() / 2.0; 4], t.id(), uv, Color32::WHITE);
    true
}

fn shield(ui: &Ui) -> TextureHandle {
    let id = egui::Id::unique("event-preview-shield");
    if let Some(t) = ui.ctx().data_mut(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let image = image::load_from_memory(SHIELD).map(|i| i.to_rgba8()).ok();
    let color = image.map_or_else(|| egui::ColorImage::new([1, 1], vec![Color32::TRANSPARENT]), |i| egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()));
    let t = ui.ctx().load_texture("event-preview-shield", color, egui::TextureOptions::LINEAR);
    ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// A picture from an address the server gave (the bot's, a group's icon), kept on this computer under `key`.
fn remote(ui: &Ui, pictures: &mut Option<Pictures>, key: &str, url: &str) -> Option<TextureHandle> {
    if !url.starts_with("https://") {
        return None;
    }
    pictures.as_mut()?.get(ui.ctx(), &Picture::Remote { world_id: key.to_string(), url: url.to_string(), large: false })
}

fn bot_picture(ui: &Ui, look: &Look, pictures: &mut Option<Pictures>) -> TextureHandle {
    let bot = look.channels.and_then(|c| c.bot.as_ref());
    bot.and_then(|b| remote(ui, pictures, &format!("event-bot-{}", look.form.str("discordCommunityId")), &b.avatar_url)).unwrap_or_else(|| shield(ui))
}

// ---------------------------------------------------------------------------------------------------------------------
// Discord.

/// Discord's start label: "Today at 4:00 AM", "Tomorrow at 4:00 AM", else "Sat Oct 10th · 4:00 AM" (`discordEventTime`).
pub fn discord_event_time(start: OffsetDateTime, now: OffsetDateTime, zone: &dyn ef::Zone) -> String {
    let (date, today) = (ef::local(zone, start), ef::local(zone, now).date());
    let time = clock_12(date);
    if date.date() == today {
        return format!("Today at {time}"); // i18n: not shown (Discord's English client, mirrored)
    }
    if today.next_day() == Some(date.date()) {
        return format!("Tomorrow at {time}"); // i18n: not shown (Discord's English client, mirrored)
    }
    let day = date.day() as u32;
    let suffix = match (day % 100, day % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{} {} {day}{suffix} · {time}", weekday_short(date.weekday()), &month_name(date.month())[..3])
}

/// "8:00 PM", as `Intl.DateTimeFormat('en-US', { hour: 'numeric', minute: '2-digit' })` writes it.
pub fn clock_12(t: OffsetDateTime) -> String {
    let h = t.hour();
    format!("{}:{:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, t.minute(), if h < 12 { "AM" } else { "PM" })
}

fn weekday_short(d: time::Weekday) -> &'static str {
    use time::Weekday::*;
    match d {
        Monday => "Mon", // i18n: not shown (Discord's and VRChat's English, mirrored)
        Tuesday => "Tue", // i18n: not shown (Discord's and VRChat's English, mirrored)
        Wednesday => "Wed", // i18n: not shown (Discord's and VRChat's English, mirrored)
        Thursday => "Thu", // i18n: not shown (Discord's and VRChat's English, mirrored)
        Friday => "Fri", // i18n: not shown (Discord's and VRChat's English, mirrored)
        Saturday => "Sat", // i18n: not shown (Discord's and VRChat's English, mirrored)
        Sunday => "Sun", // i18n: not shown (Discord's and VRChat's English, mirrored)
    }
}

fn month_name(m: time::Month) -> &'static str {
    use time::Month::*;
    match m {
        January => "January", // i18n: not shown (Discord's and VRChat's English, mirrored)
        February => "February", // i18n: not shown (Discord's and VRChat's English, mirrored)
        March => "March", // i18n: not shown (Discord's and VRChat's English, mirrored)
        April => "April", // i18n: not shown (Discord's and VRChat's English, mirrored)
        May => "May", // i18n: not shown (Discord's and VRChat's English, mirrored)
        June => "June", // i18n: not shown (Discord's and VRChat's English, mirrored)
        July => "July", // i18n: not shown (Discord's and VRChat's English, mirrored)
        August => "August", // i18n: not shown (Discord's and VRChat's English, mirrored)
        September => "September", // i18n: not shown (Discord's and VRChat's English, mirrored)
        October => "October", // i18n: not shown (Discord's and VRChat's English, mirrored)
        November => "November", // i18n: not shown (Discord's and VRChat's English, mirrored)
        December => "December", // i18n: not shown (Discord's and VRChat's English, mirrored)
    }
}

/// What Discord and VRChat get as the event's description (`providerDescription`): the 18+ line, the short
/// description, the movies, at most 2000 characters.
pub fn provider_description(form: &Form) -> String {
    let mut parts: Vec<String> = Vec::new();
    if form.flag("adultOnly") {
        parts.push("18+ event · restricted to the community’s verified adult role.".into()); // i18n: not shown (what the server posts, in English)
    }
    let short = form.str("description").trim();
    if !short.is_empty() {
        parts.push(short.to_string());
    }
    if let Some(title) = form.data.get("movie").and_then(|m| m.get("title")).and_then(Value::as_str) {
        parts.push(format!("Movie session: {title}")); // i18n: not shown (what the server posts, in English)
    }
    for step in form.steps() {
        if let (Some(t), Some(m)) = (step.get("title").and_then(Value::as_str), step.get("movie").and_then(|m| m.get("title")).and_then(Value::as_str)) {
            parts.push(format!("{t}: {m}"));
        }
    }
    parts.join("\n\n").chars().take(2000).collect()
}

/// A step as the previews list them (`previewSteps`): its title, start, world and invite mode.
pub struct Step {
    pub title: String,
    pub starts_at: Option<OffsetDateTime>,
    pub world_id: String,
    pub invites: bool,
    /// The event's own first step (the tests read it; the previews tell it by its place).
    #[cfg_attr(not(test), allow(dead_code))]
    pub main: bool,
}

pub fn preview_steps(form: &Form) -> Vec<Step> {
    let title = form.str("title").trim();
    let first = form.str("firstStepTitle").trim();
    let invite_mode = form.invite_settings().get("inviteMode").and_then(Value::as_str).unwrap_or("start").to_string();
    let mut steps = vec![Step {
        title: if !first.is_empty() { first.into() } else if !title.is_empty() { title.into() } else { "Your event".into() }, // i18n: not shown (the mirrored card's English)
        starts_at: ef::parse(&form.start),
        world_id: form.str("worldId").to_string(),
        invites: invite_mode != "off",
        main: true,
    }];
    for s in form.steps() {
        let text = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let t = text("title");
        steps.push(Step {
            title: if t.is_empty() { "New step".into() } else { t }, // i18n: not shown (the mirrored card's English)
            starts_at: s.get("startsAt").and_then(Value::as_str).and_then(ef::parse),
            world_id: text("worldId"),
            invites: s.get("inviteMode").and_then(Value::as_str) != Some("off"),
            main: false,
        });
    }
    steps
}

fn event_title(form: &Form) -> String {
    let t = form.str("title").trim();
    if t.is_empty() { "Your event".into() } else { t.into() } // i18n: not shown (the mirrored card's English)
}

/// The scheduled event in the server's Events window (`DiscordEventCard`).
fn discord_event(ui: &mut Ui, look: &Look, pictures: &mut Option<Pictures>) {
    let w = ui.available_width();
    let (pad, body_pad) = (16.0, 16.0);
    let text_w = w - 2.0 * pad - 2.0 - 2.0 * body_pad;
    let start = ef::parse(&look.form.start);
    let when = match start {
        Some(s) => discord_event_time(s, look.now, look.zone),
        None => "Time chosen after the vote".into(), // i18n: not shown (Discord's card, mirrored)
    };
    let count = sans(ui, "1", 12.0, 700.0, hex(0xd6ddf6), 16.0, f32::INFINITY, 1);
    let pill_w = 8.0 + 12.0 + 4.0 + count.size().x + 8.0;
    let people_w = 20.0 + 12.0 + pill_w;
    let when_g = sans(ui, &when, 14.0, 600.0, hex(0xd6ddf6), 18.0, (text_w - 28.0 - people_w - 12.0).max(10.0), 1);
    let title = sans(ui, &event_title(look.form), 20.0, 600.0, hex(0xdfe5fe), 24.0, text_w, 0);
    let description = provider_description(look.form);
    let desc = (!description.is_empty()).then(|| sans(ui, &description, 14.0, 400.0, hex(0xd6ddf6), 18.0, text_w, 3));
    let body_h = 16.0 + 20.0 + 8.0 + title.size().y + desc.as_ref().map_or(0.0, |d| 8.0 + d.size().y) + 17.0;
    // The footer: where (the group's page), then the actions, on a line of their own when the two do not fit.
    let group = look.group.map(|g| g.target_id.as_str()).filter(|t| !t.is_empty()).unwrap_or("grp_…");
    let location = format!("https://vrchat.com/home/group/{group}");
    let copy = sans(ui, "Copy Link", 14.0, 600.0, hex(0xfbfbfb), 18.0, f32::INFINITY, 1); // i18n: not shown (Discord's button, mirrored)
    let interested = sans(ui, "Interested", 14.0, 600.0, hex(0xfbfbfb), 18.0, f32::INFINITY, 1); // i18n: not shown (Discord's button, mirrored)
    let button_w = |g: &Arc<Galley>| 12.0 + 16.0 + 6.0 + g.size().x + 12.0;
    let actions_w = 32.0 + 8.0 + button_w(&copy) + 8.0 + button_w(&interested);
    let foot_w = w - 2.0 * pad - 2.0 - 32.0;
    let wraps = foot_w - actions_w - 16.0 < 128.0;
    let location_w = if wraps { foot_w - 22.0 } else { foot_w - actions_w - 16.0 - 22.0 };
    let place = sans(ui, &location, 14.0, 400.0, hex(0xd6ddf6), 18.0, location_w.max(10.0), 1);
    let foot_h = 13.0 + if wraps { 19.0 + 8.0 + 30.0 } else { 30.0 } + 17.0;
    let card_h = 1.0 + body_h + 1.0 + foot_h + 1.0;
    let h = 46.0 + 6.0 + card_h + 16.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    shadow(ui, rect, 8.0);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), hex(0x161b24));
    // The head: 1 Event, and Discord's close.
    let head = Rect::from_min_size(rect.min + vec2(pad, 0.0), vec2(w - 2.0 * pad, 46.0));
    glyph(ui, "dc-calendar", CALENDAR, Rect::from_min_size(pos2(head.left(), head.center().y - 12.0), vec2(24.0, 24.0)), hex(0x979db9));
    let one = sans(ui, "1 Event", 16.0, 700.0, hex(0xdfe5fe), 20.0, f32::INFINITY, 1); // i18n: not shown (Discord's window, mirrored)
    p.galley(pos2(head.left() + 32.0, head.center().y - one.size().y / 2.0), one, Color32::WHITE);
    glyph(ui, "dc-close", CLOSE, Rect::from_min_size(pos2(head.right() - 20.0, head.center().y - 12.0), vec2(24.0, 24.0)), hex(0x979db9));
    // The card.
    let card = Rect::from_min_size(pos2(rect.left() + pad, head.bottom() + 6.0), vec2(w - 2.0 * pad, card_h));
    p.rect(card, CornerRadius::same(8), hex(0x191e27), Stroke::new(1.0, hex(0x212630)), egui::StrokeKind::Inside);
    let x = card.left() + 1.0 + body_pad;
    let mut y = card.top() + 1.0 + 16.0;
    glyph(ui, "dc-calendar", CALENDAR, Rect::from_min_size(pos2(x - 1.0, y - 1.0), vec2(22.0, 22.0)), hex(0x798df9));
    p.galley(pos2(x + 27.0, y + 10.0 - when_g.size().y / 2.0), when_g, Color32::WHITE);
    let right = card.right() - 1.0 - body_pad;
    let pill = Rect::from_min_size(pos2(right - pill_w, y), vec2(pill_w, 20.0));
    p.rect_filled(pill, CornerRadius::same(10), hex(0x0b0f16));
    glyph(ui, "dc-users", USERS, Rect::from_min_size(pos2(pill.left() + 8.0, pill.center().y - 6.0), vec2(12.0, 12.0)), hex(0xd6ddf6));
    p.galley(pos2(pill.left() + 24.0, pill.center().y - count.size().y / 2.0), count, Color32::WHITE);
    let bot = Rect::from_min_size(pos2(pill.left() - 12.0 - 20.0, y), vec2(20.0, 20.0));
    let bot_texture = bot_picture(ui, look, pictures);
    round_picture(ui, bot, Some(bot_texture));
    y += 20.0 + 8.0;
    let p = ui.painter();
    let title_h = title.size().y;
    p.galley(pos2(x, y), title, Color32::WHITE);
    y += title_h;
    if let Some(d) = desc {
        y += 8.0;
        p.galley(pos2(x, y), d, Color32::WHITE);
    }
    // The footer.
    let foot = Rect::from_min_max(pos2(card.left() + 1.0, card.top() + 1.0 + body_h), pos2(card.right() - 1.0, card.bottom() - 1.0));
    p.hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, hex(0x212630)));
    let fx = foot.left() + 16.0;
    let fy = foot.top() + 1.0 + 13.0;
    let row_h = if wraps { 19.0 } else { 30.0 };
    glyph(ui, "dc-pin", PIN, Rect::from_min_size(pos2(fx + 2.0, fy + row_h / 2.0 - 9.5), vec2(16.0, 19.0)), hex(0xd6ddf6));
    p.galley(pos2(fx + 2.0 + 16.0 + 6.0, fy + row_h / 2.0 - place.size().y / 2.0), place, Color32::WHITE);
    let ay = if wraps { fy + 19.0 + 8.0 } else { fy };
    let mut ax = foot.right() - 16.0 - actions_w;
    let button = |ui: &Ui, ax: f32, bw: f32| {
        let r = Rect::from_min_size(pos2(ax, ay), vec2(bw, 30.0));
        ui.painter().rect_filled(r, CornerRadius::same(8), hex(0x282c35));
        r
    };
    let more = button(ui, ax, 32.0);
    glyph(ui, "dc-more", MORE, Rect::from_center_size(more.center(), vec2(16.0, 16.0)), hex(0xfbfbfb));
    ax += 32.0 + 8.0;
    for (name, svg, g) in [("dc-link", LINK, copy), ("dc-bell", BELL, interested)] {
        let bw = button_w(&g);
        let r = button(ui, ax, bw);
        glyph(ui, name, svg, Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 8.0), vec2(16.0, 16.0)), hex(0xfbfbfb));
        ui.painter().galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
        ax += bw + 8.0;
    }
}

/// A message in a Discord channel: the channel's name, the bot (its picture, name, APP, Today), then `body` laid out
/// in the message's column (`.discord-chat`, `.discord-chat-message`).
fn chat(ui: &mut Ui, look: &Look, pictures: &mut Option<Pictures>, channel: &str, body: impl FnOnce(&mut Ui, f32, &mut Option<Pictures>)) {
    let w = ui.available_width();
    let top = ui.cursor().min;
    let bg = ui.painter().add(egui::Shape::Noop);
    let shade = ui.painter().add(egui::Shape::Noop);
    let x = top.x + 14.0;
    let mut y = top.y + 10.0;
    let name = sans(ui, &format!("# {channel}"), 12.0, 600.0, hex(0x949ba4), 16.0, w - 28.0, 1);
    let name_h = name.size().y;
    ui.painter().galley(pos2(x, y), name, Color32::WHITE);
    y += name_h + 10.0;
    let avatar = Rect::from_min_size(pos2(x, y), vec2(36.0, 36.0));
    let texture = bot_picture(ui, look, pictures);
    round_picture(ui, avatar, Some(texture));
    let col_x = avatar.right() + 12.0;
    let col_w = top.x + w - 14.0 - col_x;
    let bot_name = look.channels.and_then(|c| c.bot.as_ref()).map(|b| b.name.trim()).filter(|n| !n.is_empty()).unwrap_or("Orbiters").to_string();
    let user = sans(ui, &bot_name, 16.0, 600.0, Color32::WHITE, 22.0, col_w - 90.0, 1);
    let app = sans(ui, "APP", 12.8, 600.0, Color32::WHITE, 16.0, f32::INFINITY, 1); // i18n: not shown (Discord's badge, mirrored)
    let today = sans(ui, "Today", 12.0, 500.0, hex(0x9ca3af), 22.0, f32::INFINITY, 1); // i18n: not shown (Discord's client, mirrored)
    let p = ui.painter();
    let line = 22.0;
    let user_w = user.size().x;
    p.galley(pos2(col_x, y + line / 2.0 - user.size().y / 2.0), user, Color32::WHITE);
    let badge = Rect::from_min_size(pos2(col_x + user_w + 4.0, y + line / 2.0 - 8.0), vec2(app.size().x + 10.0, 16.0));
    p.rect_filled(badge, CornerRadius::same(4), hex(0x5865f2));
    p.galley(pos2(badge.left() + 5.0, badge.center().y - app.size().y / 2.0), app, Color32::WHITE);
    p.galley(pos2(badge.right() + 4.0, y + line / 2.0 - today.size().y / 2.0), today, Color32::WHITE);
    let mut col = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(col_x, y + line + 2.0), vec2(col_w, f32::INFINITY))).layout(egui::Layout::top_down(Align::Min)));
    col.spacing_mut().item_spacing = vec2(0.0, 0.0);
    body(&mut col, col_w, pictures);
    let bottom = col.min_rect().bottom().max(avatar.bottom()) + 14.0;
    let rect = Rect::from_min_max(top, pos2(top.x + w, bottom));
    let s = Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(0x55) };
    ui.painter().set(shade, s.as_shape(rect, CornerRadius::same(10)));
    ui.painter().set(bg, egui::Shape::rect_filled(rect, CornerRadius::same(10), hex(0x313338)));
    ui.allocate_rect(rect, Sense::hover());
}

/// The bot's embed: white at 3%, a hairline, Discord's blue bar on the left (`.discord-bot-message`).
fn embed_frame(ui: &Ui, rect: Rect) {
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(4), Color32::from_white_alpha(8), Stroke::new(1.0, Color32::from_white_alpha(8)), egui::StrokeKind::Inside);
    p.rect_filled(Rect::from_min_size(rect.min, vec2(4.0, rect.height())), CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, hex(0x0080ff));
}

fn channel_name(look: &Look, id: &str, fallback: &str) -> String {
    look.channels.and_then(|c| c.items.iter().find(|ch| ch.id == id)).map(|c| c.name.clone()).unwrap_or_else(|| fallback.to_string())
}

/// The announcement (`DiscordAnnouncementMessage`): mentions, title, message, the steps and movies.
fn announcement(ui: &mut Ui, look: &Look, pictures: &mut Option<Pictures>) {
    let Some(a) = look.form.announcement().cloned() else { return };
    let channel = channel_name(look, a.get("channelId").and_then(Value::as_str).unwrap_or(""), "announcements"); // i18n: not shown (a channel's name, mirrored)
    let roles: Vec<String> = a
        .get("mentionRoleIds")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).map(|id| look.channels.and_then(|c| c.roles.iter().find(|r| r.id == id)).map_or(id.to_string(), |r| r.name.clone())).collect())
        .unwrap_or_default();
    let message = a.get("message").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let steps = preview_steps(look.form);
    chat(ui, look, pictures, &channel, |col, col_w, _| {
        if !roles.is_empty() {
            let mut x = 0.0;
            let mut rows: Vec<Vec<(Arc<Galley>, f32)>> = vec![Vec::new()];
            for r in &roles {
                let g = sans(col, &format!("@{r}"), 13.0, 500.0, hex(0xc9cdfb), 18.0, col_w - 6.0, 1);
                let gw = g.size().x + 6.0;
                if x > 0.0 && x + gw > col_w {
                    rows.push(Vec::new());
                    x = 0.0;
                }
                rows.last_mut().map(|row| row.push((g, x)));
                x += gw + 4.0;
            }
            for row in rows {
                let (r, _) = col.allocate_exact_size(vec2(col_w, 22.0), Sense::hover());
                for (g, gx) in row {
                    let chip = Rect::from_min_size(pos2(r.left() + gx, r.top() + 1.0), vec2(g.size().x + 6.0, 20.0));
                    col.painter().rect_filled(chip, CornerRadius::same(3), Color32::from_rgba_unmultiplied(0x58, 0x65, 0xf2, 0x4d));
                    col.painter().galley(pos2(chip.left() + 3.0, chip.center().y - g.size().y / 2.0), g, Color32::WHITE);
                }
            }
            col.add_space(4.0);
        }
        let inner = col_w - 4.0 - 28.0;
        let title = sans(col, &event_title(look.form), 16.0, 700.0, Color32::WHITE, 22.0, inner, 0);
        let text = if message.is_empty() {
            let mut job = Txt::new(tr("Message preview will appear here…"), 14.0).color(hex(0x6b7280)).line_height(20.0).job(inner);
            job.sections.iter_mut().for_each(|s| s.format.italics = true);
            col.painter().layout_job(job)
        } else {
            sans(col, &message, 14.0, 400.0, hex(0xdbdee1), 20.0, inner, 0)
        };
        // The fields: each step with its start and world, when there are several.
        let mut fields: Vec<(Arc<Galley>, Arc<Galley>)> = Vec::new();
        if steps.len() > 1 {
            for s in &steps {
                let dt = sans(col, &s.title, 13.0, 600.0, hex(0xf2f3f5), 18.0, inner, 0);
                let when = s.starts_at.map(|t| clock_12(ef::local(look.zone, t))).unwrap_or_else(|| "Organizer starts this step".into()); // i18n: not shown (the bot's English post, mirrored)
                let mut job = Txt::new(format!("{when} · "), 13.0).color(hex(0xdbdee1)).line_height(18.0).job(inner);
                job.append("World", 0.0, Txt::new("World", 13.0).color(hex(0x00a8fc)).line_height(18.0).format()); // i18n: not shown (the bot's English post, mirrored)
                fields.push((dt, col.painter().layout_job(job)));
            }
        }
        let fields_h: f32 = if fields.is_empty() { 0.0 } else { 10.0 + fields.iter().map(|(a, b)| a.size().y + b.size().y).sum::<f32>() + 8.0 * (fields.len() - 1) as f32 };
        let h = 14.0 + title.size().y + 6.0 + text.size().y + fields_h + 14.0;
        let (r, _) = col.allocate_exact_size(vec2(col_w, h), Sense::hover());
        embed_frame(col, r);
        let p = col.painter();
        let x = r.left() + 4.0 + 14.0;
        let mut y = r.top() + 14.0;
        let th = title.size().y;
        p.galley(pos2(x, y), title, Color32::WHITE);
        y += th + 6.0;
        let mh = text.size().y;
        p.galley(pos2(x, y), text, Color32::WHITE);
        y += mh;
        if !fields.is_empty() {
            y += 10.0;
            for (dt, dd) in fields {
                let (a, b) = (dt.size().y, dd.size().y);
                p.galley(pos2(x, y), dt, Color32::WHITE);
                p.galley(pos2(x, y + a), dd, Color32::WHITE);
                y += a + b + 8.0;
            }
        }
    });
}

/// "December 12, 2026 at 8:00 PM", as `Intl.DateTimeFormat(…, { dateStyle: 'long', timeStyle: 'short' })` in English.
pub fn long_time(t: OffsetDateTime) -> String {
    format!("{} {}, {} at {}", month_name(t.month()), t.day(), t.year(), clock_12(t)) // i18n: not shown (the bot's English post, mirrored)
}

/// The Auto Invites messages, one per step (`DiscordInviteMessages`).
fn invites(ui: &mut Ui, look: &Look, pictures: &mut Option<Pictures>) {
    let steps = preview_steps(look.form);
    let several = steps.len() > 1;
    let shown: Vec<&Step> = steps.iter().filter(|s| s.invites).collect();
    if shown.is_empty() {
        return;
    }
    let channel = channel_name(look, look.form.invite_settings().get("channelId").and_then(Value::as_str).unwrap_or(""), "invites"); // i18n: not shown (a channel's name, mirrored)
    let title = event_title(look.form);
    chat(ui, look, pictures, &channel, |col, col_w, pictures| {
        for (i, s) in shown.iter().enumerate() {
            if i > 0 {
                col.add_space(12.0);
            }
            let world = look.worlds.get(&s.world_id);
            let texture = world.filter(|w| !w.image_url.is_empty()).and_then(|w| pictures.as_mut().and_then(|p| p.get(col.ctx(), &Picture::Remote { world_id: w.id.clone(), url: w.image_url.clone(), large: false })));
            let embed_w = col_w.min(432.0);
            let text_w = embed_w - 4.0 - 24.0 - if texture.is_some() { 64.0 + 16.0 } else { 0.0 };
            let (name, color) = if s.world_id.is_empty() {
                ("World chosen by vote".to_string(), hex(0xf2f3f5)) // i18n: not shown (the bot's English post, mirrored)
            } else {
                (world.map(|w| w.name.clone()).unwrap_or_else(|| "VRChat world".into()), hex(0x00a8fc)) // i18n: not shown (the bot's English post, mirrored)
            };
            let g_name = sans(col, &name, 15.0, 600.0, color, 22.0, text_w, 0);
            let line1 = sans(col, &if several { format!("{title} · {}", s.title) } else { title.clone() }, 13.0, 400.0, hex(0xdbdee1), 18.0, text_w, 0);
            let when = s.starts_at.map(|t| long_time(ef::local(look.zone, t))).unwrap_or_else(|| "The organizer starts this step".into()); // i18n: not shown (the bot's English post, mirrored)
            let line2 = sans(col, &when, 13.0, 400.0, hex(0xdbdee1), 18.0, text_w, 0);
            let text_h = g_name.size().y + line1.size().y + line2.size().y;
            let h = 8.0 + text_h.max(if texture.is_some() { 68.0 } else { 0.0 }) + 12.0;
            let (r, _) = col.allocate_exact_size(vec2(embed_w, h), Sense::hover());
            embed_frame(col, r);
            let p = col.painter();
            let x = r.left() + 4.0 + 12.0;
            let mut y = r.top() + 8.0;
            for g in [g_name, line1, line2] {
                let gh = g.size().y;
                p.galley(pos2(x, y), g, Color32::WHITE);
                y += gh;
            }
            if let Some(t) = texture {
                let thumb = Rect::from_min_size(pos2(r.right() - 12.0 - 64.0, r.top() + 8.0 + 4.0), vec2(64.0, 64.0));
                orbiters_ui::paint::squircle_texture(p, thumb, [theme::squircle(4.0); 4], t.id(), super::launcher::cover_uv(t.size_vec2(), thumb.size()), Color32::WHITE);
            }
            col.add_space(4.0);
            let label = sans(col, "Invite me", 13.0, 500.0, Color32::WHITE, 18.0, f32::INFINITY, 1); // i18n: not shown (the bot's English button, mirrored)
            let bw = 12.0 + label.size().x + 6.0 + 13.0 + 12.0;
            let (b, _) = col.allocate_exact_size(vec2(bw, 32.0), Sense::hover());
            col.painter().rect_filled(b, CornerRadius::same(4), hex(0x4e5058));
            col.painter().galley(pos2(b.left() + 12.0, b.center().y - label.size().y / 2.0), label, Color32::WHITE);
            glyph(col, "dc-out", OUT, Rect::from_min_size(pos2(b.right() - 12.0 - 13.0, b.center().y - 6.5), vec2(13.0, 13.0)), Color32::WHITE);
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------------
// VRChat.

/// VRChat's calendar category names, in English as VRChat shows them (the website's `categoryLabel(…, { lng: 'en' })`).
pub fn vrchat_category(key: &str) -> &'static str {
    match key {
        "arts" => "Arts", // i18n: not shown (VRChat's own English name, mirrored)
        "avatars" => "Avatars", // i18n: not shown (VRChat's own English name, mirrored)
        "dance" => "Dance", // i18n: not shown (VRChat's own English name, mirrored)
        "education" => "Education", // i18n: not shown (VRChat's own English name, mirrored)
        "exploration" => "Exploration", // i18n: not shown (VRChat's own English name, mirrored)
        "film_media" => "Film & media", // i18n: not shown (VRChat's own English name, mirrored)
        "gaming" => "Gaming", // i18n: not shown (VRChat's own English name, mirrored)
        "music" => "Music", // i18n: not shown (VRChat's own English name, mirrored)
        "other" => "Other", // i18n: not shown (VRChat's own English name, mirrored)
        "performance" => "Performance", // i18n: not shown (VRChat's own English name, mirrored)
        "roleplaying" => "Roleplay", // i18n: not shown (VRChat's own English name, mirrored)
        "wellness" => "Wellness", // i18n: not shown (VRChat's own English name, mirrored)
        _ => "Hangout", // i18n: not shown (VRChat's own English name, mirrored)
    }
}

/// The group's card in VRChat's calendar, under its day (`EventVrchatPreview`).
fn vrchat(ui: &mut Ui, look: &Look, pictures: &mut Option<Pictures>) {
    let w = ui.available_width();
    let start = ef::parse(&look.form.start).map(|t| ef::local(look.zone, t));
    let day_text = start.map(|t| format!("{} {}, {}", month_name(t.month()), t.day(), t.year())).unwrap_or_else(|| "Date to be decided".into()); // i18n: not shown (VRChat's calendar, mirrored)
    // VRChat's 38 px day, made smaller when the column is narrower than its line (the website's runs past its panel).
    let mut day = nunito(ui, &day_text, 38.0, 900.0, Color32::WHITE, 1.0, 47.5, f32::INFINITY);
    let room = w - 24.0 - 16.0;
    if day.size().x > room {
        let size = (38.0 * room / day.size().x).floor().max(20.0);
        day = nunito(ui, &day_text, size, 900.0, Color32::WHITE, size / 38.0, 47.5, f32::INFINITY);
    }
    let card = 258.0;
    let h = 12.0 + 47.5 + 28.0 + card + 30.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect.expand2(vec2(0.0, 20.0))));
    let mut y = rect.top() + 12.0;
    svg_glyph::paint(&p, "vrc-chevron", CHEVRON, Rect::from_min_size(pos2(rect.left(), y + 47.5 / 2.0 - 12.0), vec2(24.0, 24.0)), hex(0x66686b));
    p.galley(pos2(rect.left() + 24.0 + 16.0, y + 47.5 / 2.0 - day.size().y / 2.0), day, Color32::WHITE);
    y += 47.5 + 28.0;
    let c = Rect::from_min_size(pos2(rect.left(), y), vec2(card, card));
    p.rect_filled(c, CornerRadius::same(16), hex(0x30333e));
    let cover = Rect::from_min_size(c.min + vec2(4.0, 4.0), vec2(card - 8.0, 123.0));
    p.rect_filled(cover, CornerRadius { nw: 12, ne: 12, sw: 4, se: 4 }, hex(0x20232c));
    // The category, white on the cover.
    let category = nunito(ui, vrchat_category(look.form.str("category")), 22.0, 900.0, hex(0x080808), 0.5, 29.0, cover.width() - 30.0);
    let pill = Rect::from_min_size(cover.min + vec2(5.0, 10.0), vec2(category.size().x + 20.0, 33.0));
    p.rect_filled(pill, CornerRadius::same(14), Color32::WHITE);
    p.galley(pos2(pill.left() + 10.0, pill.center().y - category.size().y / 2.0), category, Color32::WHITE);
    // The group's icon, overlapping the cover's edge on the right.
    let icon = Rect::from_min_size(pos2(c.right() - 62.0, c.top() + 103.0), vec2(62.0, 62.0));
    let s = Shadow { offset: [0, 3], blur: 4, spread: 0, color: Color32::from_black_alpha(0x88) };
    p.add(s.as_shape(icon, CornerRadius::same(31)));
    p.circle_filled(icon.center(), 34.0, hex(0x222630));
    p.circle_filled(icon.center(), 31.0, Color32::WHITE);
    let group_texture = look.group.and_then(|g| g.icon_url.as_deref().and_then(|u| remote(ui, pictures, &format!("event-group-{}", g.id), u)));
    if !round_picture(ui, icon, group_texture) {
        let initial = look.group.and_then(|g| g.name.chars().next()).unwrap_or('?').to_string();
        let g = nunito(ui, &initial, 28.0, 800.0, hex(0x30333e), 0.0, 36.0, f32::INFINITY);
        ui.painter().galley(icon.center() - g.size() / 2.0, g, Color32::WHITE);
    }
    // Its words: the group, the event, the time.
    let p = ui.painter();
    let x = c.left() + 22.0;
    let mut ty = c.top() + 140.0;
    let group_name = look.group.map(|g| g.name.clone()).unwrap_or_else(|| "Your VRChat group".into()); // i18n: not shown (VRChat's calendar, mirrored)
    let g = nunito(ui, &group_name, 19.0, 800.0, hex(0x286a78), 0.3, 25.0, 168.0);
    p.galley(pos2(x, ty), g, Color32::WHITE);
    ty += 25.0 + 6.0;
    let t = nunito(ui, &event_title(look.form), 19.0, 800.0, hex(0xd4d4d7), 0.3, 25.0, 165.0);
    p.galley(pos2(x, ty), t, Color32::WHITE);
    ty += 25.0 + 14.0;
    let time = start.map(clock_12).unwrap_or_else(|| "Time pending".into()); // i18n: not shown (VRChat's calendar, mirrored)
    let tg = nunito(ui, &time, 19.0, 800.0, hex(0xa0a0a3), 0.3, 25.0, 200.0);
    p.galley(pos2(x, ty), tg, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{datetime, offset};

    #[test]
    fn discord_says_today_tomorrow_or_the_day_as_its_client_does() {
        let now = datetime!(2026-12-12 10:00 UTC);
        let paris = offset!(+1);
        assert_eq!(discord_event_time(datetime!(2026-12-12 19:00 UTC), now, &paris), "Today at 8:00 PM");
        assert_eq!(discord_event_time(datetime!(2026-12-13 11:30 UTC), now, &paris), "Tomorrow at 12:30 PM");
        assert_eq!(discord_event_time(datetime!(2026-12-21 23:05 UTC), now, &paris), "Tue Dec 22nd · 12:05 AM");
        assert_eq!(discord_event_time(datetime!(2027-01-11 08:00 UTC), now, &paris), "Mon Jan 11th · 9:00 AM");
        assert_eq!(long_time(datetime!(2026-12-12 20:00 +1)), "December 12, 2026 at 8:00 PM");
        assert_eq!(clock_12(datetime!(2026-12-12 00:05 UTC)), "12:05 AM");
    }

    /// Astra 1214 #3: from December, a July evening shows at the hour picked (its summer offset), on Discord's card too.
    #[test]
    fn an_evening_in_another_season_shows_at_its_own_hour() {
        struct Paris;
        impl ef::Zone for Paris {
            fn offset_at(&self, utc: OffsetDateTime) -> time::UtcOffset {
                let summer = utc >= datetime!(2027-03-28 01:00 UTC) && utc < datetime!(2027-10-31 01:00 UTC);
                if summer { offset!(+2) } else { offset!(+1) }
            }
        }
        let now = datetime!(2026-12-12 10:00 UTC);
        let july = ef::resolve(&Paris, time::macros::date!(2027 - 07 - 01), time::macros::time!(20:00)).at;
        assert_eq!(discord_event_time(july, now, &Paris), "Thu Jul 1st · 8:00 PM");
        assert_eq!(long_time(ef::local(&Paris, july)), "July 1, 2027 at 8:00 PM");
    }

    #[test]
    fn the_description_sent_is_the_18_plus_line_the_short_text_and_the_movies() {
        let mut form = Form::from_parts(Default::default(), "2026-12-12T19:00:00.000Z", "2026-12-12T21:00:00.000Z");
        assert_eq!(provider_description(&form), "");
        form.set("description", serde_json::json!("  Bring a camera. "));
        form.set("adultOnly", serde_json::json!(true));
        assert_eq!(provider_description(&form), "18+ event · restricted to the community’s verified adult role.\n\nBring a camera.");
        let steps = preview_steps(&form);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].title, "Your event");
        assert!(steps[0].invites && steps[0].main);
    }
}
