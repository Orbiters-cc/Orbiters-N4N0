//! The VRChat account's sign-in form (stream V), one for the two places it shows: Settings' card, and the small window a "Sign in"
//! button grows into wherever it was pressed (batch 1260, owner: "When clicking "Sign in" here, make it grow into the sign in form in
//! place here instead of moving the user to the settings (including the use VRCX sign in)"). Every way in is in both: VRCX's saved
//! sign-in, a QR code, the name and password, then VRChat's own second step.
//!
//! What is typed stays in the form: the password and the code go to the service at their press and are forgotten here at once, and
//! when the window closes; neither is ever logged, kept or in the snapshot.

use super::grown::Grown;
use super::{section, Cx};
use crate::backend::Ctl;
use crate::state::{AccountState, Snapshot};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};
use orbiters_ui::icons;

/// What is typed. Secrets are transient UI state, never part of Settings or the snapshot, and never logged.
#[derive(Default)]
pub struct Form {
    username: String,
    password: String,
    code: String,
    method: Option<orbiters_core::vrchat_api::TwoFactor>,
    /// The password shown as typed (its eye).
    show_password: bool,
    pending: bool,
    pending_revision: u64,
    saw_busy: bool,
    /// The first field to fill takes the keys as it shows (the window, as it grows).
    focus: bool,
    picture: Option<(String, u64, egui::TextureHandle)>,
}

impl Form {
    /// What is secret goes: the password and the code as typed. The name stays.
    pub fn forget(&mut self) {
        (self.password, self.code, self.show_password) = (String::new(), String::new(), false);
    }

    /// Screenshots: a made-up person's, typed.
    pub fn made_up() -> Self {
        Self { username: "DesktopTester".into(), password: "screenshot-only".into(), ..Default::default() }
    }
}

fn pressed(response: egui::Response) -> bool {
    // Never a held key's repeats: some of these sign out, or remove a session.
    response.enabled() && (widgets::activated_fresh(&response) || (response.is_pointer_button_down_on() && response.ctx.input(|i| i.pointer.primary_pressed())))
}

/// The same flat well as widgets::text_field, with egui's password masking and an eye that shows what was typed.
fn password_field(ui: &mut Ui, password: &mut String, width: f32, shown: &mut bool) -> egui::Response {
    let id = ui.scope_id().with("vrchat-password");
    let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    ui.painter().rect_filled(rect, theme::radius(12.0), theme::ink_750());
    let ring = anim::toggle(ui.ctx(), id.with("ring"), ui.memory(|m| m.has_focus(id)), Spring::SNAPPY);
    if ring > 0.01 {
        ui.painter().rect_stroke(rect, theme::radius(12.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), 0.8 * ring)), egui::StrokeKind::Outside);
    }
    let eye = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(28.0, 28.0));
    let field = ui.put(
        Rect::from_min_max(pos2(rect.left() + 12.0, rect.top()), pos2(eye.left() - 4.0, rect.bottom())),
        egui::TextEdit::singleline(password)
            .id(id)
            .password(!*shown)
            .frame(egui::Frame::NONE)
            .font(theme::font(13.0, weight::REGULAR))
            .text_color(theme::fg())
            .hint_text(egui::RichText::new(tr("VRChat password")).color(theme::fg_4()))
            .margin(egui::Margin::ZERO)
            .align(Align2::LEFT_CENTER),
    );
    // After the field: Tab goes from the name to the password, then to its eye.
    let label = if *shown { tr("Hide the password") } else { tr("Show the password") };
    if pressed(
        widgets::IconButton::new(if *shown { icons::EYE_SLASH } else { icons::KEY }, label).size(28.0, 14.0).id_salt("vrchat-eye").show_at(ui, eye),
    ) {
        *shown = !*shown;
    }
    field
}

/// How the form stands: beside its words in Settings' card, under them in a window as narrow as the one a button grows into.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Lay {
    narrow: bool,
}

impl Lay {
    /// A row of the form: `label`, `description`, and its control `wide` across in the card, all across in the window.
    fn row(self, ui: &mut Ui, label: &str, description: Option<&str>, wide: f32, control: impl FnOnce(&mut Ui, f32)) {
        if !self.narrow {
            return widgets::field(ui, label, description, wide, |ui| control(ui, wide));
        }
        let w = ui.available_width();
        ui.add_space(12.0);
        words(ui, label, 13.5, theme::fg(), true);
        if let Some(d) = description {
            ui.add_space(2.0);
            words(ui, d, 12.0, theme::fg_3(), false);
        }
        if wide > 0.0 {
            ui.add_space(8.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                ui.horizontal_wrapped(|ui| control(ui, w));
            });
        }
        ui.add_space(12.0);
    }
}

