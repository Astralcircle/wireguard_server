use crate::backend::{self, Confirmation, Device, Event, Mode, Request, Settings};
use eframe::egui::{self, Frame, *};
use qrcode::{Color, QrCode};
use std::{
	fs,
	path::PathBuf,
	sync::mpsc::{self, Receiver, Sender},
	thread,
	time::Duration,
};

const BASE: Color32 = Color32::from_gray(10);
const CARD: Color32 = Color32::from_gray(23);
const INPUT: Color32 = Color32::from_gray(35);
const LINE: Color32 = Color32::from_gray(51);
const INK: Color32 = Color32::from_gray(240);
const SUB: Color32 = Color32::from_gray(171);
const ERROR: Color32 = Color32::from_rgb(255, 155, 148);
const DEVICE_MESSAGE: f32 = 46.;
const ROW_PADDING: f32 = 5.;
const ROW_HEIGHT: f32 = 42.;
const PROFILE_COLORS: [Color32; 6] = [
	Color32::from_rgb(127, 174, 224),
	Color32::from_rgb(111, 192, 166),
	Color32::from_rgb(193, 157, 224),
	Color32::from_rgb(224, 179, 120),
	Color32::from_rgb(119, 191, 209),
	Color32::from_rgb(218, 147, 171),
];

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
		let scroll = &mut s.spacing.scroll;
		scroll.bar_width = 4.;
		scroll.floating_width = scroll.bar_width;
		scroll.active_background_opacity = 0.;
		scroll.interact_background_opacity = 0.;
		scroll.dormant_handle_opacity = 0.3;
		scroll.active_handle_opacity = 0.45;
		scroll.interact_handle_opacity = 0.65;
		s.visuals.extreme_bg_color = INPUT;
		s.visuals.selection.bg_fill = Color32::from_rgb(60, 79, 119);
		s.visuals.selection.stroke = Stroke::new(1_f32, Color32::from_gray(150));
		// A steady caret lets focused fields sleep until the next input event.
		s.visuals.text_cursor.blink = false;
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

fn profile_row(ui: &mut Ui, device: &Device, first: bool) {
	let rect = ui.max_rect();
	let highlight = rect.expand2(vec2(ROW_PADDING, 0.)).shrink2(vec2(0., 4.));
	if !first
		&& ui
			.clip_rect()
			.shrink(ROW_PADDING)
			.contains(rect.center_top())
	{
		ui.painter().hline(
			highlight.x_range(),
			rect.top(),
			Stroke::new(1_f32, Color32::from_gray(57)),
		);
	}
	if ui.is_enabled() && ui.rect_contains_pointer(highlight) {
		ui.painter()
			.rect_filled(highlight, 5, Color32::from_gray(42));
	}
	let accent = PROFILE_COLORS[(device.number as usize - 2) % PROFILE_COLORS.len()];
	let (bar, _) = ui.allocate_exact_size(vec2(3., 18.), Sense::hover());
	ui.painter().rect_filled(bar, 2, accent);
	ui.add_space(9.);
	let width = (ui.available_width() - 258.).clamp(60., 164.);
	ui.allocate_ui(vec2(width, 20.), |ui| {
		ui.set_width(width);
		ui.add(Label::new(medium(&device.name, 14.)).truncate());
	});
	ui.add_space(16.);
	ui.label(
		RichText::new(format!("10.77.31.{}", device.number))
			.size(13.)
			.color(SUB),
	);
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
				} else if id == 4 {
					15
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
// egui's Spinner repaints without any pause, this one asks for about 60 FPS.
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
	// egui subtracts the predicted frame time from the requested delay.
	let lead = ui.input(|i| i.predicted_dt);
	ui.ctx()
		.request_repaint_after(Duration::from_secs_f32(lead + 1. / 60.));
}
enum Export {
	Save(PathBuf),
	Qr(String),
}

enum Page {
	List,
	Add(String),
	Revoke(Device),
	Qr(String, TextureHandle),
}

