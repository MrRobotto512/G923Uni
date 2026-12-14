//! G923Uni window. Layout and palette follow DESIGN.md: a status bar with the
//! one primary action, the live view in the main area (with the input trace as
//! its signature element), and settings in a side panel.

use crate::bridge::{Bridge, Snapshot, Source, Status, TapView};
use crate::config::{self, Config};
use crate::mapping::{self, XButtons};
use crate::trueforce::TfState;
use crate::updater::{self, Updater};
use crate::wheel::{AXIS_MAX, Axis};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Layout, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, TextStyle, Ui, Vec2,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

// Palette (DESIGN.md, "Color roles").
const CANVAS: Color32 = Color32::from_rgb(0x14, 0x15, 0x18);
const PANEL: Color32 = Color32::from_rgb(0x1C, 0x1D, 0x21);
const RAISED: Color32 = Color32::from_rgb(0x25, 0x27, 0x2C);
const RAISED_HOVER: Color32 = Color32::from_rgb(0x2E, 0x30, 0x36);
const BORDER: Color32 = Color32::from_rgb(0x34, 0x36, 0x3D);
const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEA, 0xE4);
const TEXT_2: Color32 = Color32::from_rgb(0xA9, 0xA6, 0x9E);
const ACCENT: Color32 = Color32::from_rgb(0xF0, 0xA3, 0x1A);
const ON_ACCENT: Color32 = Color32::from_rgb(0x1A, 0x14, 0x06);
const THROTTLE: Color32 = Color32::from_rgb(0x3D, 0xD6, 0x8C);
const BRAKE: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x4E);
const STEER: Color32 = Color32::from_rgb(0x7A, 0xB8, 0xFF);
const CLUTCH: Color32 = Color32::from_rgb(0xC7, 0xB9, 0xA0);

const SEMIBOLD: &str = "semibold";
const TRACE_SECONDS: f64 = 10.0;

#[derive(Copy, Clone, PartialEq, Eq)]
enum Tab {
    Steering,
    Pedals,
    Buttons,
    Feedback,
    Device,
}

struct Sample {
    t: f64,
    steer: f32,
    throttle: f32,
    brake: f32,
}

pub struct App {
    bridge: Bridge,
    cfg: Config,
    applied: Config,
    saved: Config,
    path: PathBuf,
    tab: Tab,
    trace: VecDeque<Sample>,
    t0: Instant,
    notice: Option<(String, bool, Instant)>,
    button_text: Vec<(String, String)>,
    updater: Updater,
}

pub fn run(cfg: Config, path: PathBuf, source: Source) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("G923Uni")
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "G923Uni",
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx);
            let app = App::new(cfg, path, source);
            if app.cfg.updates.check_on_start {
                let ctx = cc.egui_ctx.clone();
                app.updater.check(app.cfg.updates.include_prereleases, move || ctx.request_repaint());
            }
            Ok(Box::new(app))
        }),
    )
}

pub fn setup_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut fonts, "barlow", include_bytes!("../assets/fonts/Barlow-Medium.ttf"));
    add(&mut fonts, "barlow-semibold", include_bytes!("../assets/fonts/Barlow-SemiBold.ttf"));
    add(&mut fonts, "plex-mono", include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"));
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "barlow".into());
    fonts.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "plex-mono".into());
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), vec!["barlow-semibold".into(), "barlow".into()]);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        use FontFamily::*;
        style.text_styles = [
            (TextStyle::Small, FontId::new(13.0, Proportional)),
            (TextStyle::Body, FontId::new(15.0, Proportional)),
            (TextStyle::Button, FontId::new(15.0, Proportional)),
            (TextStyle::Heading, FontId::new(22.0, Name(SEMIBOLD.into()))),
            (TextStyle::Monospace, FontId::new(14.0, Monospace)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(8.0, 8.0);
        s.button_padding = Vec2::new(14.0, 6.0);
        s.interact_size.y = 30.0;
        s.slider_width = 190.0;
        s.slider_rail_height = 6.0;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(TEXT);
        v.weak_text_color = Some(TEXT_2);
        v.panel_fill = CANVAS;
        v.window_fill = PANEL;
        v.extreme_bg_color = RAISED;
        v.faint_bg_color = PANEL;
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.5, ON_ACCENT);
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(6);
        for (w, fill, stroke) in [
            (&mut v.widgets.noninteractive, PANEL, BORDER),
            (&mut v.widgets.inactive, RAISED, BORDER),
            (&mut v.widgets.hovered, RAISED_HOVER, Color32::from_rgb(0x4A, 0x4C, 0x54)),
            (&mut v.widgets.active, RAISED_HOVER, ACCENT),
            (&mut v.widgets.open, RAISED_HOVER, ACCENT),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, stroke);
            w.corner_radius = r;
            w.fg_stroke = Stroke::new(1.5, TEXT);
        }
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_2);
    });
}