/// `text` over as many lines as it takes.
fn words(ui: &mut Ui, text: &str, size: f32, color: egui::Color32, label: bool) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(Txt::new(text, size).weight(if label { weight::MEDIUM } else { weight::REGULAR }).color(color).line_height(size + 6.0).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    ui.painter().galley(r.min, galley, color);
}

/// Six cells for a six-digit code (an authenticator's, an email's): digits only, each popping in as it is typed, the
/// next cell ringed in green while the field has the keys.
fn code_cells(ui: &mut Ui, code: &mut String) -> egui::Response {
    let id = ui.scope_id().with("vrchat-code-cells");
    let (cell, gap, h) = (44.0, 8.0, 50.0);
    let w = 6.0 * cell + 5.0 * gap;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    // The text edit takes the keys (and clicks) over the cells; its own text, caret and selection stay unseen.
    let resp = {
        let mut eu = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("vrchat-code-edit"));
        let v = eu.visuals_mut();
        v.text_cursor.stroke = egui::Stroke::NONE;
        v.selection.bg_fill = egui::Color32::TRANSPARENT;
        v.selection.stroke = egui::Stroke::NONE;
        eu.put(
            rect,
            egui::TextEdit::singleline(code)
                .id(id)
                .frame(egui::Frame::NONE)
                .text_color(egui::Color32::TRANSPARENT)
                .font(theme::font(13.0, weight::REGULAR))
                .char_limit(6)
                .margin(egui::Margin::ZERO)
                .desired_width(w),
        )
    };
    code.retain(|c| c.is_ascii_digit());
    let ctx = ui.ctx().clone();
    let focused = ui.memory(|m| m.has_focus(id));
    let n = code.chars().count();
    let p = ui.painter();
    for i in 0..6 {
        let r = Rect::from_min_size(pos2(rect.left() + i as f32 * (cell + gap), rect.top()), vec2(cell, h));
        let next = focused && i == n.min(5);
        let ring = anim::toggle(&ctx, id.with(("ring", i)), next, Spring::SNAPPY);
        let filled = anim::toggle(&ctx, id.with(("filled", i)), i < n, Spring::SOFT);
        p.rect_filled(r, theme::radius(12.0), theme::mix(theme::ink_750(), theme::ink_700(), filled));
        if ring > 0.01 {
            p.rect_stroke(r, theme::radius(12.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), 0.85 * ring)), egui::StrokeKind::Outside);
        }
        if let Some(c) = code.chars().nth(i) {
            let k = anim::spring_from(&ctx, id.with(("digit", i, c)), [0.55], [1.0], Spring::BOUNCY)[0];
            widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(c.to_string(), 22.0 * k.clamp(0.4, 1.3)).weight(weight::SEMIBOLD));
        } else if next && anim::is_live(&ctx) {
            // A caret that blinks where the next digit goes.
            let t = anim::time(&ctx);
            if (t * 1.6).fract() < 0.6 {
                p.rect_filled(Rect::from_center_size(r.center(), vec2(2.0, 20.0)), theme::radius(1.0), theme::fg_2());
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::Text)
}

/// The signed-in account: picture with a presence ring, name, how it is kept; Sign out on the right.
fn identity(ui: &mut Ui, name: &str, picture: Option<&egui::TextureHandle>, busy: bool, button: bool) -> bool {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 72.0), Sense::hover());
    let p = ui.painter().clone();
    let a = Rect::from_center_size(pos2(row.left() + 28.0, row.center().y), vec2(52.0, 52.0));
    p.circle_stroke(a.center(), 29.0, egui::Stroke::new(2.0, theme::alpha(theme::OK, 0.9)));
    widgets::avatar(&p, a, picture, name);
    let dot = a.center() + vec2(19.0, 19.0);
    p.circle_filled(dot, 7.0, theme::surface_strong());
    p.circle_filled(dot, 5.0, theme::OK);
    let x = a.right() + 18.0;
    widgets::text_truncated(&p, pos2(x, row.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(name, 16.0).weight(weight::SEMIBOLD), w - 220.0);
    widgets::icon(&p, pos2(x + 6.0, row.center().y + 12.0), icons::LOCK_SIMPLE, 12.0, theme::fg_3());
    widgets::text_truncated(
        &p,
        pos2(x + 18.0, row.center().y + 12.0),
        Align2::LEFT_CENTER,
        &Txt::new(tr("Connected · the session stays encrypted on this computer"), 12.0).color(theme::fg_3()),
        w - 240.0,
    );
    if !button {
        return false;
    }
    let b = Button::new(if busy { tr("Signing out…") } else { tr("Sign out") }).icon(icons::SIGN_OUT).variant(Variant::Secondary).size(Size::Sm).enabled(!busy);
    let bw = b.desired_width(ui);
    pressed(b.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.center().y - 16.0), vec2(bw, 32.0))))
}

