use crate::backend::{self, Confirmation, Event, Settings};
use eframe::egui::{self, Frame, *};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const BASE: Color32 = Color32::from_gray(10);
const CARD: Color32 = Color32::from_gray(23);
const INPUT: Color32 = Color32::from_gray(35);
const LINE: Color32 = Color32::from_gray(51);
const INK: Color32 = Color32::from_gray(240);
const SUB: Color32 = Color32::from_gray(171);
const ERROR: Color32 = Color32::from_rgb(255, 155, 148);
// Vsync is off, so the frame rate has to be capped by the app itself.
const FRAME: Duration = Duration::from_millis(16);

fn configure(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    for (name, file) in [
        ("regular", "segoeui.ttf"),
        ("medium", "seguisb.ttf"),
        ("symbols", "segmdl2.ttf"),
    ] {
        if let Ok(bytes) = fs::read(backend::system().join("Fonts").join(file)) {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .insert(0, name.into());
        }
    }
    let mut normal = fonts.families[&FontFamily::Proportional].clone();
    normal.sort_by_key(|s| match s.as_str() {
        "regular" => 0,
        "symbols" => 2,
        _ => 1,
    });
    let mut medium = normal.clone();
    medium.sort_by_key(|s| s != "medium");
    fonts
        .families
        .insert(FontFamily::Name("medium".into()), medium);
    fonts.families.insert(FontFamily::Proportional, normal);
    ctx.set_fonts(fonts);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.style_mut(|s| {
        s.visuals = Visuals::dark();
        s.spacing.item_spacing = vec2(0., 0.);
        s.spacing.button_padding = vec2(10., 5.);
        s.spacing.interact_size = vec2(26., 20.);
        s.visuals.extreme_bg_color = INPUT;
        s.visuals.selection.bg_fill = Color32::from_rgb(60, 79, 119);
        s.visuals.selection.stroke = Stroke::new(1_f32, Color32::from_gray(150));
        s.visuals.text_cursor.stroke = Stroke::new(1.3_f32, INK);
        s.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, INK);
        s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, LINE);
        let w = &mut s.visuals.widgets;
        for (style, bg, border) in [
            (&mut w.inactive, 35, 57),
            (&mut w.hovered, 48, 85),
            (&mut w.active, 58, 125),
        ] {
            style.bg_fill = INPUT;
            style.weak_bg_fill = Color32::from_gray(bg);
            style.bg_stroke = Stroke::new(1_f32, Color32::from_gray(border));
            style.fg_stroke = Stroke::new(1_f32, INK);
            style.corner_radius = CornerRadius::same(6);
            style.expansion = 0.;
        }
        s.visuals.button_frame = true;
        s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        s.animation_time = 0.08;
    });
}

fn medium(text: &str, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, FontFamily::Name("medium".into())))
}
fn row<R>(ui: &mut Ui, height: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        Layout::left_to_right(Align::Center),
        f,
    )
    .inner
}
fn field(
    ui: &mut Ui,
    id: usize,
    label: &str,
    hint: &str,
    value: &mut String,
    width: f32,
    focus: bool,
) -> Response {
    ui.allocate_ui_with_layout(vec2(width, 60.), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        ui.label(medium(label, 13.).color(Color32::from_gray(206)));
        ui.add_space(6.);
        let response = ui.add(
            TextEdit::singleline(value)
                .id_salt(id)
                .hint_text(hint)
                .font(FontId::proportional(14.))
                .text_color(INK)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 4))
                .min_size(vec2(width, 36.))
                .vertical_align(Align::Center)
                .char_limit(if id == 0 {
                    253
                } else if id == 1 {
                    64
                } else {
                    5
                }),
        );
        if focus {
            response.request_focus();
        }
        response
    })
    .inner
}

