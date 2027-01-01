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
const DEVICE_MESSAGE: f32 = 49.;
const CONTENT_INSET: i8 = 18;
const ACTION_HEIGHT: f32 = 38.;
const TAB_INSET: f32 = 8.;
const TAB_HEIGHT: f32 = 32.;
const ROW_PADDING: f32 = 5.;
const ROW_HEIGHT: f32 = 42.;
const PENCIL_SPACE: f32 = 28.;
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

fn medium_font(size: f32) -> FontId {
	FontId::new(size, FontFamily::Name("medium".into()))
}

fn medium(text: &str, size: f32) -> RichText {
	RichText::new(text).font(medium_font(size))
}

// Segoe UI and the symbol font have different baselines. Center the visible
// glyphs independently, keeping the icon and caption together as one unit.
fn control(label: &str, font: FontId, color: Color32) -> impl Widget + '_ {
	move |ui: &mut Ui| {
		let (symbol, caption) = label.split_once("  ").unwrap_or(("", label));
		let size = font.size;
		let text = ui.painter().layout_no_wrap(caption.into(), font, color);
		let icon = (!symbol.is_empty()).then(|| {
			ui.painter()
				.layout_no_wrap(symbol.into(), FontId::proportional(size), color)
		});
		let prefix = icon.as_ref().map_or(0., |g| g.mesh_bounds.width() + 8.);
		let width = prefix + text.mesh_bounds.width();
		let (rect, response) =
			ui.allocate_at_least(vec2((width + 20.).ceil(), 26.), Sense::click());
		response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), caption));
		if response.hovered() {
			ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
		}
		let style = ui.style().interact(&response);
		ui.painter().rect(
			rect,
			style.corner_radius,
			style.weak_bg_fill,
			style.bg_stroke,
			StrokeKind::Inside,
		);
		let left = rect.center() - vec2(width / 2., 0.);
		if let Some(icon) = icon {
			ui.painter()
				.galley(left - icon.mesh_bounds.left_center().to_vec2(), icon, color);
		}
		ui.painter().galley(
			left + vec2(prefix, 0.) - text.mesh_bounds.left_center().to_vec2(),
			text,
			color,
		);
		response
	}
}

fn row_label(ui: &mut Ui, text: RichText) -> Response {
	let (_, galley, response) = Label::new(text)
		.selectable(false)
		.truncate()
		.layout_in_ui(ui);
	response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), galley.text()));
	let pos = response.rect.left_center() - galley.mesh_bounds.left_center().to_vec2();
	ui.painter().galley(pos, galley.clone(), INK);
	if galley.elided {
		response.on_hover_text(galley.text())
	} else {
		response
	}
}

fn row<R>(ui: &mut Ui, height: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
	ui.allocate_ui_with_layout(
		vec2(ui.available_width(), height),
		Layout::left_to_right(Align::Center),
		f,
	)
	.inner
}

enum RowAction {
	Rename(Device),
	Revoke(Device),
	Export(Device, bool),
	Move(Request),
}

fn action_clicked(mut button: Response, hint: &str) -> bool {
	// egui anchors tooltips at the left edge after an invisible sizing pass.
	if button.hovered() {
		button.rect.max.y += 3.;
		let id = egui::containers::next_tooltip_id(&button.ctx, button.id);
		if let Some(size) = AreaState::load(&button.ctx, id).and_then(|area| area.size) {
			button.rect =
				Rect::from_center_size(button.rect.center(), vec2(size.x, button.rect.height()));
		}
	}
	button.on_hover_text(hint).clicked()
}