impl App {
    fn new(cfg: Config, path: PathBuf, source: Source) -> Self {
        let mut bridge = Bridge::new(cfg.clone(), source);
        bridge.start();
        let button_text = button_fields(&cfg);
        App {
            bridge,
            applied: cfg.clone(),
            saved: cfg.clone(),
            cfg,
            path,
            tab: Tab::Steering,
            trace: VecDeque::new(),
            t0: Instant::now(),
            notice: None,
            button_text,
            updater: Updater::default(),
        }
    }

    fn record(&mut self, snap: &Snapshot) {
        let t = self.t0.elapsed().as_secs_f64();
        if let Some(w) = &snap.wheel {
            self.trace.push_back(Sample {
                t,
                steer: mapping::steering(w.x, &self.cfg) as f32 / 32767.0,
                throttle: snap.pad.right_trigger as f32 / 255.0,
                brake: snap.pad.left_trigger as f32 / 255.0,
            });
        }
        while self.trace.front().is_some_and(|s| t - s.t > TRACE_SECONDS) {
            self.trace.pop_front();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let snap = self.bridge.snapshot();
        self.record(&snap);

        // Settings apply live as soon as they are valid.
        if self.cfg != self.applied && self.cfg.validate().is_ok() {
            self.bridge.set_config(self.cfg.clone());
            self.applied = self.cfg.clone();
        }

        egui::Panel::top("status")
            .frame(Frame::new().fill(PANEL).inner_margin(Margin::symmetric(20, 12)))
            .show(ui, |ui| self.status_bar(ui, &snap));

        egui::Panel::right("settings")
            .resizable(false)
            .exact_size(392.0)
            .frame(Frame::new().fill(PANEL))
            .show(ui, |ui| {
                Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.settings(ui, &snap)
                })
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(CANVAS).inner_margin(Margin::symmetric(28, 22)))
            .show(ui, |ui| self.main_area(ui, &snap));

        if self.bridge.is_running() {
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.bridge.stop();
    }
}

// ---------- status bar ----------

impl App {
    fn status_bar(&mut self, ui: &mut Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("G923Uni").font(FontId::new(18.0, FontFamily::Name(SEMIBOLD.into()))));
            ui.add_space(18.0);
            let (color, text) = status_line(&snap.status, self.bridge.source());
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 5.0, color);
            ui.label(RichText::new(text).color(TEXT));

            // Right to left: Start/Stop is the rightmost, the update notice sits to its left.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.bridge.is_running() {
                    if ui.add(secondary_button("Stop")).clicked() {
                        self.bridge.stop();
                    }
                } else if ui.add(primary_button("Start")).clicked() {
                    self.trace.clear();
                    self.bridge.start();
                }
                ui.add_space(8.0);
                self.update_badge(ui);
            });
        });
    }

    fn update_badge(&mut self, ui: &mut Ui) {
        match self.updater.state() {
            updater::State::Available(r) => {
                let b = egui::Button::new(RichText::new(format!("Update to v{}", r.version)).color(ACCENT));
                if ui.add(b).on_hover_text("Download the new version and swap it in").clicked() {
                    let ctx = ui.ctx().clone();
                    self.updater.install(r, move || ctx.request_repaint());
                }
            }
            updater::State::Downloading { version, percent } => {
                ui.label(RichText::new(format!("Downloading v{version}  {percent}%")).color(TEXT_2).monospace());
            }
            updater::State::Ready { version } => {
                if ui.add(primary_button(&format!("Restart for v{version}"))).clicked() {
                    self.bridge.stop();
                    updater::restart();
                }
            }
            _ => {}
        }
    }
}

fn tf_line(tf: &TfState, enabled: bool) -> (String, Color32) {
    match tf {
        _ if !enabled => ("Off.".into(), TEXT_2),
        TfState::Off => ("Starts when the wheel is connected and the bridge is running.".into(), TEXT_2),
        TfState::Starting => ("Starting...".into(), ACCENT),
        TfState::GHubRunning => ("Waiting: close G HUB, including its tray icon.".into(), ACCENT),
        TfState::NoInterface => ("Waiting: the wheel's TrueForce interface was not found.".into(), ACCENT),
        TfState::Streaming { .. } => ("Streaming to the wheel.".into(), THROTTLE),
        TfState::Failed(e) => (format!("Stopped: {e}. Retrying."), BRAKE),
    }
}