fn qr_texture(ctx: &Context, profile: &str) -> Result<TextureHandle, String> {
	let code = QrCode::new(profile.as_bytes()).map_err(|_| "Profile too large for QR")?;
	let side = code.width() + 8;
	let mut image = ColorImage::new([side, side], Color32::WHITE);
	// Keep square modules and a four-module quiet zone at every display scale.
	for y in 0..code.width() {
		let shade = (y * 22 / (code.width() - 1)) as u8;
		let ink = Color32::from_rgb(12 + shade / 2, 18 + shade, 29 + shade * 2);
		for x in 0..code.width() {
			if code[(x, y)] == Color::Dark {
				image[(x + 4, y + 4)] = ink;
			}
		}
	}
	Ok(ctx.load_texture("private QR", image, TextureOptions::NEAREST))
}

struct Session {
	events: Receiver<Event>,
	requests: Sender<Request>,
}

pub struct Installer {
	confirmation: Option<Confirmation>,
	fields: [String; 4],
	focus: bool,
	mode: Mode,
	session: Option<Session>,
	busy: bool,
	devices: Option<Vec<Device>>,
	page: Page,
	export: Option<Export>,
	status: String,
	error: bool,
}

impl Installer {
	pub fn new(ctx: &Context) -> Self {
		configure(ctx);
		Self {
			confirmation: None,
			fields: ["", "root", "22", "51820"].map(str::to_owned),
			focus: true,
			mode: Mode::Install,
			session: None,
			busy: false,
			devices: None,
			page: Page::List,
			export: None,
			status: String::new(),
			error: false,
		}
	}
	fn reset(&mut self) {
		self.session = None;
		self.devices = None;
		self.export = None;
		self.busy = false;
		self.page = Page::List;
		self.status.clear();
		self.error = false;
		self.focus = true;
	}
	fn fail(&mut self, message: String) {
		self.busy = false;
		self.export = None;
		self.error = !message.is_empty();
		self.status = message;
	}
	fn tabs(&mut self, ui: &mut Ui) {
		row(ui, 46., |ui| {
			ui.set_min_height(46.);
			let tabs = [
				(Mode::Install, "\u{e896}  Install"),
				(Mode::Devices, "\u{e772}  Devices"),
				(Mode::Uninstall, "\u{e74d}  Uninstall"),
			];
			let inset = 8.;
			let gap = 4.;
			let count = tabs.len() as f32;
			let width = (ui.available_width() - 2. * inset - gap * (count - 1.)) / count;
			ui.add_space(inset);
			ui.add_enabled_ui(!self.busy, |ui| {
				ui.spacing_mut().item_spacing.x = gap;
				for (mode, label) in tabs {
					let active = self.mode == mode;
					ui.visuals_mut().widgets.inactive.weak_bg_fill =
						if active { Color32::from_gray(49) } else { CARD };
					let btn = Button::new(medium(label, 13.).color(if active { INK } else { SUB }))
						.stroke(Stroke::NONE);
					if ui.add_sized(vec2(width, 31.), btn).clicked() && !active {
						self.mode = mode;
						self.reset();
						ui.ctx().request_discard("tab changed");
					}
				}
			});
		});
		ui.separator();
	}
	fn start(&mut self, ctx: &Context) {
		let cfg = match Settings::parse(self.fields.clone(), self.mode) {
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
		let (requests, commands) = mpsc::channel();
		self.session = Some(Session {
			events: rx,
			requests,
		});
		self.busy = true;
		let ctx = ctx.clone();
		thread::spawn(move || {
			let result = backend::connect(cfg, &tx, commands);
			let _ = tx.send(Event::Done(result));
			ctx.request_repaint();
		});
	}
	fn request(&mut self, request: Request, status: &str) {
		if let Some(session) = &self.session {
			if session.requests.send(request).is_ok() {
				self.busy = true;
				self.error = false;
				self.status = status.into();
				return;
			}
		}
		self.reset();
		self.fail("SSH disconnected".into());
	}
	fn events(&mut self, ctx: &Context) {
		while let Some(session) = &self.session {
			match session.events.try_recv() {
				Ok(Event::Status(msg)) => {
					if self.devices.is_none() {
						self.status = msg;
					}
				}
				Ok(Event::Confirm(dialog)) => {
					self.focus = dialog.secret.is_some();
					self.confirmation = Some(dialog);
					break;
				}
				Ok(Event::Devices(devices)) => {
					self.status = if self.mode == Mode::Install {
						format!("Allow UDP {} in your provider firewall", self.fields[3])
					} else {
						match &self.page {
							Page::Add(name) => format!("The profile for {name} is ready"),
							Page::Revoke(device) => format!("Access revoked for {}", device.name),
							_ => String::new(),
						}
					};
					self.mode = Mode::Devices;
					self.busy = false;
					self.devices = Some(devices);
					self.page = Page::List;
					self.error = false;
				}
				Ok(Event::Rejected(msg)) => {
					self.page = Page::List;
					self.fail(msg);
				}
				Ok(Event::Profile(text)) => {
					self.busy = false;
					self.status.clear();
					match self.export.take() {
						Some(Export::Save(path)) => match backend::save_profile(&path, &text) {
							Ok(()) => self.status = "Profile saved".into(),
							Err(msg) => self.fail(msg),
						},
						Some(Export::Qr(name)) => match qr_texture(ctx, &text) {
							Ok(texture) => self.page = Page::Qr(name, texture),
							Err(msg) => self.fail(msg),
						},
						None => self.fail("Unexpected profile received".into()),
					}
				}
				Ok(Event::Done(result)) => {
					self.reset();
					match result {
						Ok(()) => {
							self.status = "You can now close the UDP port in your firewall".into()
						}
						Err(msg) => self.fail(msg),
					}
				}
				Err(mpsc::TryRecvError::Disconnected) => {
					self.reset();
					self.fail("Connection stopped unexpectedly".into());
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
				let danger = dialog.action == "Uninstall";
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
			ui.ctx().request_discard("confirmation answered");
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
			let single = self.mode != Mode::Install && index == 1;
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
	fn device_list(&mut self, ui: &mut Ui) {
		let mut export = None;
		let mut revoke = None;
		ui.add_enabled_ui(!self.busy, |ui| {
			Frame::new()
				.fill(INPUT)
				.stroke(ui.visuals().widgets.inactive.bg_stroke)
				.corner_radius(6)
				.inner_margin(Margin {
					left: 10,
					right: 4,
					top: 4,
					bottom: 4,
				})
				.show(ui, |ui| {
					ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_gray(43);
					let peers = self.devices.as_ref().unwrap();
					let list_height = (ui.available_height() - 38. - DEVICE_MESSAGE).max(84.);
					ScrollArea::vertical()
						.auto_shrink([false, false])
						.max_height(list_height)
						.show(ui, |ui| {
							let scrollbar = if peers.len() as f32 * ROW_HEIGHT > list_height {
								ui.spacing().scroll.bar_width + 6.
							} else {
								0.
							};
							// Match the left inset and keep the hover fill clear of the scrollbar.
							ui.set_width(ui.available_width() - 6. - scrollbar);
							if peers.is_empty() {
								row(ui, 80., |ui| {
									ui.label(
										RichText::new("Add your first device to create a profile")
											.color(SUB),
									);
								});
							}
							for (index, device) in peers.iter().enumerate() {
								ui.push_id(&device.name, |ui| {
									row(ui, ROW_HEIGHT, |ui| {
										profile_row(ui, device, index == 0);
										ui.with_layout(
											Layout::right_to_left(Align::Center),
											|ui| {
												if ui
													.button(RichText::new("\u{e74d}").color(ERROR))
													.on_hover_text("Revoke access")
													.clicked()
												{
													revoke = Some(device.clone());
												}
												ui.add_space(6.);
												if ui
													.button("QR")
													.on_hover_text("Show private QR code")
													.clicked()
												{
													export = Some((device.clone(), true));
												}
												ui.add_space(6.);
												if ui
													.button("\u{e896}  Save")
													.on_hover_text("Save private .conf file")
													.clicked()
												{
													export = Some((device.clone(), false));
												}
											},
										);
									});
								});
							}
						});
				});
		});
		self.message(ui);
		let add = ui
			.add_enabled_ui(!self.busy, |ui| {
				primary(ui, "+  Add device", false).clicked()
			})
			.inner;
		if add {
			self.page = Page::Add(String::new());
			self.focus = true;
			self.status.clear();
			self.error = false;
		} else if let Some(device) = revoke {
			self.page = Page::Revoke(device);
			self.status.clear();
			self.error = false;
		} else if let Some((device, qr)) = export {
			let destination = if qr {
				Export::Qr(device.name.clone())
			} else {
				match crate::windows::save_dialog(&device.name) {
					Ok(Some(path)) => Export::Save(path),
					Ok(None) => return,
					Err(msg) => {
						self.fail(msg);
						return;
					}
				}
			};
			self.export = Some(destination);
			self.request(Request::Export(device), "Retrieving private profile");
		} else {
			return;
		}
		ui.ctx().request_discard("device action");
	}
	fn edit_device(&mut self, ui: &mut Ui) {
		let mut submit = false;
		let danger = matches!(self.page, Page::Revoke(_));
		ui.add_enabled_ui(!self.busy, |ui| {
			ui.set_min_height(132.);
			match &mut self.page {
				Page::Add(name) => {
					let edit = field(ui, 4, "Device name", "Phone", name, ui.available_width(), self.focus);
					self.focus = false;
					if edit.changed() {
						self.status.clear();
						self.error = false;
					}
					submit = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
					ui.add_space(12.);
					ui.label(RichText::new("Use 1-15 letters, digits, hyphens or underscores, starting with a letter or digit").size(13.).color(SUB));
				}
				Page::Revoke(device) => {
					ui.label(medium(&format!("Revoke access for {}?", device.name), 18.));
					ui.add_space(12.);
					ui.label(RichText::new("Revoking access disconnects this device, deletes its profile from the VPS and invalidates all copies").size(14.).color(SUB));
				}
				_ => unreachable!(),
			}
		});
		self.message(ui);
		let mut cancel = false;
		ui.add_enabled_ui(!self.busy, |ui| {
			row(ui, 38., |ui| {
				let width = (ui.available_width() - 10.) / 2.;
				cancel = ui
					.add_sized(vec2(width, 38.), Button::new(medium("Cancel", 14.)))
					.clicked();
				ui.add_space(10.);
				submit |=
					primary(ui, if danger { "Revoke" } else { "Add device" }, danger).clicked();
			});
		});
		if cancel {
			self.page = Page::List;
			self.status.clear();
			self.error = false;
		} else if submit && !self.busy {
			match &self.page {
				Page::Add(name) if !backend::valid_name(name) => {
					self.fail("Enter a valid, non-reserved device name".into())
				}
				Page::Add(name) => self.request(Request::Add(name.clone()), "Creating device"),
				Page::Revoke(device) => {
					self.request(Request::Remove(device.clone()), "Revoking access")
				}
				_ => unreachable!(),
			}
		} else {
			return;
		}
		ui.ctx().request_discard("device edit");
	}
	fn show_qr(&mut self, ui: &mut Ui) {
		let Page::Qr(name, texture) = &self.page else {
			return;
		};
		let bounds = ui.available_rect_before_wrap();
		let ppp = ui.ctx().pixels_per_point();
		let modules = texture.size_vec2().x;
		// Keep the full quiet zone and at least two pixels per module when space allows.
		let available = (bounds.width() - 24.).min(bounds.height() - 65.);
		let pixels = (available * ppp).floor();
		let side = if pixels < 3. * modules {
			// Dense profiles scan more reliably with evenly sized modules.
			(2. * modules).min(pixels)
		} else {
			(pixels * 0.9).round()
		} / ppp;
		let spare = (bounds.height() - side - 65.).max(0.);
		let gap = 6. + (spare / 5.).min(6.);
		let button_height = 27. + (spare / 3.).min(9.);
		let center = bounds.center() - vec2(0., (button_height + gap - 20.) / 2.);
		let origin = ((center.to_vec2() - Vec2::splat(side / 2.)) * ppp).round() / ppp;
		let qr = Rect::from_min_size(origin.to_pos2(), Vec2::splat(side));
		ui.painter().text(
			qr.center_top() - vec2(0., gap + 9.),
			Align2::CENTER_CENTER,
			name,
			FontId::new(15., FontFamily::Name("medium".into())),
			INK,
		);
		ui.put(qr, Image::new((texture.id(), qr.size())).corner_radius(10));
		let button =
			Rect::from_min_size(qr.left_bottom() + vec2(0., gap), vec2(side, button_height));
		if ui.put(button, Button::new(medium("Close", 14.))).clicked() {
			self.page = Page::List;
			ui.ctx().request_discard("hide QR");
		}
	}
	fn message(&self, ui: &mut Ui) {
		let list = self.devices.is_some() && matches!(self.page, Page::List);
		if self.devices.is_some() && !list && self.status.is_empty() {
			ui.add_space(50.);
			return;
		}
		row(ui, if list { DEVICE_MESSAGE } else { 50. }, |ui| {
			if list {
				ui.set_min_height(DEVICE_MESSAGE);
			}
			if self.busy {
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
			} else if list {
				"Use a separate profile for each device"
			} else if self.mode == Mode::Uninstall {
				"Disconnect before removing the server keys"
			} else if self.mode == Mode::Devices {
				"Connect over SSH to manage devices on your VPS"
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
		if matches!(self.page, Page::Qr(_, _)) {
			self.show_qr(ui);
			return;
		}
		self.tabs(ui);
		Frame::new().inner_margin(18).show(ui, |ui| {
			if self.devices.is_some() {
				if matches!(self.page, Page::List) {
					self.device_list(ui);
				} else {
					self.edit_device(ui);
				}
				return;
			}
			let busy = self.busy;
			let mut enter = false;
			ui.allocate_ui_with_layout(
				vec2(ui.available_width(), 132.),
				Layout::top_down(Align::Min),
				|ui| {
					enter = ui.add_enabled_ui(!busy, |ui| self.inputs(ui)).inner;
				},
			);
			self.message(ui);
			let label = if busy {
				"Working"
			} else if self.mode == Mode::Uninstall {
				"Uninstall VPN"
			} else if self.mode == Mode::Devices {
				"Connect"
			} else {
				"Install VPN"
			};
			let click = ui
				.add_enabled_ui(!busy, |ui| {
					primary(ui, label, self.mode == Mode::Uninstall).clicked()
				})
				.inner;
			if (click || enter) && !busy {
				self.start(ui.ctx());
				ui.ctx().request_discard("show validation or progress");
			}
		});
	}
}
impl Installer {
	fn screen(&mut self, ctx: &Context) {
		self.events(ctx);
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
		} else if escape && !self.busy && !matches!(self.page, Page::List) {
			self.page = Page::List;
			self.status.clear();
			self.error = false;
		} else if escape && !self.busy && self.devices.is_some() {
			self.reset();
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
				} else if self.devices.is_some() && matches!(self.page, Page::Qr(_, _) | Page::List)
				{
					vec2(560., 600.)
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
	fn focused_form_sleeps_and_accepts_input_immediately() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		for _ in 0..4 {
			frame(&ctx, &mut app, vec![]);
		}
		assert!(!ctx.has_requested_repaint());
		frame(&ctx, &mut app, vec![Input::Text("vpn".into())]);
		assert_eq!(app.fields[0], "vpn");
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
				text: "Remove the VPN and all device keys from vpn.example.org?".into(),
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
	fn profile_highlight_aligns_with_dividers_and_clears_scrollbar() {
		use base64::{engine::general_purpose::STANDARD, Engine};
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		let peers: String = (2..10)
			.map(|n| format!("PC{n} {n} {}\n", STANDARD.encode([n; 32])))
			.collect();
		app.devices = Some(backend::devices(&peers).unwrap());
		for (i, width) in [420., 456., 600.].into_iter().enumerate() {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 330.))),
				time: Some(i as f64 + 0.4),
				events: vec![Input::PointerMoved(pos2(150., 149.))],
				..Default::default()
			};
			for offset in [0., 0.2] {
				let mut setup = raw.clone();
				setup.time = Some(i as f64 + offset);
				let _ = ctx.run(setup, |ctx| app.screen(ctx));
			}
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			let mut highlight = None;
			let mut scrollbar = None;
			let mut lines = Vec::new();
			for shape in output.shapes {
				match shape.shape {
					Shape::Rect(r) if r.fill == Color32::from_gray(42) => highlight = Some(r.rect),
					Shape::Rect(r) if r.rect.width() == 4. && r.rect.height() > 40. => {
						scrollbar = Some(r.rect)
					}
					Shape::LineSegment { points, .. } if points[0].y > 80. => lines.push(points),
					_ => {}
				}
			}
			let rect = highlight.unwrap();
			assert!(scrollbar.unwrap().left() - rect.right() >= 6.);
			assert_eq!(lines.len(), 2);
			for [start, end] in &lines {
				assert_eq!((start.x, end.x), (rect.left(), rect.right()));
			}
			assert_eq!(rect.top() - lines[0][0].y, lines[1][0].y - rect.bottom());
		}
	}

	#[test]
	fn scrollbar_stays_slim_on_hover() {
		use base64::{engine::general_purpose::STANDARD, Engine};
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		let peers: String = (2..10)
			.map(|n| format!("PC{n} {n} {}\n", STANDARD.encode([n; 32])))
			.collect();
		app.devices = Some(backend::devices(&peers).unwrap());
		let mut pointer = Pos2::ZERO;
		let mut opacity = 0;
		for i in 0..6 {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., 330.))),
				time: Some(i as f64 * 0.2),
				events: vec![Input::PointerMoved(pointer)],
				..Default::default()
			};
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			if i < 2 {
				continue;
			}
			let handle = output
				.shapes
				.iter()
				.find_map(|s| match &s.shape {
					Shape::Rect(r)
						if r.rect.width() < 15. && r.rect.height() > 40. && r.fill.a() > 0 =>
					{
						Some(r)
					}
					_ => None,
				})
				.unwrap();
			assert_eq!(handle.rect.width(), 4.);
			if i == 2 {
				pointer = handle.rect.center();
				opacity = handle.fill.a();
			} else if i == 5 {
				assert!(handle.fill.a() > opacity);
			}
		}
	}

	#[test]
	fn device_status_is_centered_between_list_and_button() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		app.devices = Some(Vec::new());
		app.status = "Access revoked for PC".into();
		for height in [330., 520.] {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., height))),
				..Default::default()
			};
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			let (mut list, mut status, mut button) = (None, None, None);
			for shape in output.shapes {
				match shape.shape {
					Shape::Rect(r) if r.fill == INPUT && r.rect.height() > 80. => {
						list = Some(r.rect)
					}
					Shape::Text(t) if t.galley.text() == app.status => {
						status = Some(t.visual_bounding_rect())
					}
					Shape::Rect(r) if r.fill == Color32::from_gray(235) => button = Some(r.rect),
					_ => {}
				}
			}
			let center = (list.unwrap().bottom() + button.unwrap().top()) / 2.;
			assert!((status.unwrap().center().y - center).abs() <= 1.5);
		}
	}

	#[test]
	fn device_columns_keep_clear_space() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		app.fields[0] = "vpn.example".into();
		app.devices = Some(
			backend::devices(concat!(
				"PC 2 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n",
				"WWWWWWWWWWWWWWW 254 AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\n",
			))
			.unwrap(),
		);
		for width in [420., 456., 720.] {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 330.))),
				..Default::default()
			};
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			let mut addresses = Vec::new();
			let mut names = Vec::new();
			let mut saves = Vec::new();
			for shape in output.shapes {
				let Shape::Text(label) = shape.shape else {
					continue;
				};
				let text = label.galley.text();
				assert!(!matches!(text, "vpn.example" | "Disconnect" | "\u{e72c}"));
				if text.starts_with("10.77.31.") {
					addresses.push(label.visual_bounding_rect());
				} else if text == "PC" || text.starts_with("WW") {
					names.push(label.visual_bounding_rect());
				} else if text.ends_with("Save") {
					saves.push(label.visual_bounding_rect());
				}
			}
			assert_eq!((names.len(), addresses.len(), saves.len()), (2, 2, 2));
			assert_eq!(addresses[0].left(), addresses[1].left());
			for i in 0..2 {
				assert!(addresses[i].left() - names[i].right() >= 12.);
				assert!(saves[i].left() - addresses[i].right() >= 12.);
			}
		}
	}

	#[test]
	fn device_actions_use_one_session_and_require_confirmation() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		let (events, rx) = mpsc::channel();
		let (requests, commands) = mpsc::channel();
		app.fields[0] = "vpn.example".into();
		app.session = Some(Session {
			events: rx,
			requests,
		});
		let peers =
			|| backend::devices("VPN 2 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n").unwrap();
		events.send(Event::Devices(peers())).unwrap();
		for _ in 0..3 {
			frame(&ctx, &mut app, vec![]);
		}
		assert!(app.mode == Mode::Devices && !app.busy && app.export.is_none());
		click(&ctx, &mut app, pos2(220., 277.));
		assert!(matches!(app.page, Page::Add(_)));
		frame(&ctx, &mut app, vec![Input::Text("Phone".into())]);
		click(&ctx, &mut app, pos2(320., 277.));
		assert!(matches!(commands.try_recv(), Ok(Request::Add(name)) if name == "Phone"));
		events
			.send(Event::Rejected("Duplicate name".into()))
			.unwrap();
		frame(&ctx, &mut app, vec![]);
		assert!(app.error && !app.busy);
		click(&ctx, &mut app, pos2(355., 100.));
		assert!(matches!(commands.try_recv(), Ok(Request::Export(_))));
		assert!(matches!(app.export, Some(Export::Qr(_))));
		events.send(Event::Profile("sample".repeat(60))).unwrap();
		frame(&ctx, &mut app, vec![]);
		assert!(matches!(app.page, Page::Qr(_, _)));
		click(&ctx, &mut app, pos2(228., 284.));
		assert!(matches!(app.page, Page::List));
		click(&ctx, &mut app, pos2(400., 100.));
		assert!(matches!(app.page, Page::Revoke(_)));
		assert!(commands.try_recv().is_err());
		click(&ctx, &mut app, pos2(320., 277.));
		assert!(matches!(commands.try_recv(), Ok(Request::Remove(_))));
		events.send(Event::Devices(Vec::new())).unwrap();
		frame(&ctx, &mut app, vec![]);
		click(&ctx, &mut app, pos2(138., 34.));
		assert!(app.session.is_none() && app.devices.is_none());
		assert!(matches!(
			commands.try_recv(),
			Err(mpsc::TryRecvError::Disconnected)
		));
	}

	#[test]
	fn controls_and_mode_switch() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		frame(&ctx, &mut app, vec![]);
		frame(&ctx, &mut app, vec![]);
		click(&ctx, &mut app, pos2(220., 277.));
		assert!(app.error && app.session.is_none());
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
		click(&ctx, &mut app, pos2(228., 34.));
		assert!(app.mode == Mode::Devices);
		click(&ctx, &mut app, pos2(420., 34.));
		assert!(app.mode == Mode::Uninstall);
		click(&ctx, &mut app, pos2(36., 34.));
		assert!(app.mode == Mode::Install);
		assert_eq!(app.fields[3], "43210");
	}
}