/// What the form can do now, read from the snapshot before it is drawn.
struct Head {
    /// The member may sign in here ([`blocked`] otherwise).
    offered: bool,
    /// Signed in to Orbiters.
    orbiters: bool,
    busy: bool,
    connecting: bool,
    /// What its heading says under "VRChat account".
    line: String,
}

/// Reads where the sign-in is, and lets go of what was waited for once it came.
fn head(snap: &Snapshot, state: &mut Form) -> Head {
    let status = &snap.vrchat_login;
    // Orbiters being checked or out of reach keeps the card (r20): the VRChat session waits, it is not signed out.
    let orbiters = matches!(snap.account.state, AccountState::SignedIn { .. } | AccountState::Checking { .. } | AccountState::Offline { .. });
    // r21: a saved session being restored shows too, connecting, never as a sign-in form.
    let connecting = status.presence() == crate::controller::vrchat_login::Presence::Connecting && status.methods.is_empty();
    if !(status.allowed || status.waiting || connecting) || !orbiters {
        *state = Form::default();
        // What stands in the way is the row's own title: the card keeps its usual line.
        return Head { offered: false, orbiters, busy: false, connecting, line: tr("Your own account, kept on this computer").into() };
    }
    if status.busy {
        state.saw_busy = true;
    }
    if (state.saw_busy && !status.busy) || (state.pending && state.pending_revision != status.revision) {
        state.pending = false;
        state.saw_busy = false;
    }
    let line = if let (Some(user), Some(through)) = (&status.user, &status.through) {
        tr!("{username}, through {device}", username = user.display_name, device = through.name)
    } else if let Some(user) = &status.user {
        tr!("Signed in as {username}", username = user.display_name)
    } else if let (true, Some(user)) = (status.waiting, &status.known) {
        tr!("{username}, waiting for Orbiters", username = user.display_name)
    } else if let (true, Some(user)) = (connecting, &status.known) {
        tr!("{username}, connecting…", username = user.display_name)
    } else if !status.methods.is_empty() {
        tr("Two-factor authentication: one more step").into()
    } else if status.qr.is_some() {
        tr("Sign in with a QR code").into()
    } else {
        tr("Your own account, kept on this computer").into()
    };
    Head { offered: true, orbiters, busy: status.busy || state.pending, connecting, line }
}

/// The form while it cannot be offered (b1203): what stands in the way, in words, never a button that leads to a website under
/// VRChat's name. Not signed in to Orbiters: the Orbiters sign-in, marked as opening the browser; Orbiters said no: said so; its
/// answer not known yet: asked, with a spinner (it is a yes by default).
fn blocked(ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, lay: Lay, orbiters: bool) {
    use super::sign_in_words as words;
    ui.add_space(6.0);
    if snap.account.state == AccountState::SigningIn {
        super::sharing::working(ui, tr(words::FINISH_IN_BROWSER));
    } else if snap.account.state == AccountState::Unknown {
        // The account not read yet at start: not "signed out", it settles in a moment.
        super::sharing::working(ui, tr(words::CHECKING));
    } else if !orbiters {
        lay.row(ui, tr(words::ORBITERS_FIRST), Some(tr(words::ORBITERS_FIRST_WHY)), 200.0, |ui, _| {
            if Button::new(tr(words::SIGN_IN_ORBITERS)).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(Size::Sm).hint(tr(words::IN_BROWSER)).id_salt("vrchat-orbiters-first").show(ui).clicked() {
                ctl.sign_in();
            }
        });
    } else if snap.vrchat_login.refused {
        lay.row(ui, tr(words::NOT_OPEN), Some(tr(words::NOT_OPEN_WHY)), 0.0, |_, _| {});
    } else {
        super::sharing::working(ui, tr(words::CHECKING));
    }
}

/// Settings' card.
pub fn card(ui: &mut Ui, cx: &Cx, state: &mut Form) {
    let head = head(cx.snap, state);
    section(ui, cx, 2, icons::VIRTUAL_REALITY, tr("VRChat account"), Some(&head.line), |ui| body(ui, &cx.ctl, cx.snap, state, Lay { narrow: false }, &head));
}