fn tap_line(tap: &TapView, enabled: bool) -> (String, Color32) {
    match tap {
        _ if !enabled => ("Off. Games' own force feedback is replaced by the spring and damper above.".into(), TEXT_2),
        TapView::Off => ("Starts with TrueForce.".into(), TEXT_2),
        TapView::NotInstalled => ("USBPcap is not installed.".into(), ACCENT),
        TapView::NeedsAdmin => ("Needs administrator rights to read the USB bus.".into(), ACCENT),
        TapView::Searching => ("Looking for the wheel on the USB bus...".into(), ACCENT),
        TapView::NotFound => ("USBPcap can't see the wheel. Retrying.".into(), ACCENT),
        TapView::Capturing { game_ffb: true } => ("Game force feedback is coming through.".into(), THROTTLE),
        TapView::Capturing { game_ffb: false } => ("Listening. No game force yet (using the spring and damper above).".into(), TEXT_2),
        TapView::Failed(e) => (format!("Stopped: {e}. Retrying."), BRAKE),
    }
}

fn status_line(st: &Status, source: Source) -> (Color32, String) {
    let demo = if source == Source::Demo { " (demo input)" } else { "" };
    match st {
        Status::Stopped => (TEXT_2, "Stopped".into()),
        Status::Starting => (ACCENT, "Starting...".into()),
        Status::Waiting => (ACCENT, "Waiting for the wheel".into()),
        Status::NoDriver(_) => (BRAKE, "ViGEmBus driver not found".into()),
        Status::Error(e) => (BRAKE, format!("Error: {e}")),
        Status::Connected { name, ffb } => (
            THROTTLE,
            format!(
                "Connected: {}{}{}",
                name.trim_end_matches(" (demo)"),
                if *ffb { "  ·  force feedback on" } else { "  ·  force feedback off" },
                demo
            ),
        ),
    }
}

fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(ON_ACCENT).font(FontId::new(
        15.0,
        FontFamily::Name(SEMIBOLD.into()),
    )))
    .fill(ACCENT)
    .stroke(Stroke::NONE)
    .min_size(Vec2::new(96.0, 32.0))
}

fn secondary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string())).min_size(Vec2::new(96.0, 32.0))
}

// ---------- main area ----------