fn primary(ui: &mut Ui, label: &str, danger: bool) -> Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (style, normal, red) in [
            (&mut w.inactive, 235, [249, 155, 148]),
            (&mut w.hovered, 255, [255, 180, 171]),
            (&mut w.active, 199, [225, 130, 123]),
        ] {
            style.weak_bg_fill = if danger {
                Color32::from_rgb(red[0], red[1], red[2])
            } else {
                Color32::from_gray(normal)
            };
            style.bg_stroke = Stroke::NONE;
            style.fg_stroke = Stroke::new(1_f32, BASE);
        }
        ui.add_sized(
            vec2(ui.available_width(), 38.),
            Button::new(medium(label, 14.).color(BASE)).corner_radius(7),
        )
    })
    .inner
}
// egui's Spinner repaints without any pause, this one asks for about 30 FPS.
fn spinner(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.), Sense::hover());
    let time = ui.input(|i| i.time);
    let points = (0..=20)
        .map(|i| {
            let angle = (time * std::f64::consts::TAU + f64::from(i) * 0.2) as f32;
            rect.center() + 5. * vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter()
        .add(Shape::line(points, Stroke::new(2_f32, SUB)));
    ui.ctx().request_repaint_after(Duration::from_millis(50));
}
fn close(ctx: &Context) {
    ctx.send_viewport_cmd(ViewportCommand::Close);
}

pub struct Installer {
    confirmation: Option<Confirmation>,
    fields: [String; 4],
    focus: bool,
    remove: bool,
    work: Option<Receiver<Event>>,
    status: String,
    error: bool,
    profile: Option<PathBuf>,
    last_frame: Instant,
}

impl Installer {
    pub fn new(ctx: &Context) -> Self {
        configure(ctx);
        Self {
            confirmation: None,
            fields: ["", "root", "22", "51820"].map(str::to_owned),
            focus: true,
            remove: false,
            work: None,
            status: String::new(),
            error: false,
            profile: None,
            last_frame: Instant::now(),
        }
    }
    fn tabs(&mut self, ui: &mut Ui) {
        row(ui, 46., |ui| {
            ui.add_space(10.);
            ui.add_enabled_ui(self.work.is_none(), |ui| {
                for (remove, label) in [(false, "\u{e896}  Install"), (true, "\u{e74d}  Uninstall")]
                {
                    let active = self.remove == remove;
                    ui.visuals_mut().widgets.inactive.weak_bg_fill =
                        if active { Color32::from_gray(49) } else { CARD };
                    let btn = Button::new(medium(label, 13.).color(if active { INK } else { SUB }))
                        .min_size(vec2(0., 29.))
                        .stroke(Stroke::NONE);
                    if ui.add(btn).clicked() && (!active || self.profile.is_some()) {
                        self.remove = remove;
                        self.profile = None;
                        self.status.clear();
                        self.error = false;
                        self.focus = true;
                    }
                    ui.add_space(4.);
                }
            });
        });
        ui.separator();
    }
    fn start(&mut self, ctx: &Context) {
        let cfg = match Settings::parse(self.fields.clone(), self.remove) {
            Ok(cfg) => cfg,
            Err(message) => {
                self.status = message;
                self.error = true;
                return;
            }
        };
        self.error = false;
        self.status = "Preparing setup".into();
        let (tx, rx) = mpsc::channel();
        self.work = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = backend::install(cfg, &tx);
            let _ = tx.send(Event::Done(result));
            ctx.request_repaint();
        });
    }
    fn events(&mut self) {
        while let Some(rx) = &self.work {
            match rx.try_recv() {
                Ok(Event::Status(msg)) => self.status = msg,
                Ok(Event::Confirm(dialog)) => {
                    self.focus = dialog.secret.is_some();
                    self.confirmation = Some(dialog);
                    break;
                }
                Ok(Event::Done(result)) => {
                    self.work = None;
                    self.error = result.as_ref().is_err_and(|msg| !msg.is_empty());
                    self.status = match result {
                        Ok(Some(file)) => {
                            self.profile = Some(file);
                            format!("Allow UDP {} in your provider firewall", self.fields[3])
                        }
                        Ok(None) => {
                            "VPN removed, close the UDP port in your provider firewall".into()
                        }
                        Err(msg) => msg,
                    };
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.work = None;
                    self.error = true;
                    self.status = "Setup stopped unexpectedly".into();
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
    }
    fn confirmation(&mut self, ui: &mut Ui) {
        let dialog = self.confirmation.as_mut().unwrap();
        let mut answer = None;
        Frame::new().inner_margin(20).show(ui, |ui| {
            ui.add_space(8.);
            ui.label(medium(dialog.title, 19.).color(INK));
            ui.add_space(14.);
            let mut enter = false;
            if let Some(secret) = &mut dialog.secret {
                ui.add(Label::new(RichText::new(&dialog.text).size(13.).color(SUB)).truncate());
                ui.add_space(10.);
                let edit = ui.add(
                    TextEdit::singleline(secret)
                        .password(true)
                        .hint_text("Password or passphrase")
                        .margin(Margin::symmetric(10, 8))
                        .desired_width(f32::INFINITY)
                        .font(FontId::proportional(14.)),
                );
                if self.focus {
                    edit.request_focus();
                    self.focus = false;
                }
                enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            } else {
                ScrollArea::vertical()
                    .max_height(ui.available_height() - 52.)
                    .show(ui, |ui| {
                        ui.label(RichText::new(&dialog.text).size(14.).color(SUB));
                    });
            }
            ui.add_space((ui.available_height() - 38.).max(12.));
            row(ui, 38., |ui| {
                let width = (ui.available_width() - 10.) / 2.;
                if ui
                    .add_sized(vec2(width, 38.), Button::new(medium("Cancel", 14.)))
                    .clicked()
                {
                    answer = Some(false);
                }
                ui.add_space(10.);
                let danger = matches!(dialog.action, "Uninstall" | "Delete files" | "Regenerate");
                if primary(ui, dialog.action, danger).clicked() || enter {
                    answer = Some(true);
                }
            });
        });
        if let Some(value) = answer {
            let dialog = self.confirmation.take().unwrap();
            let _ = dialog
                .reply
                .send(value.then(|| dialog.secret.unwrap_or_else(|| "yes".into())));
            ui.ctx().request_repaint();
        }
    }
    fn inputs(&mut self, ui: &mut Ui) -> bool {
        let width = ui.available_width();
        let mut submit = false;
        for (index, left, right, label, hint, port) in [
            (0, 0, 2, "Server address", "IPv4 or hostname", "SSH port"),
            (1, 1, 3, "SSH username", "Username", "UDP port"),
        ] {
            if index > 0 {
                ui.add_space(12.);
            }
            let single = self.remove && index == 1;
            row(ui, 60., |ui| {
                let mut responses = vec![field(
                    ui,
                    left,
                    label,
                    hint,
                    &mut self.fields[left],
                    if single { width } else { width - 116. },
                    self.focus && index == 0,
                )];
                if !single {
                    ui.add_space(12.);
                    responses.push(field(
                        ui,
                        right,
                        port,
                        "Port",
                        &mut self.fields[right],
                        104.,
                        false,
                    ));
                }
                for r in responses {
                    if r.changed() {
                        self.status.clear();
                        self.error = false;
                    }
                    submit |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                }
            });
        }
        self.focus = false;
        submit
    }
    fn file_card(&self, ui: &mut Ui, path: &PathBuf) {
        ui.label(medium("Your profile is ready", 18.).color(INK));
        ui.add_space(5.);
        ui.label(
            RichText::new("Keep this file private because it contains your VPN key")
                .size(13.)
                .color(SUB),
        );
        ui.add_space(15.);
        Frame::new()
            .fill(INPUT)
            .stroke(Stroke::new(1_f32, LINE))
            .corner_radius(7)
            .inner_margin(10)
            .show(ui, |ui| {
                row(ui, 29., |ui| {
                    ui.label(medium(&path.file_name().unwrap().to_string_lossy(), 14.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Show file").clicked() {
                            let _ = Command::new(backend::system().join("explorer.exe"))
                                .arg("/select,")
                                .arg(path)
                                .spawn();
                        }
                    });
                });
                ui.add(
                    Label::new(
                        RichText::new(path.parent().unwrap().to_string_lossy())
                            .color(SUB)
                            .size(12.),
                    )
                    .truncate(),
                );
            });
    }
    fn message(&self, ui: &mut Ui) {
        row(ui, 50., |ui| {
            if self.work.is_some() {
                spinner(ui);
            } else {
                ui.label(
                    RichText::new(if self.error { "\u{e7ba}" } else { "\u{e946}" })
                        .size(14.)
                        .color(if self.error { ERROR } else { SUB }),
                );
            }
            ui.add_space(8.);
            let msg = if !self.status.is_empty() {
                self.status.trim_end_matches(['.', '…'])
            } else if self.remove {
                "Disconnect before removing the server keys"
            } else {
                "Use root or a sudo account on Debian or Ubuntu"
            };
            ui.add(
                Label::new(RichText::new(msg).size(13.).color(if self.error {
                    ERROR
                } else {
                    SUB
                }))
                .truncate(),
            );
        });
    }
    fn setup(&mut self, ui: &mut Ui) {
        self.tabs(ui);
        Frame::new().inner_margin(18).show(ui, |ui| {
            let busy = self.work.is_some();
            let mut enter = false;
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 132.),
                Layout::top_down(Align::Min),
                |ui| {
                    if let Some(file) = &self.profile {
                        self.file_card(ui, file);
                    } else {
                        enter = ui.add_enabled_ui(!busy, |ui| self.inputs(ui)).inner;
                    }
                },
            );
            self.message(ui);
            let label = if busy {
                "Working"
            } else if self.profile.is_some() {
                "Done"
            } else if self.remove {
                "Uninstall VPN"
            } else {
                "Install VPN"
            };
            let click = ui
                .add_enabled_ui(!busy, |ui| primary(ui, label, self.remove).clicked())
                .inner;
            if (click || enter) && !busy {
                if self.profile.is_some() {
                    close(ui.ctx());
                } else {
                    self.start(ui.ctx());
                }
            }
        });
    }
}
impl Installer {
    fn screen(&mut self, ctx: &Context) {
        self.events();
        let (fullscreen, toggle, escape) = ctx.input(|input| {
            let pressed = |key| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { key: k, pressed: true, repeat: false, modifiers, .. }
                            if *k == key && modifiers.is_none()
                    )
                })
            };
            (
                input.viewport().fullscreen.unwrap_or(false),
                pressed(Key::F11),
                pressed(Key::Escape),
            )
        });
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing && self.confirmation.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            let _ = self.confirmation.take().unwrap().reply.send(None);
        } else if toggle || (fullscreen && escape) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
        } else if escape && self.confirmation.is_some() {
            let _ = self.confirmation.take().unwrap().reply.send(None);
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BASE).inner_margin(10))
            .show(ctx, |ui| {
                let available = ui.available_rect_before_wrap();
                let limit = if let Some(dialog) = &self.confirmation {
                    vec2(
                        440.,
                        if dialog.action == "Trust host" {
                            310.
                        } else {
                            205.
                        },
                    )
                } else {
                    vec2(560., 310.)
                };
                let area = Rect::from_center_size(available.center(), available.size().min(limit));
                ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                    Frame::new()
                        .fill(CARD)
                        .stroke(Stroke::new(1_f32, Color32::from_gray(39)))
                        .corner_radius(10)
                        .show(ui, |ui| {
                            ui.set_min_size(ui.available_size());
                            if self.confirmation.is_some() {
                                self.confirmation(ui);
                            } else {
                                self.setup(ui);
                            }
                        });
                });
            });
    }
}
impl eframe::App for Installer {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        // Mouse movement alone can trigger hundreds of redraws a second.
        thread::sleep(FRAME.saturating_sub(self.last_frame.elapsed()));
        self.last_frame = Instant::now();
        self.screen(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event as Input;

    fn frame(ctx: &Context, app: &mut Installer, events: Vec<Input>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., 330.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| app.screen(ctx));
    }