/// The form itself, the same in Settings' card and in the window a button grows into.
fn body(ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, state: &mut Form, lay: Lay, head: &Head) {
    use crate::controller::vrchat_login::{Command, Recovery};
    use orbiters_core::vrchat_api::{Secret, TwoFactor};
    let status = &snap.vrchat_login;
    if status.qr.is_none() {
        ui.ctx().data_mut(|d| d.remove::<(String, usize, std::sync::Arc<Vec<bool>>)>(Id::unique("vrchat-login-qr")));
    }
    if !head.offered {
        return blocked(ui, ctl, snap, lay, head.orbiters);
    }
    let (busy, connecting) = (head.busy, head.connecting);
    let mut command = None;
    {
        ui.add_space(6.0);
        if status.waiting {
            state.picture = None;
            ui.add_space(6.0);
            super::sharing::working(ui, tr("Kept on this computer. It comes back by itself once Orbiters answers."));
        } else if connecting {
            state.picture = None;
            ui.add_space(6.0);
            // Sync 1130 S: "Getting your sign-in from <device>…" while another device gives its session.
            super::sharing::working(ui, &status.connecting_from().unwrap_or_else(|| snap.account.connecting().to_string()));
        } else if let Some(user) = status.own_user() {
            if let Some(picture) = &status.picture {
                if state.picture.as_ref().is_none_or(|(id, revision, _)| id != &user.id || *revision != status.revision) {
                    let image = egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba);
                    let texture = ui.ctx().load_texture(format!("vrchat-account-{}", user.id), image, egui::TextureOptions::LINEAR);
                    state.picture = Some((user.id.clone(), status.revision, texture));
                }
            } else {
                state.picture = None;
            }
            if identity(ui, &user.display_name, state.picture.as_ref().map(|(_, _, t)| t), busy, !status.shared) {
                command = Some(Command::SignOut);
            }
            // Sync 1130 S: a session shared with the member's other devices: here only, or everywhere, said plainly.
            if status.shared {
                widgets::separator(ui);
                lay.row(
                    ui,
                    tr("Signed in on your other devices too"),
                    Some(tr("Your devices share this VRChat sign-in. Here only: this device forgets it, the others stay signed in. Everywhere: VRChat ends it, and every device asks you to sign in again.")),
                    300.0,
                    |ui, _| {
                        if Button::new(if busy { tr("Signing out…") } else { tr("Sign out everywhere") }).variant(Variant::Danger).size(Size::Sm).id_salt("vrchat-out-everywhere").enabled(!busy).confirm(ui) {
                            command = Some(Command::SignOutEverywhere { version: status.session });
                        }
                        ui.add_space(8.0);
                        if Button::new(tr("Sign out here only")).icon(icons::SIGN_OUT).variant(Variant::Secondary).size(Size::Sm).id_salt("vrchat-out-here").enabled(!busy).confirm(ui) {
                            command = Some(Command::SignOutHere { version: status.session });
                        }
                    },
                );
            }
        } else {
            state.picture = None;
            // Batch 1239: VRChat through another of the member's computers, or how it could be; signing in here stays below.
            through_row(ui, lay, status, busy, &mut command);
            ui.add_enabled_ui(!busy, |ui| {
                if status.methods.is_empty() {
                    if let Some(qr) = &status.qr {
                        qr_code(ui, lay, qr, &mut command);
                    } else {
                        // Stream V: VRCX keeps a copy here: its sign-in, taken only at this press, said in one sentence what it does.
                        let vrcx = matches!(snap.launcher.source, orbiters_core::launcher::Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, .. });
                        if vrcx {
                            lay.row(
                                ui,
                                tr("Your VRCX sign-in"),
                                Some(tr("N4N0 reads the VRChat sign-in VRCX saved on this computer and keeps its own protected copy. Signing out here leaves VRCX signed in.")),
                                300.0,
                                |ui, _| {
                                    if Button::new(tr("Use my VRCX sign-in")).icon(icons::SIGN_IN).size(Size::Sm).show(ui).clicked() {
                                        command = Some(Command::UseVrcx);
                                    }
                                },
                            );
                            widgets::separator(ui);
                        }
                        lay.row(
                            ui,
                            tr("QR code"),
                            Some(tr("Scan with your phone to sign in without typing your password.")),
                            240.0,
                            |ui, _| {
                                if pressed(Button::new(tr("Sign in with a QR code")).icon(icons::QR_CODE).variant(Variant::Secondary).size(Size::Sm).show(ui)) {
                                    command = Some(Command::StartQr);
                                }
                            },
                        );
                        widgets::separator(ui);
                        lay.row(ui, tr("Username"), Some(tr("Your VRChat login name or email, not your display name.")), 300.0, |ui, w| {
                            let field = widgets::text_field(ui, "vrchat-username", &mut state.username, tr("VRChat username or email"), w, false);
                            if state.focus && state.username.trim().is_empty() {
                                state.focus = false;
                                field.request_focus();
                            }
                        });
                        widgets::separator(ui);
                        let mut enter = false;
                        lay.row(ui, tr("Password"), Some(tr("Sent to VRChat only, never to Orbiters.")), 300.0, |ui, w| {
                            let response = password_field(ui, &mut state.password, w, &mut state.show_password);
                            if std::mem::take(&mut state.focus) {
                                response.request_focus();
                            }
                            enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        });
                        widgets::separator(ui);
                        ui.add_space(14.0);
                        let ready = !state.username.trim().is_empty() && !state.password.is_empty();
                        let note = tr("Instead of Orbiters' shared account: friends, instances and pictures come from yours.");
                        if lay.narrow {
                            words(ui, note, 12.0, theme::fg_3(), false);
                            ui.add_space(12.0);
                        }
                        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                        if !lay.narrow {
                            widgets::icon(ui.painter(), pos2(row.left() + 7.0, row.center().y), icons::SHIELD_CHECK, 14.0, theme::fg_3());
                            widgets::text_truncated(
                                ui.painter(),
                                pos2(row.left() + 22.0, row.center().y),
                                Align2::LEFT_CENTER,
                                &Txt::new(note, 12.0).color(theme::fg_3()),
                                row.width() - 230.0,
                            );
                        }
                        let b = Button::new(if busy { tr("Signing in…") } else { tr("Sign in to VRChat") }).icon(icons::SIGN_IN).variant(Variant::Primary).enabled(ready);
                        let bw = if lay.narrow { row.width() } else { b.desired_width(ui) };
                        if (pressed(b.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.top()), vec2(bw, 40.0)))) || enter) && ready {
                            command = Some(Command::SignIn { username: state.username.clone(), password: Secret(std::mem::take(&mut state.password)) });
                        }
                    }
                } else {
                    let method = state.method.get_or_insert(status.methods[0]);
                    if !status.methods.contains(method) {
                        *method = status.methods[0];
                    }
                    if status.methods.len() > 1 {
                        let before = *method;
                        let options: Vec<_> = status
                            .methods
                            .iter()
                            .map(|m| {
                                SegOption::new(
                                    *m,
                                    match m {
                                        TwoFactor::Totp => tr("Authenticator app"),
                                        TwoFactor::Email => tr("Email"),
                                        TwoFactor::Recovery => tr("Recovery code"),
                                    },
                                )
                            })
                            .collect();
                        widgets::segmented(ui, "vrchat-factor-method", method, &options, false);
                        if *method != before {
                            state.code.clear();
                        }
                        ui.add_space(6.0);
                    }
                    let hint = match method {
                        TwoFactor::Totp => tr("The six digits your authenticator app shows for VRChat now."),
                        TwoFactor::Email => tr("VRChat emailed you six digits: check your inbox and spam folder."),
                        TwoFactor::Recovery => tr("One of the recovery codes you saved when you turned two-factor authentication on."),
                    };
                    let mut enter = false;
                    let six = *method != TwoFactor::Recovery;
                    lay.row(ui, method.label(), Some(hint), if six { 304.0 } else { 300.0 }, |ui, w| {
                        let response = if six {
                            code_cells(ui, &mut state.code)
                        } else {
                            widgets::text_field(ui, "vrchat-factor-code", &mut state.code, "xxxx-xxxx", w, true)
                        };
                        if std::mem::take(&mut state.focus) {
                            response.request_focus();
                        }
                        enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    });
                    widgets::separator(ui);
                    ui.add_space(14.0);
                    let ready = if six { state.code.chars().count() == 6 } else { !state.code.trim().is_empty() };
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                    let verify =
                        Button::new(if busy { tr("Verifying…") } else { tr("Verify and sign in") }).icon(icons::SHIELD_CHECK).variant(Variant::Primary).enabled(ready);
                    let cancel = Button::new(tr("Cancel")).variant(Variant::Ghost);
                    let (vw, cw) = (verify.desired_width(ui), cancel.desired_width(ui));
                    if (pressed(verify.show_at(ui, Rect::from_min_size(pos2(row.right() - vw, row.top()), vec2(vw, 40.0)))) || enter) && ready {
                        command = Some(Command::Verify { method: *method, code: Secret(std::mem::take(&mut state.code)) });
                    }
                    if pressed(cancel.show_at(ui, Rect::from_min_size(pos2(row.right() - vw - 8.0 - cw, row.top()), vec2(cw, 40.0)))) {
                        command = Some(Command::Cancel);
                    }
                }
            });
        }
        if busy && !connecting {
            ui.add_space(12.0);
            super::sharing::working(ui, tr("Waiting for VRChat…"));
        }
        if let Some(error) = &status.error {
            ui.add_space(12.0);
            orbiters_ui::feedback::banner(ui, Id::unique(("vrchat-login-error", error)), widgets::Tone::Danger, error, false);
            let retry = match status.recovery {
                Recovery::Resume => Some((tr("Retry the saved session"), icons::ARROW_CLOCKWISE, Command::Resume)),
                Recovery::RemoveSavedSession => Some((tr("Remove the saved session"), icons::TRASH, Command::SignOut)),
                Recovery::None => None,
            };
            if let Some((label, glyph, retry)) = retry {
                ui.add_space(10.0);
                let b = Button::new(label).icon(glyph).variant(Variant::Secondary).size(Size::Sm).enabled(!busy);
                let bw = b.desired_width(ui);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                if pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
                    command = Some(retry);
                }
            }
        }
        ui.add_space(4.0);
    }
    if let Some(command) = command {
        state.pending = true;
        state.pending_revision = status.revision;
        state.saw_busy = false;
        state.code.clear();
        ctl.vrchat_login(command);
        orbiters_ui::anim::wake(ui.ctx());
    }
}