impl App {
    fn main_area(&mut self, ui: &mut Ui, snap: &Snapshot) {
        match (&snap.status, &snap.wheel) {
            (Status::Connected { .. }, Some(w)) => {
                let w = *w;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.live(ui, snap, w));
            }
            (Status::Stopped, _) => self.empty_state(
                ui,
                "The bridge is off",
                &[
                    "Press Start (top right) to create the virtual Xbox 360 controller and connect to the wheel.",
                    "Games then see an Xbox controller that you drive with the G923.",
                ],
                None,
                false,
            ),
            (Status::NoDriver(_), _) => self.empty_state(
                ui,
                "Install the ViGEmBus driver",
                &[
                    "G923Uni creates its virtual Xbox 360 controller through ViGEmBus, and it is not installed or not running.",
                    "Install it, then press Start again. If x360ce is open, close it first.",
                ],
                Some(("Download ViGEmBus", "https://github.com/nefarius/ViGEmBus/releases")),
                false,
            ),
            (Status::Error(e), _) => {
                let msg = format!("{e}");
                self.empty_state(ui, "Something went wrong", &[msg.as_str(), "Press Start to try again."], None, false)
            }
            _ => self.empty_state(
                ui,
                "Waiting for the wheel",
                &[
                    "The virtual controller is ready. G923Uni checks for the wheel every two seconds.",
                    "Check that the wheel is plugged in and powered, that G HUB is running, and that the mode switch on the wheel is set to PC (or PS for the PlayStation model).",
                    "If the wheel shows up under a different name, change the name filter on the App tab.",
                ],
                None,
                false,
            ),
        }
    }

    fn empty_state(&mut self, ui: &mut Ui, title: &str, lines: &[&str], link: Option<(&str, &str)>, start: bool) {
        ui.add_space(ui.available_height() * 0.18);
        ui.vertical(|ui| {
            ui.set_max_width(520.0);
            ui.label(RichText::new(title).text_style(TextStyle::Heading));
            ui.add_space(6.0);
            for l in lines {
                ui.label(RichText::new(*l).color(TEXT_2));
            }
            ui.add_space(12.0);
            if let Some((text, url)) = link {
                ui.hyperlink_to(text, url);
            }
            if start && ui.add(primary_button("Start")).clicked() {
                self.trace.clear();
                self.bridge.start();
            }
        });
    }

    fn live(&mut self, ui: &mut Ui, snap: &Snapshot, w: crate::wheel::WheelState) {
        let steer = mapping::steering(w.x, &self.cfg);
        let raw_pct = w.x as f32 / AXIS_MAX as f32;

        section_title(ui, "Steering");
        ui.horizontal(|ui| {
            readout(ui, &format!("{:+.0}%", raw_pct * 100.0), STEER);
            ui.label(RichText::new(format!("sends left stick X {:+}", steer)).color(TEXT_2).monospace());
        });
        steering_bar(ui, steer as f32 / 32767.0, raw_pct);
        ui.add_space(18.0);

        section_title(ui, "Pedals");
        let clutch_axis = Axis::parse(&self.cfg.pedals.clutch).unwrap_or(Axis::Slider0);
        let clutch = mapping::pedal(w.axis(clutch_axis), &self.cfg) as f32 / 255.0;
        let clutch_to = match self.cfg.pedals.clutch_to.as_str() {
            "right_stick_y" => "sends right stick Y",
            "left_stick_y" => "sends left stick Y",
            _ => "not sent",
        };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            pedal_meter(ui, "Throttle", snap.pad.right_trigger as f32 / 255.0, THROTTLE, "sends RT");
            pedal_meter(ui, "Brake", snap.pad.left_trigger as f32 / 255.0, BRAKE, "sends LT");
            pedal_meter(ui, "Clutch", clutch, CLUTCH, clutch_to);
        });
        ui.add_space(18.0);

        section_title(ui, "Last 10 seconds");
        self.trace_plot(ui);
        ui.horizontal(|ui| {
            legend(ui, THROTTLE, "Throttle");
            legend(ui, BRAKE, "Brake");
            legend(ui, STEER, "Steering");
        });
        ui.add_space(18.0);

        section_title(ui, "Buttons");
        let pressed: Vec<u8> = (0..128u8).filter(|&b| w.button(b)).collect();
        let dpad = mapping::pov_to_dpad(w.pov[0]);
        if pressed.is_empty() && dpad == 0 {
            ui.label(RichText::new("Press a button on the wheel to see its number and what it sends.").color(TEXT_2));
        } else {
            ui.horizontal_wrapped(|ui| {
                for b in pressed {
                    let target = self
                        .cfg
                        .buttons
                        .iter()
                        .filter(|(_, v)| v.contains(&b))
                        .map(|(k, _)| xbox_label(k))
                        .collect::<Vec<_>>();
                    let to = if target.is_empty() { "not mapped".to_string() } else { target.join(", ") };
                    chip(ui, &format!("{b}"), &to);
                }
                if dpad != 0 {
                    chip(ui, "D-pad", &dpad_name(dpad));
                }
            });
        }
        ui.add_space(10.0);
        if self.cfg.trueforce.enabled {
            ui.add_space(14.0);
            section_title(ui, "TrueForce");
            let (line, color) = tf_line(&snap.tf, true);
            ui.horizontal(|ui| {
                if let TfState::Streaming { level } = snap.tf {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(160.0, 10.0), Sense::hover());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, CornerRadius::same(3), RAISED);
                    let w = rect.width() * level.clamp(0.0, 1.0);
                    p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, rect.height())), CornerRadius::same(3), ACCENT);
                }
                ui.label(RichText::new(line).color(color));
            });
            if self.cfg.trueforce.passthrough {
                let (l2, c2) = tap_line(&snap.tap, true);
                ui.label(RichText::new(l2).color(c2).small());
            }
        }
        let (l, s) = snap.rumble;
        if l > 0 || s > 0 {
            ui.label(RichText::new(format!("Game vibration: heavy {}%, light {}%", l as u32 * 100 / 255, s as u32 * 100 / 255)).color(TEXT_2));
        }
    }

    fn trace_plot(&self, ui: &mut Ui) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 150.0), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(6), RAISED);
        let inner = rect.shrink2(Vec2::new(10.0, 10.0));
        // Quarter guides and the steering center line.
        for f in [0.25f32, 0.5, 0.75] {
            let y = inner.bottom() - inner.height() * f;
            let c = if f == 0.5 { BORDER } else { Color32::from_rgb(0x2D, 0x2F, 0x35) };
            p.line_segment([Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(1.0, c));
        }
        let Some(last) = self.trace.back() else { return };
        let now = last.t;
        let x_of = |t: f64| inner.right() - ((now - t) / TRACE_SECONDS) as f32 * inner.width();
        let y_unit = |v: f32| inner.bottom() - v.clamp(0.0, 1.0) * inner.height();
        let y_steer = |v: f32| inner.center().y - v.clamp(-1.0, 1.0) * inner.height() * 0.5;

        let line = |pts: Vec<Pos2>, color: Color32, w: f32| {
            if pts.len() > 1 {
                p.add(Shape::line(pts, Stroke::new(w, color)));
            }
        };
        // Decimate to about one point per pixel.
        let step = (self.trace.len() as f32 / inner.width()).max(1.0) as usize;
        let samples: Vec<&Sample> = self.trace.iter().step_by(step).collect();
        line(samples.iter().map(|s| Pos2::new(x_of(s.t), y_unit(s.throttle))).collect(), THROTTLE, 2.0);
        line(samples.iter().map(|s| Pos2::new(x_of(s.t), y_unit(s.brake))).collect(), BRAKE, 2.0);
        line(samples.iter().map(|s| Pos2::new(x_of(s.t), y_steer(s.steer))).collect(), STEER, 1.5);
    }
}