fn profile_row(ui: &mut Ui, device: &Device, lifted: bool) -> (Option<RowAction>, Rect) {
	let rect = ui.max_rect();
	let mut action = None;
	let highlight = rect.expand2(vec2(ROW_PADDING, 0.)).shrink2(vec2(0., 4.));
	if lifted {
		let card = highlight.expand2(vec2(0., 2.));
		ui.painter().rect_filled(
			card.translate(vec2(0., 2.)),
			6,
			Color32::from_black_alpha(85),
		);
		ui.painter().rect(
			card,
			6,
			Color32::from_gray(48),
			Stroke::new(1_f32, Color32::from_gray(80)),
			StrokeKind::Inside,
		);
	} else if ui.is_enabled()
		&& ui.ctx().dragged_id().is_none()
		&& ui.rect_contains_pointer(highlight)
	{
		ui.painter()
			.rect_filled(highlight, 5, Color32::from_gray(42));
	}
	let accent = PROFILE_COLORS[(device.number as usize - 2) % PROFILE_COLORS.len()];
	let (bar, _) = ui.allocate_exact_size(vec2(3., 18.), Sense::hover());
	ui.painter().rect_filled(bar, 2, accent);
	ui.add_space(9.);
	let width = (ui.available_width() - 242. - PENCIL_SPACE).clamp(48., 152.);
	let label = ui
		.allocate_ui(vec2(width, 20.), |ui| {
			ui.set_width(width);
			row_label(ui, medium(&device.name, 14.))
		})
		.inner;
	let pencil = Rect::from_center_size(
		label.rect.right_center() + vec2(PENCIL_SPACE - 11., 0.),
		vec2(22., 26.),
	);
	if ui.is_enabled()
		&& ui.ctx().dragged_id().is_none()
		&& ui.rect_contains_pointer(label.rect.union(pencil))
	{
		let edit = ui
			.interact(pencil, ui.id().with("rename"), Sense::click())
			.on_hover_cursor(CursorIcon::PointingHand);
		let color = if edit.hovered() { INK } else { SUB };
		let icon = ui
			.painter()
			.layout_no_wrap("\u{e70f}".into(), FontId::proportional(13.), color);
		ui.painter().galley(
			pencil.center() - icon.mesh_bounds.center().to_vec2(),
			icon,
			color,
		);
		if action_clicked(edit, "Rename device") {
			action = Some(RowAction::Rename(device.clone()));
		}
	}
	ui.add_space(PENCIL_SPACE);
	row_label(
		ui,
		RichText::new(format!("10.77.31.{}", device.number))
			.size(13.)
			.color(SUB),
	);
	ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
		if action_clicked(
			ui.add(control("\u{e74d}", FontId::proportional(13.), ERROR)),
			"Revoke access",
		) {
			action = Some(RowAction::Revoke(device.clone()));
		}
		ui.add_space(6.);
		if action_clicked(
			ui.add(control("QR", FontId::proportional(13.), INK)),
			"Show private QR code",
		) {
			action = Some(RowAction::Export(device.clone(), true));
		}
		ui.add_space(6.);
		if action_clicked(
			ui.add(control("\u{e896}  Save", FontId::proportional(13.), INK)),
			"Save private .conf file",
		) {
			action = Some(RowAction::Export(device.clone(), false));
		}
	});
	(action, bar)
}

#[derive(Default)]
struct ProfileList {
	movement: Option<ProfileMove>,
	// The profile can change index before the animation finishes.
	lifted: Option<u8>,
}

#[derive(Clone, Copy)]
struct ProfileMove {
	from: usize,
	to: usize,
	grab_y: f32,
}

impl ProfileMove {
	fn slot(self, index: usize) -> usize {
		if index == self.from {
			self.to
		} else if self.from < index && index <= self.to {
			index - 1
		} else if self.to <= index && index < self.from {
			index + 1
		} else {
			index
		}
	}

	fn request(self, peers: &[Device]) -> Request {
		let before = self.to + usize::from(self.to > self.from);
		Request::MoveBefore(peers[self.from].clone(), peers.get(before).cloned())
	}
}

fn scroll_drag(ui: &Ui, content: Rect, pointer: Pos2) {
	let view = ui.clip_rect();
	let speed =
		((view.top() + 20. - pointer.y).max(0.) - (pointer.y - view.bottom() + 20.).max(0.)) * 18.;
	if (speed > 0. && content.top() < view.top())
		|| (speed < 0. && content.bottom() > view.bottom())
	{
		let delta = speed * ui.input(|i| i.stable_dt.min(0.05));
		ui.scroll_with_delta_animation(vec2(0., delta), style::ScrollAnimation::none());
		ui.ctx().request_repaint();
	}
}