/// The computer VRChat is used through while nobody is signed in here, or could be.
fn through_row(ui: &mut Ui, lay: Lay, status: &crate::controller::vrchat_login::Status, busy: bool, command: &mut Option<crate::controller::vrchat_login::Command>) {
    use crate::controller::vrchat_login::{Command, ThroughOffer};
    let no_way = |device: &str| tr!("This computer has no direct way to {device}. N4N0 has to run on both, and both have to reach each other directly, for example on the same network. Until then, you can sign in on this computer with the form below.", device = device);
    if let Some(through) = &status.through {
        let hint = if through.live && through.acts() {
            tr("This computer uses VRChat through that one, and your sign-in stays there. To sign in on this computer, use the form below.").to_string()
        } else if through.live && through.acts == crate::controller::vrchat_login::Acts::Unknown {
            tr("Checking the other computer…").to_string()
        } else if through.live {
            tr("This computer shows your VRChat through that one. To send or change something, use that one. To sign in on this computer, use the form below.").to_string()
        } else if matches!(status.through_offer, Some(ThroughOffer::NoWay(_))) {
            no_way(&through.name)
        } else {
            tr!("{device} can't be reached right now.", device = through.name)
        };
        lay.row(ui, &tr!("Through {device}", device = through.name), Some(&hint), 0.0, |_, _| {});
        widgets::separator(ui);
        return;
    }
    match &status.through_offer {
        Some(ThroughOffer::Use(device)) => {
            lay.row(ui, tr("Signed in on another of your computers"), Some(tr("This computer can use VRChat through that one. Your sign-in stays there.")), 300.0, |ui, _| {
                if pressed(Button::new(&tr!("Use VRChat through {device}", device = device)).icon(icons::DESKTOP).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).show(ui)) {
                    *command = Some(Command::UseThrough);
                }
            });
            widgets::separator(ui);
        }
        Some(ThroughOffer::Update(device)) => {
            lay.row(ui, tr("Signed in on another of your computers"), Some(&tr!("Update N4N0 on {device} to use VRChat through it.", device = device)), 0.0, |_, _| {});
            widgets::separator(ui);
        }
        Some(ThroughOffer::NoWay(device)) => {
            lay.row(ui, tr("Signed in on another of your computers"), Some(&no_way(device)), 0.0, |_, _| {});
            widgets::separator(ui);
        }
        None => {}
    }
}