fn section_title(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).font(FontId::new(15.0, FontFamily::Name(SEMIBOLD.into()))).color(TEXT_2));
}

fn readout(ui: &mut Ui, text: &str, color: Color32) {
    ui.label(RichText::new(text).font(FontId::new(28.0, FontFamily::Monospace)).color(color));
}

fn steering_bar(ui: &mut Ui, out: f32, raw: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), RAISED);
    let c = rect.center().x;
    let half = rect.width() * 0.5;
    // Output (what the game gets) as the filled bar.
    let x = c + out.clamp(-1.0, 1.0) * half;
    let fill = Rect::from_x_y_ranges(c.min(x)..=c.max(x), rect.y_range());
    p.rect_filled(fill, CornerRadius::same(4), STEER);
    // Physical wheel position as a thin marker, so deadzone and curve are visible.
    let mx = c + raw.clamp(-1.0, 1.0) * half;
    p.line_segment([Pos2::new(mx, rect.top() - 3.0), Pos2::new(mx, rect.bottom() + 3.0)], Stroke::new(2.0, TEXT));
    p.line_segment([Pos2::new(c, rect.top()), Pos2::new(c, rect.bottom())], Stroke::new(1.0, BORDER));
}

fn pedal_meter(ui: &mut Ui, name: &str, v: f32, color: Color32, sends: &str) {
    Frame::new().fill(PANEL).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(150.0);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 88.0), Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, CornerRadius::same(4), RAISED);
            let top = rect.bottom() - rect.height() * v.clamp(0.0, 1.0);
            p.rect_filled(Rect::from_x_y_ranges(rect.x_range(), top..=rect.bottom()), CornerRadius::same(4), color);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(name).color(TEXT));
                readout(ui, &format!("{:>3.0}%", v * 100.0), color);
                ui.label(RichText::new(sends).color(TEXT_2).small());
            });
        });
    });
}

fn legend(ui: &mut Ui, color: Color32, name: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
    ui.painter().line_segment([rect.left_center(), rect.right_center()], Stroke::new(3.0, color));
    ui.label(RichText::new(name).color(TEXT_2).small());
    ui.add_space(8.0);
}

fn chip(ui: &mut Ui, from: &str, to: &str) {
    Frame::new()
        .fill(RAISED)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(from).monospace().color(TEXT));
                ui.label(RichText::new("→").color(TEXT_2));
                ui.label(RichText::new(to).color(ACCENT));
            });
        });
}

fn dpad_name(bits: u16) -> String {
    let mut v = vec![];
    for (b, n) in [(XButtons::UP, "up"), (XButtons::DOWN, "down"), (XButtons::LEFT, "left"), (XButtons::RIGHT, "right")] {
        if bits & b != 0 {
            v.push(n);
        }
    }
    format!("D-pad {}", v.join("-"))
}

fn xbox_label(key: &str) -> String {
    match key {
        "a" | "b" | "x" | "y" => key.to_uppercase(),
        "lb" => "LB".into(),
        "rb" => "RB".into(),
        "back" => "Back".into(),
        "start" => "Start".into(),
        "lthumb" => "Left stick click".into(),
        "rthumb" => "Right stick click".into(),
        "guide" => "Guide".into(),
        "up" => "D-pad up".into(),
        "down" => "D-pad down".into(),
        "left" => "D-pad left".into(),
        "right" => "D-pad right".into(),
        other => other.into(),
    }
}

const XBOX_KEYS: [&str; 15] = [
    "a", "b", "x", "y", "lb", "rb", "back", "start", "lthumb", "rthumb", "guide", "up", "down", "left", "right",
];

fn button_fields(cfg: &Config) -> Vec<(String, String)> {
    XBOX_KEYS
        .iter()
        .map(|k| {
            let v = cfg.buttons.get(*k).map(|v| v.iter().map(u8::to_string).collect::<Vec<_>>().join(", "));
            (k.to_string(), v.unwrap_or_default())
        })
        .collect()
}

fn parse_buttons(s: &str) -> Option<Vec<u8>> {
    s.split([',', ' '])
        .filter(|t| !t.is_empty())
        .map(|t| t.parse::<u8>().ok().filter(|&n| n < 128))
        .collect()
}

// ---------- settings ----------