    fn click(ctx: &Context, app: &mut Installer, pos: Pos2) {
        for pressed in [true, false] {
            frame(
                ctx,
                app,
                vec![
                    Input::PointerMoved(pos),
                    Input::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }

    fn select_paste(ctx: &Context, app: &mut Installer, text: &str) {
        frame(
            ctx,
            app,
            vec![
                Input::Key {
                    key: Key::A,
                    physical_key: Some(Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                },
                Input::Paste(text.into()),
            ],
        );
    }

    #[test]
    fn fullscreen_shortcuts() {
        let ctx = Context::default();
        let mut app = Installer::new(&ctx);
        for (fullscreen, key, repeat, expected) in [
            (false, Key::F11, false, Some(true)),
            (true, Key::F11, true, None),
            (true, Key::F11, false, Some(false)),
            (true, Key::Escape, false, Some(false)),
        ] {
            let mut input = RawInput::default();
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .fullscreen = Some(fullscreen);
            input.events.push(Input::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            });
            if !repeat {
                input.events.insert(
                    0,
                    Input::Key {
                        key,
                        physical_key: Some(key),
                        pressed: false,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    },
                );
            }
            let output = ctx.run(input, |ctx| app.screen(ctx));
            let commands = &output.viewport_output[&ViewportId::ROOT].commands;
            assert!(!commands.contains(&ViewportCommand::Close));
            assert_eq!(
                commands.iter().find_map(|cmd| match cmd {
                    ViewportCommand::Fullscreen(value) => Some(*value),
                    _ => None,
                }),
                expected
            );
        }
    }

    #[test]
    fn password_dialog_closes_once() {
        for action in ["close", "escape", "cancel", "submit"] {
            let ctx = Context::default();
            let mut app = Installer::new(&ctx);
            let (reply, result) = mpsc::channel();
            app.confirmation = Some(Confirmation {
                title: "SSH authentication",
                text: "Password".into(),
                action: "Continue",
                secret: Some(String::new()),
                reply,
            });
            frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![Input::Text("sample".into())]);
            match action {
                "close" => {
                    let mut raw = RawInput::default();
                    raw.viewports
                        .get_mut(&ViewportId::ROOT)
                        .unwrap()
                        .events
                        .push(ViewportEvent::Close);
                    let out = ctx.run(raw, |ctx| app.screen(ctx));
                    assert!(out.viewport_output[&ViewportId::ROOT]
                        .commands
                        .contains(&ViewportCommand::CancelClose));
                }
                "escape" => frame(
                    &ctx,
                    &mut app,
                    vec![Input::Key {
                        key: Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                ),
                "cancel" => click(&ctx, &mut app, pos2(120., 226.)),
                _ => click(&ctx, &mut app, pos2(320., 226.)),
            }
            frame(&ctx, &mut app, vec![]);
            assert!(app.confirmation.is_none(), "{action}");
            assert_eq!(
                result.try_recv(),
                Ok((action == "submit").then(|| "sample".into()))
            );
        }
    }

    #[test]
    fn uninstall_confirmation_choices() {
        let ctx = Context::default();
        let mut app = Installer::new(&ctx);
        for (x, expected) in [(120., false), (320., true)] {
            let (reply, result) = mpsc::channel();
            app.confirmation = Some(Confirmation {
                title: "Uninstall VPN?",
                text: "Remove the VPN and its keys from vpn.example.org?\nThis restores the original IPv4 forwarding setting".into(),
                action: "Uninstall",
                secret: None,
                reply,
            });
            frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![]);
            click(&ctx, &mut app, pos2(x, 226.));
            assert_eq!(result.try_recv(), Ok(expected.then(|| "yes".into())));
            assert!(app.confirmation.is_none());
        }
    }

    #[test]
    fn controls_and_mode_switch() {
        let ctx = Context::default();
        let mut app = Installer::new(&ctx);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        click(&ctx, &mut app, pos2(220., 277.));
        assert!(app.error && app.work.is_none());
        for (index, x, y, text) in [
            (0, 90., 121., "vpn.example.org"),
            (2, 360., 121., "2222"),
            (1, 90., 190., "ubuntu"),
            (3, 360., 190., "43210"),
        ] {
            click(&ctx, &mut app, pos2(x, y));
            select_paste(&ctx, &mut app, text);
            assert_eq!(app.fields[index], text);
        }
        click(&ctx, &mut app, pos2(150., 34.));
        assert!(app.remove);
        click(&ctx, &mut app, pos2(56., 34.));
        assert!(!app.remove);
        assert_eq!(app.fields[3], "43210");
    }
}