/// VRChat QR code (device authorization) sign-in steps inside the VRChat account card.
fn qr_code(ui: &mut Ui, lay: Lay, qr: &crate::controller::vrchat_login::QrLogin, command: &mut Option<crate::controller::vrchat_login::Command>) {
    use crate::controller::vrchat_login::{Command, QrState};
    match &qr.state {
        QrState::Starting => {
            ui.add_space(6.0);
            super::sharing::working(ui, tr("Getting a QR code from VRChat…"));
            ui.add_space(14.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
            let cancel = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm);
            let cw = cancel.desired_width(ui);
            if pressed(cancel.show_at(ui, Rect::from_min_size(pos2(row.right() - cw, row.top()), vec2(cw, 32.0)))) {
                *command = Some(Command::Cancel);
            }
        }
        QrState::Waiting { url } => {
            let w = ui.available_width();
            let side = 172.0;
            let room = (w - 16.0 - side - 20.0 - 16.0).max(120.0);
            // (On two lines where it is narrow and the language needs them.)
            let heading = ui.painter().layout_job(Txt::new(orbiters_ui::retro::caps(tr("Scan to sign in")), 17.0).weight(weight::SEMIBOLD).line_height(22.0).job(room));
            let more = heading.size().y - 22.0;
            let (rect, _) = ui.allocate_exact_size(vec2(w, more.max(0.0) + if lay.narrow { 236.0 } else { 204.0 }), Sense::hover());
            let p = ui.painter().clone();
            widgets::frame(&p, rect, 16.0, theme::surface_soft());
            let card = Rect::from_min_size(pos2(rect.left() + 16.0, rect.center().y - side * 0.5), vec2(side, side));
            // (Black on white whatever the theme: a camera reads it.)
            orbiters_ui::retro::keep(&p, card);
            p.rect_filled(card, theme::radius(12.0), egui::Color32::WHITE);
            let id = Id::unique("vrchat-login-qr");
            let kept: Option<(String, usize, std::sync::Arc<Vec<bool>>)> = ui.ctx().data(|d| d.get_temp(id));
            let (n, dark) = match kept {
                Some((cached_url, n, dark)) if cached_url == *url => (n, dark),
                _ => {
                    let (n, dark) = match qrcode::QrCode::new(url.as_bytes()) {
                        Ok(code) => (code.width(), code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect()),
                        Err(_) => (0, Vec::new()),
                    };
                    let dark = std::sync::Arc::new(dark);
                    ui.ctx().data_mut(|d| d.insert_temp(id, (url.clone(), n, dark.clone())));
                    (n, dark)
                }
            };
            if n > 0 {
                let inner = card.shrink(12.0);
                let module = inner.width() / n as f32;
                for (i, _) in dark.iter().enumerate().filter(|(_, d)| **d) {
                    let (gx, gy) = ((i % n) as f32, (i / n) as f32);
                    p.rect_filled(
                        Rect::from_min_size(pos2(inner.left() + gx * module, inner.top() + gy * module), vec2(module + 0.35, module + 0.35)),
                        0.0,
                        egui::Color32::BLACK,
                    );
                }
            }
            let x = card.right() + 20.0;
            p.galley(pos2(x, rect.top() + 23.0), heading, theme::fg());
            let job = Txt::new(tr("Scan with a phone signed in to VRChat, then approve the sign-in."), 13.0).color(theme::fg_2()).line_height(19.0).job(room);
            let g = p.layout_job(job);
            p.galley(pos2(x, rect.top() + 54.0 + more.max(0.0)), g, theme::fg_2());

            let status_y = rect.bottom() - if lay.narrow { 84.0 } else { 68.0 };
            let waiting_text = match qr.expires_at {
                Some(exp) => {
                    let rem = if exp > 1_000_000_000 {
                        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                        let rem = (exp - since.as_secs() as i64).max(0);
                        // The countdown's own need: one frame when the shown second changes (the spinner beside it
                        // rests once the window is left alone, and "expires in" must not stop with it).
                        if rem > 0 && anim::is_live(ui.ctx()) {
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1).saturating_sub(std::time::Duration::from_nanos(u64::from(since.subsec_nanos()))));
                        }
                        rem
                    } else {
                        exp.max(0)
                    };
                    let time = format!("{}:{:02}", rem / 60, rem % 60);
                    tr!("Waiting for approval · expires in {time}", time = time)
                }
                None => tr("Waiting for approval…").to_string(),
            };
            orbiters_ui::feedback::spinner(&p, pos2(x + 7.0, status_y), 6.5, 2.0, theme::accent());
            // (On two lines where it is narrow, the spinner beside the first.)
            let galley = p.layout_job(Txt::new(waiting_text, 12.5).color(theme::fg_3()).line_height(17.0).job(room - 22.0));
            p.galley(pos2(x + 22.0, status_y - 8.5), galley, theme::fg_3());

            let back = Button::new(tr("Use password instead")).variant(Variant::Ghost).size(Size::Sm);
            let bw = back.desired_width(ui).min(room);
            if pressed(back.show_at(ui, Rect::from_min_size(pos2(x, rect.bottom() - 44.0), vec2(bw, 32.0)))) {
                *command = Some(Command::Cancel);
            }
        }
        QrState::Expired => {
            ui.add_space(6.0);
            orbiters_ui::feedback::banner(ui, Id::unique("vrchat-qr-expired"), widgets::Tone::Warn, tr("That QR code expired before it was approved."), false);
            ui.add_space(12.0);
            qr_retry_row(ui, tr("Get a new QR code"), command);
        }
        QrState::Denied => {
            ui.add_space(6.0);
            orbiters_ui::feedback::banner(ui, Id::unique("vrchat-qr-denied"), widgets::Tone::Danger, tr("The QR code sign-in was declined."), false);
            ui.add_space(12.0);
            qr_retry_row(ui, tr("Try again"), command);
        }
        QrState::Failed(msg) => {
            ui.add_space(6.0);
            orbiters_ui::feedback::banner(ui, Id::unique(("vrchat-qr-failed", msg)), widgets::Tone::Danger, msg, false);
            ui.add_space(12.0);
            qr_retry_row(ui, tr("Try again"), command);
        }
    }
}