impl App {
    fn settings(&mut self, ui: &mut Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = Vec2::new(9.0, 5.0);
            for (tab, name) in [
                (Tab::Steering, "Steering"),
                (Tab::Pedals, "Pedals"),
                (Tab::Buttons, "Buttons"),
                (Tab::Feedback, "Feedback"),
                (Tab::Device, "App"),
            ] {
                let sel = self.tab == tab;
                let text = if sel { RichText::new(name).color(ON_ACCENT) } else { RichText::new(name).color(TEXT_2) };
                if ui.add(egui::Button::selectable(sel, text)).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.add_space(14.0);

        let bottom_h = 96.0;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - bottom_h)
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Steering => self.tab_steering(ui),
                Tab::Pedals => self.tab_pedals(ui),
                Tab::Buttons => self.tab_buttons(ui, snap),
                Tab::Feedback => self.tab_feedback(ui, snap),
                Tab::Device => self.tab_device(ui),
            });

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            if let Some((msg, ok, at)) = &self.notice {
                if at.elapsed().as_secs() < 6 {
                    ui.label(RichText::new(msg).color(if *ok { TEXT_2 } else { BRAKE }).small());
                }
            }
            let dirty = self.cfg != self.saved;
            let valid = self.cfg.validate();
            ui.horizontal(|ui| {
                let save = ui.add_enabled(dirty && valid.is_ok(), primary_button("Save"));
                if save.clicked() {
                    self.notice = Some(match config::save(&self.cfg, &self.path) {
                        Ok(()) => {
                            self.saved = self.cfg.clone();
                            (format!("Saved to {}", self.path.display()), true, Instant::now())
                        }
                        Err(e) => (e, false, Instant::now()),
                    });
                }
                if ui.add_enabled(dirty, secondary_button("Revert")).clicked() {
                    self.cfg = self.saved.clone();
                    self.button_text = button_fields(&self.cfg);
                }
                if ui.add(egui::Button::new(RichText::new("Defaults").color(TEXT_2)).frame(false)).clicked() {
                    self.cfg = config::defaults();
                    self.button_text = button_fields(&self.cfg);
                }
            });
            if let Err(e) = valid {
                ui.label(RichText::new(e).color(BRAKE).small());
            } else if dirty {
                ui.label(RichText::new("Changes are live. Save to keep them next time.").color(TEXT_2).small());
            }
            ui.separator();
        });
    }

    fn tab_steering(&mut self, ui: &mut Ui) {
        let s = &mut self.cfg.steering;
        setting(ui, "Range", "How much of the wheel's rotation reaches full lock. Lower it to steer harder with less turning. Set the physical rotation in G HUB.", |ui| {
            ui.add(egui::Slider::new(&mut s.range, 0.05..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)))
        });
        setting(ui, "Center deadzone", "Wheel travel ignored around center.", |ui| {
            ui.add(egui::Slider::new(&mut s.deadzone, 0.0..=0.25).custom_formatter(|v, _| format!("{:.1}%", v * 100.0)))
        });
        setting(ui, "Linearity", "1.0 is linear. Higher values make small movements around center gentler.", |ui| {
            ui.add(egui::Slider::new(&mut s.linearity, 0.5..=3.0).fixed_decimals(2))
        });
        setting(ui, "Invert steering", "Swap left and right.", |ui| ui.checkbox(&mut s.invert, "Inverted"));
    }

    fn tab_pedals(&mut self, ui: &mut Ui) {
        let p = &mut self.cfg.pedals;
        setting(ui, "Top deadzone", "Pedal travel ignored before the trigger starts to move.", |ui| {
            ui.add(egui::Slider::new(&mut p.deadzone, 0.0..=0.2).custom_formatter(|v, _| format!("{:.1}%", v * 100.0)))
        });
        setting(ui, "Clutch sends", "Xbox controllers have no clutch, so it can drive a spare stick axis.", |ui| {
            egui::ComboBox::from_id_salt("clutch_to")
                .selected_text(match p.clutch_to.as_str() {
                    "right_stick_y" => "Right stick Y",
                    "left_stick_y" => "Left stick Y",
                    _ => "Nothing",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.clutch_to, "none".into(), "Nothing");
                    ui.selectable_value(&mut p.clutch_to, "right_stick_y".into(), "Right stick Y");
                    ui.selectable_value(&mut p.clutch_to, "left_stick_y".into(), "Left stick Y");
                })
                .response
        });
        setting(ui, "Pedals read high when released", "On for the G923. Turn off if the pedals act reversed.", |ui| {
            ui.checkbox(&mut p.inverted, "Inverted pedals")
        });
        ui.add_space(4.0);
        ui.label(RichText::new("Axis assignment").color(TEXT));
        for (label, val) in [("Throttle", &mut p.throttle), ("Brake", &mut p.brake), ("Clutch", &mut p.clutch)] {
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 24.0], egui::Label::new(RichText::new(label).color(TEXT_2)));
                egui::ComboBox::from_id_salt(label).selected_text(val.as_str()).show_ui(ui, |ui| {
                    for a in ["x", "y", "z", "rx", "ry", "rz", "slider0", "slider1"] {
                        ui.selectable_value(val, a.to_string(), a);
                    }
                });
            });
        }
    }

    fn tab_buttons(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let pressed: Vec<String> = snap
            .wheel
            .map(|w| (0..128u8).filter(|&b| w.button(b)).map(|b| b.to_string()).collect())
            .unwrap_or_default();
        ui.label(
            RichText::new(if pressed.is_empty() {
                "Press a wheel button to see its number here. Several numbers can share one Xbox button, separated by commas.".to_string()
            } else {
                format!("Pressed now: {}", pressed.join(", "))
            })
            .color(if pressed.is_empty() { TEXT_2 } else { ACCENT }),
        );
        ui.add_space(8.0);
        egui::Grid::new("buttons").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            for (key, text) in self.button_text.iter_mut() {
                ui.label(xbox_label(key));
                let ok = parse_buttons(text).is_some();
                let edit = egui::TextEdit::singleline(text).desired_width(120.0).hint_text("none");
                let edit = if ok { edit } else { edit.text_color(BRAKE) };
                if ui.add(edit).changed() {
                    if let Some(v) = parse_buttons(text) {
                        if v.is_empty() {
                            self.cfg.buttons.remove(key.as_str());
                        } else {
                            self.cfg.buttons.insert(key.clone(), v);
                        }
                    }
                }
                ui.end_row();
            }
        });
    }

    fn tab_feedback(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
        {
            let f = &mut self.cfg.ffb;
            setting(ui, "Force feedback", "Turning this off frees the wheel for games that drive it directly. Takes effect on reconnect.", |ui| {
                ui.checkbox(&mut f.enabled, "On")
            });
            setting(ui, "Centering spring", "Pulls the wheel back to center. Xbox games send no steering force, so this gives the wheel weight.", |ui| {
                ui.add(egui::Slider::new(&mut f.spring, 0.0..=1.0).custom_formatter(pct))
            });
            setting(ui, "Damper", "Resistance to fast turning.", |ui| {
                ui.add(egui::Slider::new(&mut f.damper, 0.0..=1.0).custom_formatter(pct))
            });
            setting(ui, "Game vibration", "How strongly controller rumble from the game is felt through the wheel.", |ui| {
                ui.add(egui::Slider::new(&mut f.rumble_gain, 0.0..=1.0).custom_formatter(pct))
            });
            setting(ui, "Overall strength", "Scales every force above.", |ui| {
                ui.add(egui::Slider::new(&mut f.gain, 0.0..=1.0).custom_formatter(pct))
            });
        }

        ui.separator();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("TrueForce").color(TEXT));
            ui.label(RichText::new("beta").color(ACCENT).small());
        });
        ui.label(
            RichText::new("Plays game audio (engine, kerbs, impacts) through the wheel. G HUB must be closed. While it runs, the G923 ignores the game's own force feedback and uses the spring, damper and vibration above.")
                .color(TEXT_2)
                .small(),
        );
        ui.add_space(4.0);
        let t = &mut self.cfg.trueforce;
        ui.checkbox(&mut t.enabled, "Play game audio through the wheel");
        let (line, color) = tf_line(&snap.tf, t.enabled);
        ui.label(RichText::new(line).color(color).small());
        ui.add_space(10.0);
        ui.add_enabled_ui(t.enabled, |ui| {
            setting(ui, "Audio strength", "How strongly game sound is felt.", |ui| {
                ui.add(egui::Slider::new(&mut t.audio_gain, 0.0..=1.0).custom_formatter(pct))
            });
            setting(ui, "Highest frequency", "Lower keeps engine rumble and cuts music and hiss.", |ui| {
                ui.add(egui::Slider::new(&mut t.cutoff_hz, 60.0..=1000.0).suffix(" Hz").fixed_decimals(0))
            });
            setting(ui, "Wheel rotation", "Sent to the wheel when TrueForce starts. The G923 turns up to 900 degrees.", |ui| {
                ui.add(egui::Slider::new(&mut t.range_deg, 180.0..=900.0).suffix("°").fixed_decimals(0))
            });
            setting(ui, "Reverse steering force", "Turn on if the wheel is pushed away from center while TrueForce runs.", |ui| {
                ui.checkbox(&mut t.reverse_force, "Reversed")
            });

            ui.add_space(4.0);
            ui.label(RichText::new("Game force feedback").color(TEXT));
            ui.label(
                RichText::new("Reads the force the game sends to the wheel off the USB bus (USBPcap) and keeps it in the TrueForce stream. Without it, games with their own force feedback go limp while TrueForce runs.")
                    .color(TEXT_2)
                    .small(),
            );
            ui.checkbox(&mut t.passthrough, "Keep the game's force feedback");
            let (line, color) = tap_line(&snap.tap, t.passthrough);
            ui.label(RichText::new(line).color(color).small());
            match snap.tap {
                TapView::NeedsAdmin if t.passthrough => {
                    if ui.add(secondary_button("Restart as administrator")).clicked() {
                        #[cfg(windows)]
                        crate::ffbtap::restart_as_admin();
                    }
                }
                TapView::NotInstalled if t.passthrough => {
                    ui.hyperlink_to("Download USBPcap", "https://desowin.org/usbpcap/");
                }
                _ => {}
            }
            ui.add_space(10.0);
            ui.add_enabled_ui(t.passthrough, |ui| {
                setting(ui, "Game forces", "Road feel, kerbs and collisions the game sends as forces.", |ui| {
                    ui.add(egui::Slider::new(&mut t.game_force, 0.0..=1.0).custom_formatter(pct))
                });
                setting(ui, "Game centering spring", "", |ui| {
                    ui.add(egui::Slider::new(&mut t.game_spring, 0.0..=1.0).custom_formatter(pct))
                });
                setting(ui, "Game damper", "", |ui| ui.add(egui::Slider::new(&mut t.game_damper, 0.0..=1.0).custom_formatter(pct)));
                setting(ui, "Game friction", "", |ui| ui.add(egui::Slider::new(&mut t.game_friction, 0.0..=1.0).custom_formatter(pct)));
            });
        });
    }

    fn tab_device(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Wheel name contains").color(TEXT));
        ui.add(egui::TextEdit::singleline(&mut self.cfg.device.name_contains).desired_width(220.0));
        ui.label(RichText::new("G923Uni connects to the first controller whose name includes this text. To see exact names, run:").color(TEXT_2).small());
        ui.label(RichText::new("g923uni --list").monospace().color(TEXT_2));
        ui.add_space(14.0);
        setting(ui, "Update rate", "How often the wheel is read and the virtual controller updated.", |ui| {
            ui.add(egui::Slider::new(&mut self.cfg.timing.rate_hz, 60..=1000).suffix(" Hz"))
        });

        ui.separator();
        ui.add_space(6.0);
        ui.label(RichText::new("Updates").color(TEXT));
        ui.label(RichText::new(format!("You have v{}.", env!("CARGO_PKG_VERSION"))).color(TEXT_2));
        let state = self.updater.state();
        let (line, color) = match &state {
            updater::State::Idle => ("Not checked yet.".to_string(), TEXT_2),
            updater::State::Checking => ("Checking GitHub...".to_string(), TEXT_2),
            updater::State::UpToDate => ("This is the newest version.".to_string(), THROTTLE),
            updater::State::Available(r) => (format!("v{} is available.", r.version), ACCENT),
            updater::State::Downloading { version, percent } => (format!("Downloading v{version}: {percent}%"), TEXT_2),
            updater::State::Ready { version } => (format!("v{version} is installed. Restart to use it."), THROTTLE),
            updater::State::Failed(e) => (format!("Update failed: {e}"), BRAKE),
        };
        ui.label(RichText::new(line).color(color));
        if let updater::State::Available(r) = &state {
            if !r.notes.trim().is_empty() {
                egui::ScrollArea::vertical().id_salt("notes").max_height(120.0).show(ui, |ui| {
                    ui.label(RichText::new(r.notes.trim()).color(TEXT_2).small());
                });
            }
            ui.hyperlink_to("Release page", &r.url);
        }
        ui.horizontal(|ui| {
            match state.clone() {
                updater::State::Available(r) => {
                    if ui.add(primary_button("Download and install")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.updater.install(r, move || ctx.request_repaint());
                    }
                }
                updater::State::Ready { .. } => {
                    if ui.add(primary_button("Restart now")).clicked() {
                        self.bridge.stop();
                        updater::restart();
                    }
                }
                _ => {
                    let busy = self.updater.busy();
                    if ui.add_enabled(!busy, secondary_button("Check now")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.updater.check(self.cfg.updates.include_prereleases, move || ctx.request_repaint());
                    }
                }
            }
        });
        ui.add_space(6.0);
        ui.checkbox(&mut self.cfg.updates.check_on_start, "Check when the app opens");
        ui.checkbox(&mut self.cfg.updates.include_prereleases, "Include pre-releases");
        ui.label(RichText::new("Updates come from github.com/MrRobotto512/G923Uni and are checked against GitHub's published SHA-256 before they replace this exe.").color(TEXT_2).small());
        ui.add_space(10.0);
        ui.label(RichText::new(format!("Settings file: {}", self.path.display())).color(TEXT_2).small());
        ui.add_space(12.0);
    }
}

/// One labeled setting: name, control, then a hint underneath.
fn setting(ui: &mut Ui, name: &str, hint: &str, control: impl FnOnce(&mut Ui) -> egui::Response) {
    ui.label(RichText::new(name).color(TEXT));
    control(ui);
    if !hint.is_empty() {
        ui.label(RichText::new(hint).color(TEXT_2).small());
    }
    ui.add_space(14.0);
}