fn profile_list(ui: &mut Ui, peers: &[Device], list: &mut ProfileList) -> Option<RowAction> {
	let size = vec2(ui.available_width(), ROW_HEIGHT);
	let (content, _) =
		ui.allocate_exact_size(vec2(size.x, size.y * peers.len() as f32), Sense::hover());
	let mut held = None;
	let mut action = None;

	// Keep the preview in place while the server confirms the drop.
	let sortable = ui.is_enabled() && peers.len() > 1;
	let list_id = ui.id();
	let handle_id = |index: usize| list_id.with(("sort", peers[index].number));
	if sortable {
		if let Some(mut drag) = list.movement.take() {
			let id = handle_id(drag.from);
			let (pointer, down, released) = ui.input(|i| {
				(
					i.pointer.interact_pos(),
					i.pointer.primary_down(),
					i.pointer.primary_released(),
				)
			});
			if let Some(pointer) = pointer {
				let top =
					(pointer.y - drag.grab_y).clamp(content.top(), content.bottom() - ROW_HEIGHT);
				drag.to = ((top - content.top()) / ROW_HEIGHT).round() as usize;
				if down && ui.ctx().is_being_dragged(id) {
					list.movement = Some(drag);
					held = Some((drag.from, top));
					if ui.clip_rect().contains(pointer) {
						scroll_drag(ui, content, pointer);
					}
				} else if released
					&& ui.ctx().drag_stopped_id() == Some(id)
					&& ui.clip_rect().contains(pointer)
					&& drag.from != drag.to
				{
					list.movement = Some(drag);
					action = Some(RowAction::Move(drag.request(peers)));
				}
			}
		}
	}

	// Draw the lifted profile last, including while its neighbors settle after a drop.
	let lifted = list
		.lifted
		.and_then(|number| peers.iter().position(|p| p.number == number));
	let mut animating = false;
	let mut paint = |index: usize| {
		let device = &peers[index];
		let target = list.movement.map_or(index, |m| m.slot(index)) as f32 * ROW_HEIGHT;
		let id = ui.id().with(("profile-y", device.number));
		let offset = if let Some((_, top)) = held.filter(|(source, _)| *source == index) {
			let y = top - content.top();
			ui.ctx().animate_value_with_time(id, y, 0.);
			y
		} else if lifted.is_some() {
			let y = ui.ctx().animate_value_with_time(id, target, 0.13);
			animating |= y != target;
			y
		} else {
			ui.ctx().animate_value_with_time(id, target, 0.);
			target
		};
		let rect = Rect::from_min_size(content.min + vec2(0., offset), size);
		if !ui.is_rect_visible(rect) {
			return;
		}
		if lifted.is_none()
			&& index != 0
			&& ui
				.clip_rect()
				.shrink(ROW_PADDING)
				.contains(rect.center_top())
		{
			ui.painter().hline(
				rect.expand(ROW_PADDING).x_range(),
				rect.top(),
				Stroke::new(1_f32, Color32::from_gray(57)),
			);
		}
		let mut child = ui.new_child(
			UiBuilder::new()
				.id_salt(device.number)
				.max_rect(rect)
				.layout(Layout::left_to_right(Align::Center)),
		);
		let (clicked, bar) = profile_row(&mut child, device, lifted == Some(index));
		if clicked.is_some() {
			action = clicked;
		}
		if sortable {
			let grip = bar.expand2(vec2(5., 6.));
			let handle = ui.interact(grip, handle_id(index), Sense::drag());
			if ui.rect_contains_pointer(grip) {
				ui.ctx().set_cursor_icon(CursorIcon::Grab);
			}
			if handle.drag_started_by(PointerButton::Primary) {
				if let Some(origin) = ui
					.input(|i| i.pointer.press_origin())
					.filter(|pos| grip.contains(*pos))
				{
					list.lifted = Some(device.number);
					list.movement = Some(ProfileMove {
						from: index,
						to: index,
						grab_y: origin.y - rect.top(),
					});
					ui.ctx().request_repaint();
				}
			}
		}
	};
	for index in 0..peers.len() {
		if lifted != Some(index) {
			paint(index);
		}
	}
	if let Some(index) = lifted {
		paint(index);
	}
	if held.is_some() {
		ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
	} else if list.movement.is_none() && !animating && list.lifted.take().is_some() {
		ui.ctx().request_repaint();
	}
	action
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
		let (heading, _) = ui.allocate_exact_size(vec2(width, 16.), Sense::hover());
		let color = Color32::from_gray(206);
		let title = ui
			.painter()
			.layout_no_wrap(label.into(), medium_font(13.), color);
		ui.painter().galley(
			heading.left_center() - title.mesh_bounds.left_center().to_vec2(),
			title,
			color,
		);
		ui.add_space(8.);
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
			style.corner_radius = CornerRadius::same(7);
			style.fg_stroke = Stroke::new(1_f32, BASE);
		}
		ui.add_sized(
			vec2(ui.available_width(), ACTION_HEIGHT),
			control(label, medium_font(14.), BASE),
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
	Rename(Device, String),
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
	profiles: ProfileList,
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
			profiles: ProfileList::default(),
			page: Page::List,
			export: None,
			status: String::new(),
			error: false,
		}
	}
	fn reset(&mut self) {
		self.session = None;
		self.devices = None;
		self.profiles = ProfileList::default();
		self.export = None;
		self.busy = false;
		self.page = Page::List;
		self.status.clear();
		self.error = false;
		self.focus = true;
	}
	fn fail(&mut self, message: String) {
		self.busy = false;
		self.profiles.movement = None;
		self.export = None;
		self.error = !message.is_empty();
		self.status = message;
	}
	fn tabs(&mut self, ui: &mut Ui) {
		let height = TAB_HEIGHT + 2. * TAB_INSET;
		row(ui, height, |ui| {
			ui.set_min_height(height);
			let tabs = [
				(Mode::Install, "\u{e896}  Install"),
				(Mode::Devices, "\u{e772}  Devices"),
				(Mode::Uninstall, "\u{e74d}  Uninstall"),
			];
			let gap = 4.;
			let count = tabs.len() as f32;
			let width = (ui.available_width() - 2. * TAB_INSET - gap * (count - 1.)) / count;
			ui.add_space(TAB_INSET);
			ui.add_enabled_ui(!self.busy, |ui| {
				ui.spacing_mut().item_spacing.x = gap;
				let w = &mut ui.visuals_mut().widgets;
				for style in [&mut w.inactive, &mut w.hovered, &mut w.active] {
					style.bg_stroke = Stroke::NONE;
				}
				for (mode, label) in tabs {
					let active = self.mode == mode;
					ui.visuals_mut().widgets.inactive.weak_bg_fill =
						if active { Color32::from_gray(49) } else { CARD };
					let btn = control(label, medium_font(13.), if active { INK } else { SUB });
					if ui.add_sized(vec2(width, TAB_HEIGHT), btn).clicked() && !active {
						self.mode = mode;
						self.reset();
						ui.ctx().request_discard("tab changed");
					}
				}
			});
		});
		let (divider, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
		ui.painter().rect_filled(divider, 0, LINE);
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
							Page::Rename(_, name) => format!("Device renamed to {name}"),
							Page::Revoke(device) => format!("Access revoked for {}", device.name),
							_ => String::new(),
						}
					};
					self.mode = Mode::Devices;
					self.busy = false;
					self.devices = Some(devices);
					self.profiles.movement = None;
					self.page = Page::List;
					self.error = false;
				}
				Ok(Event::Rejected(msg)) => {
					if !matches!(self.page, Page::Rename(_, _)) {
						self.page = Page::List;
					}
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
		Frame::new().inner_margin(CONTENT_INSET).show(ui, |ui| {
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
			ui.add_space((ui.available_height() - ACTION_HEIGHT).max(12.));
			row(ui, ACTION_HEIGHT, |ui| {
				let width = (ui.available_width() - 10.) / 2.;
				if ui
					.add_sized(
						vec2(width, ACTION_HEIGHT),
						control("Cancel", medium_font(14.), INK),
					)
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
		let mut action = None;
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
					let list_height =
						(ui.available_height() - ACTION_HEIGHT - DEVICE_MESSAGE).max(84.);
					ScrollArea::vertical()
						.drag_to_scroll(false)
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
								let (rect, _) = ui.allocate_exact_size(
									vec2(ui.available_width(), list_height),
									Sense::hover(),
								);
								let prompt = ui.painter().layout_no_wrap(
									"Add your first device to create a profile".into(),
									FontId::proportional(14.),
									SUB,
								);
								let pos = rect.center() - prompt.mesh_bounds.center().to_vec2();
								ui.painter().galley(pos, prompt, SUB);
								return;
							}
							action = profile_list(ui, peers, &mut self.profiles);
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
		} else if let Some(RowAction::Move(request)) = action {
			self.request(request, "Saving device order");
		} else if let Some(RowAction::Rename(device)) = action {
			self.page = Page::Rename(device.clone(), device.name);
			self.focus = true;
			self.status.clear();
			self.error = false;
		} else if let Some(RowAction::Revoke(device)) = action {
			self.page = Page::Revoke(device);
			self.status.clear();
			self.error = false;
		} else if let Some(RowAction::Export(device, qr)) = action {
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
		let rename = matches!(self.page, Page::Rename(_, _));
		ui.add_enabled_ui(!self.busy, |ui| {
			ui.set_min_height(132.);
			match &mut self.page {
				Page::Add(name) | Page::Rename(_, name) => {
					let title = if rename { "New device name" } else { "Device name" };
					let edit = field(ui, 4, title, "Phone", name, ui.available_width(), self.focus);
					if rename && self.focus {
						let mut state = TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
						state.cursor.set_char_range(Some(text::CCursorRange::two(
							text::CCursor::new(0), text::CCursor::new(name.chars().count()),
						)));
						state.store(ui.ctx(), edit.id);
					}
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
			row(ui, ACTION_HEIGHT, |ui| {
				let width = (ui.available_width() - 10.) / 2.;
				cancel = ui
					.add_sized(
						vec2(width, ACTION_HEIGHT),
						control("Cancel", medium_font(14.), INK),
					)
					.clicked();
				ui.add_space(10.);
				let label = if danger {
					"Revoke"
				} else if rename {
					"Rename"
				} else {
					"Add device"
				};
				submit |= primary(ui, label, danger).clicked();
			});
		});
		if cancel {
			self.page = Page::List;
			self.status.clear();
			self.error = false;
		} else if submit && !self.busy {
			match &self.page {
				Page::Add(name) | Page::Rename(_, name) if !backend::valid_name(name) => {
					self.fail("Enter a valid, non-reserved device name".into())
				}
				Page::Add(name) => self.request(Request::Add(name.clone()), "Creating device"),
				Page::Rename(device, name) => self.request(
					Request::Rename(device.clone(), name.clone()),
					"Renaming device",
				),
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
		let title = ui
			.painter()
			.layout_no_wrap(name.clone(), medium_font(15.), INK);
		let title_height = title.mesh_bounds.height();
		let spare = bounds.height() - side - title_height;
		let button_height = (spare - 40.).clamp(27., 36.);
		// Split the space into four equal gaps, keeping the group compact in tall windows.
		let gap = ((spare - button_height) / 4.).min(16.);
		let center = bounds.center() + vec2(0., (title_height - button_height) / 2.);
		let origin = ((center.to_vec2() - Vec2::splat(side / 2.)) * ppp).round() / ppp;
		let qr = Rect::from_min_size(origin.to_pos2(), Vec2::splat(side));
		let title_center = qr.center_top() - vec2(0., gap + title_height / 2.);
		ui.painter().galley(
			title_center - title.mesh_bounds.center().to_vec2(),
			title,
			INK,
		);
		ui.put(qr, Image::new((texture.id(), qr.size())).corner_radius(10));
		let button =
			Rect::from_min_size(qr.left_bottom() + vec2(0., gap), vec2(side, button_height));
		if ui
			.put(button, control("Close", medium_font(14.), INK))
			.clicked()
		{
			self.page = Page::List;
			ui.ctx().request_discard("hide QR");
		}
	}
	fn message(&self, ui: &mut Ui) {
		let list = self.devices.is_some() && matches!(self.page, Page::List);
		let height = (ui.available_height() - ACTION_HEIGHT).max(20.);
		if self.devices.is_some() && !list && self.status.is_empty() {
			ui.add_space(height);
			return;
		}
		row(ui, height, |ui| {
			ui.set_min_height(height);
			if self.busy {
				spinner(ui);
			} else {
				row_label(
					ui,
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
			let text = RichText::new(msg)
				.size(13.)
				.color(if self.error { ERROR } else { SUB });
			if self.status.is_empty() {
				row_label(ui, text);
			} else {
				// Keep server messages selectable for copying.
				ui.add(Label::new(text).truncate());
			}
		});
	}
	fn setup(&mut self, ui: &mut Ui) {
		if matches!(self.page, Page::Qr(_, _)) {
			self.show_qr(ui);
			return;
		}
		self.tabs(ui);
		Frame::new().inner_margin(CONTENT_INSET).show(ui, |ui| {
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
		} else if escape && !self.busy && self.profiles.movement.is_some() {
			self.profiles.movement = None;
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
			let mut buttons = Vec::new();
			let mut scrollbar = None;
			let mut lines = Vec::new();
			for shape in output.shapes {
				match shape.shape {
					Shape::Rect(r) if r.fill == Color32::from_gray(42) => highlight = Some(r.rect),
					Shape::Rect(r) if r.fill == Color32::from_gray(43) => buttons.push(r.rect),
					Shape::Rect(r) if r.rect.width() == 4. && r.rect.height() > 40. => {
						scrollbar = Some(r.rect)
					}
					Shape::LineSegment { points, .. } if points[0].y > 80. => lines.push(points),
					_ => {}
				}
			}
			let rect = highlight.unwrap();
			buttons.retain(|button| rect.contains(button.center()));
			assert_eq!(buttons.len(), 3);
			for button in buttons {
				assert_eq!(button.top() - rect.top(), 4.);
				assert_eq!(rect.bottom() - button.bottom(), 4.);
			}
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
	fn tabs_and_actions_keep_symmetric_margins() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		for size in [vec2(420., 330.), vec2(456., 330.), vec2(735., 501.)] {
			for mode in [Mode::Install, Mode::Devices, Mode::Uninstall] {
				app.mode = mode;
				let raw = RawInput {
					screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
					..Default::default()
				};
				let output = ctx.run(raw, |ctx| app.screen(ctx));
				let mut tabs = Vec::new();
				let mut labels = Vec::new();
				let (mut panel, mut divider, mut action) = (None, None, None);
				for s in output.shapes {
					match s.shape {
						Shape::Rect(r) if r.rect.height() == TAB_HEIGHT => tabs.push(r.rect),
						Shape::Rect(r) if r.fill == CARD => panel = Some(r.rect.shrink(1.)),
						Shape::Rect(r) if r.fill == LINE && r.rect.height() == 1. => {
							divider = Some(r.rect)
						}
						Shape::Rect(r) if r.rect.height() == ACTION_HEIGHT => action = Some(r.rect),
						Shape::Text(t) if divider.is_none() => {
							labels.push(t.visual_bounding_rect())
						}
						_ => {}
					}
				}
				let (panel, divider, action) = (panel.unwrap(), divider.unwrap(), action.unwrap());
				assert_eq!((tabs.len(), labels.len()), (3, 6));
				let near = |a: f32, b: f32| assert!((a - b).abs() <= 1., "{a} vs {b} at {size:?}");
				near(tabs[0].left() - panel.left(), TAB_INSET);
				near(panel.right() - tabs[2].right(), TAB_INSET);
				for (tab, pair) in tabs.iter().zip(labels.chunks_exact(2)) {
					near(tab.top() - panel.top(), TAB_INSET);
					near(divider.top() - tab.bottom(), TAB_INSET);
					near(pair[0].union(pair[1]).center().x, tab.center().x);
					for glyph in pair {
						near(glyph.center().y, tab.center().y);
					}
				}
				for gap in [
					action.left() - panel.left(),
					panel.right() - action.right(),
					panel.bottom() - action.bottom(),
				] {
					near(gap, CONTENT_INSET as f32);
				}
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
	fn action_tooltips_center_under_their_buttons() {
		for hint in [
			"Save private .conf file",
			"Show private QR code",
			"Revoke access",
			"Rename device",
		] {
			let ctx = Context::default();
			configure(&ctx);
			let mut button = Rect::NOTHING;
			let mut tooltip = None;
			for i in 0..8 {
				let raw = RawInput {
					screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., 330.))),
					time: Some(i as f64 * 0.25),
					events: if i == 1 {
						vec![Input::PointerMoved(button.center())]
					} else {
						vec![]
					},
					..Default::default()
				};
				let output = ctx.run(raw, |ctx| {
					CentralPanel::default().show(ctx, |ui| {
						let r = ui.put(
							Rect::from_center_size(pos2(230., 100.), vec2(60., 28.)),
							Button::new("Save"),
						);
						button = r.rect;
						action_clicked(r, hint);
					});
				});
				for s in output.shapes {
					if let Shape::Text(t) = s.shape {
						if t.galley.text() == hint {
							tooltip = Some(t.visual_bounding_rect());
						}
					}
				}
			}
			let tooltip = tooltip.expect(hint);
			assert!(tooltip.top() >= button.bottom() + 7.);
			assert!(
				(tooltip.center().x - button.center().x).abs() < 2.,
				"{hint}: {tooltip:?} {button:?}"
			);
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
	fn empty_prompt_is_centered_in_list() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		app.devices = Some(vec![]);
		for size in [vec2(456., 330.), vec2(600., 560.)] {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
				..Default::default()
			};
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			let (mut panel, mut text) = (None, None);
			for shape in output.shapes {
				match shape.shape {
					Shape::Rect(r) if r.fill == INPUT && r.rect.height() > 80. => {
						panel = Some(r.rect)
					}
					Shape::Text(t) if t.galley.text().starts_with("Add your first") => {
						text = Some(t.visual_bounding_rect())
					}
					_ => {}
				}
			}
			assert!(
				panel.unwrap().center().distance(text.unwrap().center()) < 2.,
				"{panel:?} {text:?}"
			);
		}
	}

	#[test]
	fn pencil_renames_and_drag_moves_one_profile() {
		use base64::{engine::general_purpose::STANDARD, Engine};
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		let (events, rx) = mpsc::channel();
		let (requests, commands) = mpsc::channel();
		app.mode = Mode::Devices;
		app.session = Some(Session {
			events: rx,
			requests,
		});
		let peers = |names: [&str; 3]| {
			let text: String = names
				.into_iter()
				.map(|name| {
					let number = match name {
						"Phone" => 3,
						"Laptop" => 4,
						_ => 2,
					};
					format!("{name} {number} {}\n", STANDARD.encode([number; 32]))
				})
				.collect();
			Event::Devices(backend::devices(&text).unwrap())
		};
		events.send(peers(["PC", "Phone", "Laptop"])).unwrap();
		frame(&ctx, &mut app, vec![]);
		let hover = RawInput {
			screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., 330.))),
			events: vec![Input::PointerMoved(pos2(59., 107.))],
			..Default::default()
		};
		let output = ctx.run(hover, |ctx| app.screen(ctx));
		let pencil = output
			.shapes
			.iter()
			.find_map(|s| match &s.shape {
				Shape::Text(t) if t.galley.text() == "\u{e70f}" => {
					Some(t.visual_bounding_rect().center())
				}
				_ => None,
			})
			.expect("pencil appears beside PC");
		let name = output
			.shapes
			.iter()
			.find_map(|s| match &s.shape {
				Shape::Text(t) if t.galley.text() == "PC" => Some(t.visual_bounding_rect()),
				_ => None,
			})
			.unwrap();
		assert!((15.0..21.0).contains(&(pencil.x - name.right())));
		click(&ctx, &mut app, pencil);
		assert!(matches!(&app.page, Page::Rename(_, name) if name=="PC"));
		frame(&ctx, &mut app, vec![Input::Text("Desktop".into())]);
		click(&ctx, &mut app, pos2(320., 277.));
		assert!(
			matches!(commands.try_recv(),Ok(Request::Rename(d,name)) if d.name=="PC" && name=="Desktop")
		);
		events.send(peers(["Desktop", "Phone", "Laptop"])).unwrap();
		frame(&ctx, &mut app, vec![]);
		let drag = |app: &mut Installer, from: Pos2, to: Pos2| {
			let button = |pos, pressed| Input::PointerButton {
				pos,
				pressed,
				button: PointerButton::Primary,
				modifiers: Modifiers::NONE,
			};
			frame(&ctx, app, vec![Input::PointerMoved(from)]);
			frame(&ctx, app, vec![button(from, true)]);
			frame(&ctx, app, vec![Input::PointerMoved(to)]);
			assert!(commands.try_recv().is_err());
			frame(&ctx, app, vec![button(to, false)]);
		};
		for x in [49., 60., 135., 185.] {
			drag(&mut app, pos2(x, 107.), pos2(x, 191.));
			assert!(commands.try_recv().is_err() && app.profiles.movement.is_none());
		}
		drag(&mut app, pos2(46., 107.), pos2(60., 191.));
		assert!(matches!(commands.try_recv(),Ok(Request::MoveBefore(d,None)) if d.name=="Desktop"));
		events.send(peers(["Phone", "Laptop", "Desktop"])).unwrap();
		frame(&ctx, &mut app, vec![]);
		drag(&mut app, pos2(41., 191.), pos2(185., 107.));
		assert!(
			matches!(commands.try_recv(),Ok(Request::MoveBefore(d,Some(target))) if d.name=="Desktop" && target.name=="Phone")
		);
		events.send(peers(["Desktop", "Phone", "Laptop"])).unwrap();
		frame(&ctx, &mut app, vec![]);
		drag(&mut app, pos2(41., 107.), pos2(60., 280.));
		assert!(commands.try_recv().is_err());
		for _ in 0..10 {
			frame(&ctx, &mut app, vec![]);
		}
		click(&ctx, &mut app, pos2(355., 107.));
		assert!(matches!(commands.try_recv(),Ok(Request::Export(d)) if d.name=="Desktop"));
	}

	#[test]
	fn indicator_tracks_pointer_while_neighbors_slide_and_escape_restores_order() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		app.devices = Some(
			backend::devices(concat!(
				"PC 2 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n",
				"Phone 3 AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\n",
			))
			.unwrap(),
		);
		let mut draw = |time: f64, events| {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., 330.))),
				time: Some(time),
				events,
				..Default::default()
			};
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			let bar = |color| {
				output
					.shapes
					.iter()
					.find_map(|s| match &s.shape {
						Shape::Rect(r) if r.fill == color => Some(r.rect.center()),
						_ => None,
					})
					.unwrap()
			};
			(
				bar(PROFILE_COLORS[0]),
				bar(PROFILE_COLORS[1]),
				output.platform_output.cursor_icon,
			)
		};
		let (first, second, _) = draw(0., vec![]);
		let start = first + vec2(-5., 12.);
		let pointer = start + vec2(18., 32.);
		let button = |pos, pressed| Input::PointerButton {
			pos,
			pressed,
			button: PointerButton::Primary,
			modifiers: Modifiers::NONE,
		};
		assert_eq!(
			draw(0.01, vec![Input::PointerMoved(start)]).2,
			CursorIcon::Grab
		);
		draw(0.02, vec![button(start, true)]);
		draw(0.04, vec![Input::PointerMoved(pointer)]);
		let (moving, neighbor, cursor) = draw(0.10, vec![]);
		assert_eq!(cursor, CursorIcon::Grabbing);
		assert_eq!(moving, first + vec2(0., 32.));
		assert!(first.y < neighbor.y && neighbor.y < second.y);
		assert_eq!(draw(0.20, vec![]).1, first);
		draw(
			0.21,
			vec![Input::Key {
				key: Key::Escape,
				physical_key: Some(Key::Escape),
				pressed: true,
				repeat: false,
				modifiers: Modifiers::NONE,
			}],
		);
		draw(0.22, vec![button(pointer, false)]);
		let (pc, phone, _) = draw(0.40, vec![]);
		assert_eq!((pc, phone), (first, second));
		assert!(app.profiles.movement.is_none() && app.profiles.lifted.is_none());
	}

	#[test]
	fn dragging_to_the_edge_scrolls_past_visible_rows() {
		use base64::{engine::general_purpose::STANDARD, Engine};
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		let (_events, rx) = mpsc::channel();
		let (requests, commands) = mpsc::channel();
		app.mode = Mode::Devices;
		app.session = Some(Session {
			events: rx,
			requests,
		});
		let rows: String = (2..12)
			.map(|n| format!("PC{n} {n} {}\n", STANDARD.encode([n; 32])))
			.collect();
		app.devices = Some(backend::devices(&rows).unwrap());
		let start = pos2(41., 107.);
		let edge = pos2(60., 209.);
		let button = |pos, pressed| Input::PointerButton {
			pos,
			pressed,
			button: PointerButton::Primary,
			modifiers: Modifiers::NONE,
		};
		frame(&ctx, &mut app, vec![Input::PointerMoved(start)]);
		frame(&ctx, &mut app, vec![button(start, true)]);
		frame(&ctx, &mut app, vec![Input::PointerMoved(edge)]);
		for _ in 0..40 {
			frame(&ctx, &mut app, vec![]);
		}
		assert!(commands.try_recv().is_err());
		frame(&ctx, &mut app, vec![button(edge, false)]);
		match commands.try_recv().unwrap() {
			Request::MoveBefore(d, next) => {
				assert_eq!(d.name, "PC2");
				assert!(next.is_none_or(|peer| peer.number > 5));
			}
			_ => panic!("Expected a move"),
		}
	}

	#[test]
	fn qr_margins_are_balanced() {
		let ctx = Context::default();
		let mut app = Installer::new(&ctx);
		app.mode = Mode::Devices;
		app.devices = Some(vec![]);
		let texture = qr_texture(&ctx, &"sample".repeat(60)).unwrap();
		let id = texture.id();
		app.page = Page::Qr("Phone".into(), texture);
		for height in [330., 560., 800.] {
			let raw = RawInput {
				screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(456., height))),
				..Default::default()
			};
			let output = ctx.run(raw, |ctx| app.screen(ctx));
			let (mut panel, mut name, mut code, mut close) = (None, None, None, None);
			for s in output.shapes {
				match s.shape {
					Shape::Rect(r) if r.fill == CARD => panel = Some(r.rect),
					Shape::Text(t) if t.galley.text() == "Phone" => {
						name = Some(t.visual_bounding_rect())
					}
					Shape::Rect(r) if r.brush.as_ref().is_some_and(|b| b.fill_texture_id == id) => {
						code = Some(r.rect)
					}
					Shape::Rect(r) if r.rect.height() < 40. && r.rect.width() > 100. => {
						close = Some(r.rect)
					}
					_ => {}
				}
			}
			let (panel, name, code, close) =
				(panel.unwrap(), name.unwrap(), code.unwrap(), close.unwrap());
			let top = name.top() - panel.top();
			let gap = code.top() - name.bottom();
			assert!((top - (panel.bottom() - close.bottom())).abs() <= 2.);
			assert!((gap - (close.top() - code.bottom())).abs() <= 2.);
			if height == 330. {
				assert!((top - gap).abs() <= 2.);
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