fn qr_retry_row(ui: &mut Ui, retry_label: &str, command: &mut Option<crate::controller::vrchat_login::Command>) {
    use crate::controller::vrchat_login::Command;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let retry = Button::new(retry_label).icon(icons::ARROW_CLOCKWISE).variant(Variant::Primary);
    let back = Button::new(tr("Use password instead")).variant(Variant::Ghost);
    let (rw, bw) = (retry.desired_width(ui), back.desired_width(ui));
    if pressed(retry.show_at(ui, Rect::from_min_size(pos2(row.right() - rw, row.top()), vec2(rw, 40.0)))) {
        *command = Some(Command::StartQr);
    }
    if pressed(back.show_at(ui, Rect::from_min_size(pos2(row.right() - rw - 8.0 - bw, row.top()), vec2(bw, 40.0)))) {
        *command = Some(Command::Cancel);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The window.

const WINDOW_W: f32 = 452.0;
/// About as tall as the whole form, before it was drawn once.
const WINDOW_TALL: f32 = 600.0;

/// The form in a window grown out of the button that asked for it.
#[derive(Default)]
pub struct Window {
    grown: Option<Grown>,
    form: Form,
    /// VRChat was used through another computer as it opened.
    through: bool,
    /// VRChat asked for its second step last frame.
    second: bool,
}

/// What the press of a "Sign in" does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// The window grows out of the button, or goes back into it.
    Here,
    /// Somebody is signed in on this computer: Settings, where the account is.
    Settings,
}

impl Window {
    /// "Sign in" was pressed, on the control at `anchor`.
    pub fn pressed(&mut self, snap: &Snapshot, anchor: Rect) -> Press {
        if let Some(grown) = self.grown.as_mut().filter(|g| g.is_open()) {
            grown.close();
            return Press::Here;
        }
        if snap.vrchat_login.own_user().is_some() {
            return Press::Settings;
        }
        self.grown = Some(Grown::new(Id::unique("vrchat-sign-in-window"), anchor, WINDOW_W, WINDOW_TALL));
        self.through = snap.vrchat_login.through.is_some();
        self.second = !snap.vrchat_login.methods.is_empty();
        self.form.focus = true;
        Press::Here
    }

    /// Screenshots: a made-up person's name and password typed.
    pub fn stand_in_typed(&mut self) {
        self.form = Form::made_up();
    }

    /// Whether anything secret is still in it (tests).
    #[cfg(test)]
    pub fn holds_a_secret(&self) -> bool {
        !self.form.password.is_empty() || !self.form.code.is_empty()
    }

    /// Draws it while it is there. It closes by itself once somebody is signed in, and what is secret in it goes as it closes.
    pub fn show(&mut self, ctx: &egui::Context, ctl: &Ctl, snap: &Snapshot) {
        let Some(grown) = self.grown.as_mut() else { return };
        let status = &snap.vrchat_login;
        if grown.is_open() {
            let user = status.own_user().or(status.user.as_ref().filter(|_| !self.through && status.through.is_some()));
            if let Some(user) = user {
                grown.close();
                orbiters_ui::toast::post(ctx, orbiters_ui::toast::Kind::Success, orbiters_i18n::tr!("Signed in as {username}", username = user.display_name));
            }
            // VRChat's second step: its field takes the keys as it comes.
            let second = !status.methods.is_empty();
            self.form.focus |= second && !self.second;
            self.second = second;
        }
        if !grown.is_open() {
            self.form.forget();
        }
        let head = head(snap, &mut self.form);
        // In the middle of a sign-in, a press beside it does not lose the step it is at.
        let keeps = head.busy || !status.methods.is_empty() || status.qr.is_some();
        let form = &mut self.form;
        let mut close = false;
        let there = grown.show(ctx, keeps, |ui| {
            let w = ui.available_width();
            let top = ui.cursor().min;
            ui.scope(|ui| {
                ui.set_max_width(w - 40.0);
                widgets::section_header(ui, icons::VIRTUAL_REALITY, tr("VRChat account"), Some(&head.line));
            });
            let at = Rect::from_min_size(pos2(top.x + w - 32.0, top.y + 2.0), vec2(32.0, 32.0));
            close = widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(32.0, 15.0).id_salt("vrchat-sign-in-close").show_at(ui, at));
            ui.add_space(4.0);
            body(ui, ctl, snap, form, Lay { narrow: true }, &head);
        });
        if close {
            grown.close();
            anim::wake(ctx);
        }
        if !grown.is_open() {
            self.form.forget();
        }
        if !there {
            self.grown = None;
        }
    }
}
