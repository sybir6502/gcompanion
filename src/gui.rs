//! The window: the guitarist's name, the recorders found (join one with a click), the
//! recording light and clock, the pedals, the guitar input and its levels, and the two
//! headphone faders ("mix" and "me").

use std::net::SocketAddr;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::audio::{Audio, Monitor, NO_PEDAL, pedal_of};
use crate::config::{Config, MAX_BUFFER};
use crate::discovery::{Discovery, Found, pick_input};
use crate::link::Link;
use crate::pedals::{self, WahState};

/// The guitar is one channel.
const CHANNELS: usize = 1;
/// Xruns in one window of this length mean the buffer is too small for this computer.
const XRUN_WINDOW: Duration = Duration::from_secs(10);
const XRUNS_TOO_MANY: u64 = 3;

/// Narrowest room for the pedals: one card.
const CARD_ROW: f32 = 220.0;
/// Pedal settings are saved this long after the last change.
const SAVE_AFTER: Duration = Duration::from_secs(2);

const FADER_MIN_DB: f32 = -60.0;
const FADER_MAX_DB: f32 = 10.0;
const METER_FLOOR: f32 = -60.0;
const METER_TOP: f32 = 6.0;
const METER_FALL: f32 = 30.0;
/// The transport state counts as unknown when no message came for this long.
const TRANSPORT_TIMEOUT: Duration = Duration::from_secs(3);

const GREEN: Color32 = Color32::from_rgb(70, 190, 90);
const YELLOW: Color32 = Color32::from_rgb(230, 190, 40);
const RED: Color32 = Color32::from_rgb(220, 50, 50);
const ORANGE: Color32 = Color32::from_rgb(240, 140, 40);

fn fader_gain(db: f32) -> f32 {
    if db > FADER_MIN_DB {
        10f32.powf(db.min(FADER_MAX_DB) / 20.0)
    } else {
        0.0
    }
}

fn to_db(peak: f32) -> f32 {
    if peak > 0.0 {
        20.0 * peak.log10()
    } else {
        f32::NEG_INFINITY
    }
}

pub struct App {
    audio: Audio,
    discovery: Result<Discovery, String>,
    config: Config,
    link: Option<Link>,
    /// The user left the recorder: do not join it again by itself.
    left: bool,
    message: String,
    mix_db: f32,
    self_db: f32,
    /// Guitar in, after the pedals, monitor mix.
    meters: [f32; 3],
    last_frame: Instant,
    last_second: Instant,
    /// Connect ports by itself (off with `--no-connect`).
    connect: bool,
    capture_ports: Vec<String>,
    /// Pedal settings not yet taken by the audio thread / not yet saved.
    pedals_unsent: bool,
    pedals_changed: Option<Instant>,
    midi_seen: Option<Instant>,
    /// Start of the current xrun window and the count at its start.
    xrun_window: (Instant, u64),
}

/// The window icon (X11; on Wayland the desktop takes it from `gcompanion.desktop`).
fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/gcompanion-256.png"))
        .unwrap_or_default()
}

/// Runs the window until it is closed.
pub fn run(audio: Audio, config: Config, connect: bool) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("gcompanion")
            .with_app_id("gcompanion")
            .with_inner_size([1200.0, 880.0])
            .with_min_inner_size([800.0, 620.0])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        "gcompanion",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(App {
                audio,
                discovery: Discovery::start()
                    .map_err(|e| format!("nie mogę nasłuchiwać recorderów na porcie 9499: {e}")),
                config,
                link: None,
                left: false,
                message: String::new(),
                mix_db: 0.0,
                self_db: 0.0,
                meters: [f32::NEG_INFINITY; 3],
                last_frame: Instant::now(),
                last_second: Instant::now() - Duration::from_secs(2),
                connect,
                capture_ports: Vec::new(),
                pedals_unsent: false,
                pedals_changed: None,
                midi_seen: None,
                // The first seconds are left out: PipeWire switching the buffer clicks.
                xrun_window: (Instant::now() + Duration::from_secs(5), 0),
            }))
        }),
    )
}

/// The error alone in a window, when the program cannot start (e.g. no sound server).
pub fn error_window(text: String) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("gcompanion")
            .with_app_id("gcompanion")
            .with_inner_size([520.0, 200.0]),
        ..Default::default()
    };
    eframe::run_ui_native("gcompanion", options, move |ui, _| {
        ui.ctx().set_visuals(egui::Visuals::dark());
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Nie mogę uruchomić dźwięku");
            ui.add_space(8.0);
            ui.label(&text);
        });
    })
}

impl App {
    fn found(&self) -> Vec<Found> {
        self.discovery
            .as_ref()
            .map_or_else(|_| Vec::new(), Discovery::list)
    }

    /// Joins recorder `f` on a free input.
    fn join(&mut self, f: &Found) {
        if let Some(link) = self.link.take() {
            link.close(&mut self.audio);
        }
        if f.announce.rate != self.audio.sample_rate {
            self.message = format!(
                "Recorder pracuje z {} Hz, a ten komputer z {} Hz - ustawcie to samo",
                f.announce.rate, self.audio.sample_rate
            );
            return;
        }
        let channels = CHANNELS;
        let Some(input) = pick_input(&f.announce, &self.config.name, channels) else {
            self.message = "Recorder nie ma wolnego wejścia".into();
            return;
        };
        let dest = SocketAddr::new(f.ip, input.port);
        match Link::open(
            &mut self.audio,
            dest,
            f.session(),
            channels,
            &self.config.name,
        ) {
            Ok(link) => {
                self.link = Some(link);
                self.left = false;
                self.message.clear();
                self.config.last_session = Some(f.session().to_string());
                self.config.save();
            }
            Err(e) => self.message = format!("Nie udało się połączyć: {e:#}"),
        }
    }

    fn leave(&mut self) {
        if let Some(link) = self.link.take() {
            link.close(&mut self.audio);
        }
        self.left = true;
    }

    /// Joins the recorder of the last session again when it shows up.
    fn rejoin(&mut self, found: &[Found]) {
        if self.link.is_some() || self.left {
            return;
        }
        let Some(last) = self.config.last_session.clone() else {
            return;
        };
        if let Some(f) = found.iter().find(|f| f.session() == last) {
            let f = f.clone();
            self.join(&f);
        }
    }

    fn poll(&mut self) {
        self.audio.collect();
        if let Some(link) = self.link.as_mut() {
            link.poll();
        }
        if self.last_second.elapsed() >= Duration::from_secs(1) {
            self.last_second = Instant::now();
            self.audio.measure_latency();
            self.capture_ports = self.audio.capture_ports();
            self.watch_xruns();
            if self.connect {
                // A MIDI pedal plugged in now gets connected too.
                self.audio.connect_midi();
            }
        }
        if self.pedals_unsent {
            self.pedals_unsent = !self.audio.set_pedals(&self.config.pedals);
        }
        if self
            .pedals_changed
            .is_some_and(|t| t.elapsed() >= SAVE_AFTER)
        {
            self.pedals_changed = None;
            self.config.save();
        }
        let pedal = pedal_of(self.audio.monitor.wah_pedal.load(Relaxed));
        if pedal != self.config.wah_pedal {
            self.config.wah_pedal = pedal;
            self.config.save();
        }
        if self.audio.monitor.midi_seen.swap(false, Relaxed) {
            self.midi_seen = Some(Instant::now());
        }
        let m = &self.audio.monitor;
        Monitor::set(&m.mix_gain, fader_gain(self.mix_db));
        Monitor::set(&m.self_gain, fader_gain(self.self_db));
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.5);
        self.last_frame = now;
        for (meter, peak) in
            self.meters
                .iter_mut()
                .zip([&m.input_peak, &m.output_peak, &m.mix_peak])
        {
            let db = to_db(Monitor::take_peak(peak));
            *meter = if db >= *meter {
                db
            } else {
                (*meter - METER_FALL * dt).max(db)
            };
        }
    }

    /// Too many xruns: a twice larger buffer from the next start on.
    fn watch_xruns(&mut self) {
        let (since, count) = self.xrun_window;
        if since.elapsed() < XRUN_WINDOW {
            return;
        }
        let xruns = self.audio.monitor.xruns.load(Relaxed);
        self.xrun_window = (Instant::now(), xruns);
        let buffer = self.audio.buffer_size();
        if xruns.saturating_sub(count) >= XRUNS_TOO_MANY
            && buffer >= self.config.buffer
            && self.config.buffer < MAX_BUFFER
        {
            self.config.buffer = (buffer * 2).min(MAX_BUFFER);
            self.config.save();
            self.message = format!(
                "Komputer nie nadąża z buforem {buffer} - słychać przerwy. Uruchom program \
                 ponownie: będzie bufor {} (trochę większe opóźnienie).",
                self.config.buffer
            );
        }
    }

    fn name_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Twoje imię").size(16.0));
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.config.name)
                    .char_limit(24)
                    .desired_width(220.0),
            );
            if r.lost_focus() {
                let name = self.config.name.trim().to_string();
                self.config.name = if name.is_empty() {
                    "muzyk".into()
                } else {
                    name
                };
                self.config.save();
                if let Some(link) = self.link.as_mut() {
                    link.rename(&self.config.name);
                }
            }
            r.on_hover_text("Tak recorder podpisze Twoją ścieżkę");
        });
    }

    fn recorder(&mut self, ui: &mut egui::Ui, found: &[Found]) {
        if let Some(link) = &self.link {
            let tracks = link.own_tracks();
            let tracks = match tracks.as_slice() {
                [] => String::new(),
                [t] => format!(", ścieżka {t}"),
                [a, .., b] => format!(", ścieżki {a}–{b}"),
            };
            let mut leave = false;
            ui.horizontal(|ui| {
                let (color, text) = if link.answered() {
                    (GREEN, format!("Połączono: {}", link.session))
                } else {
                    (YELLOW, format!("Łączę z: {}…", link.session))
                };
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 6.0, color);
                ui.label(RichText::new(text).size(18.0).strong());
                if ui.button("Rozłącz").clicked() {
                    leave = true;
                }
            });
            ui.label(
                RichText::new(format!(
                    "{} · wejście :{}{tracks}",
                    link.dest.ip(),
                    link.dest.port()
                ))
                .weak(),
            );
            if leave {
                self.leave();
            }
            return;
        }
        match &self.discovery {
            Err(e) => {
                ui.colored_label(ORANGE, e);
                return;
            }
            Ok(_) if found.is_empty() => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Szukam recordera w sieci…").size(16.0));
                });
                ui.label(
                    RichText::new("Recorder musi działać w tej samej sieci (Wi-Fi albo kabel).")
                        .weak(),
                );
                return;
            }
            Ok(_) => {}
        }
        ui.label(RichText::new("Znalezione sesje").size(16.0).strong());
        let mut join = None;
        for f in found {
            let input = pick_input(&f.announce, &self.config.name, CHANNELS);
            ui.horizontal(|ui| {
                ui.label(RichText::new(f.session()).size(16.0));
                ui.label(RichText::new(f.ip.to_string()).weak());
                match input {
                    Some(_) => {
                        if ui.button(RichText::new("Dołącz").strong()).clicked() {
                            join = Some(f.clone());
                        }
                    }
                    None => {
                        ui.colored_label(ORANGE, "brak wolnego wejścia");
                    }
                }
            });
        }
        if let Some(f) = join {
            self.join(&f);
        }
    }

    /// The big light: recording, playing or stopped, with the song's clock.
    fn transport(&self, ui: &mut egui::Ui) {
        let state = self
            .link
            .as_ref()
            .and_then(|l| l.transport)
            .filter(|(_, at)| at.elapsed() < TRANSPORT_TIMEOUT);
        let (fill, icon, text, clock) = match state {
            Some((t, at)) => {
                let mut seconds = t.seconds();
                // Between messages the clock runs on by itself.
                if t.playing() || t.recording() {
                    seconds += at.elapsed().as_secs_f64();
                }
                let clock = format!(
                    "{:02}:{:04.1}",
                    (seconds / 60.0).floor() as u64,
                    seconds % 60.0
                );
                if t.recording() {
                    (RED, Some(Icon::Record), "NAGRYWANIE", clock)
                } else if t.playing() {
                    (
                        Color32::from_rgb(40, 120, 60),
                        Some(Icon::Play),
                        "odtwarzanie",
                        clock,
                    )
                } else {
                    (Color32::from_gray(45), Some(Icon::Stop), "stop", clock)
                }
            }
            None => (Color32::from_gray(30), None, "nie połączono", String::new()),
        };
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 64.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(10), fill);
        let mut x = rect.left() + 20.0;
        if let Some(icon) = icon {
            paint_icon(p, icon, Pos2::new(x + 14.0, rect.center().y), 14.0);
            x += 44.0;
        }
        p.text(
            Pos2::new(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(28.0),
            Color32::WHITE,
        );
        p.text(
            rect.right_center() - Vec2::new(20.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            clock,
            egui::FontId::monospace(28.0),
            Color32::WHITE,
        );
    }

    /// The sound card input the guitar is plugged into.
    fn input(&mut self, ui: &mut egui::Ui) {
        let current = self.config.input.clone();
        let shown = |p: &Option<String>| {
            p.as_deref()
                .map_or("pierwsze wejście karty".to_string(), short_port)
        };
        let mut chosen = None;
        ui.vertical(|ui| {
            ui.label(RichText::new("Gitara podłączona do").size(16.0));
            egui::ComboBox::from_id_salt("input")
                .selected_text(shown(&current))
                .width(280.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(current.is_none(), shown(&None))
                        .clicked()
                    {
                        chosen = Some(None);
                    }
                    for port in &self.capture_ports {
                        let selected = current.as_deref() == Some(port.as_str());
                        if ui
                            .selectable_label(selected, short_port(port))
                            .on_hover_text(port)
                            .clicked()
                        {
                            chosen = Some(Some(port.clone()));
                        }
                    }
                });
        });
        if let Some(input) = chosen
            && input != current
        {
            self.config.input = input;
            self.config.save();
            if self.connect {
                self.audio.connect_guitar(self.config.input.as_deref());
            }
        }
    }

    fn pedals(&mut self, ui: &mut egui::Ui) {
        let m = &self.audio.monitor;
        let wah = WahState {
            position: Monitor::get(&m.wah_position),
            pedal: self.config.wah_pedal,
            midi_seen: self
                .midi_seen
                .is_some_and(|t| t.elapsed() < Duration::from_millis(300)),
        };
        ui.label(RichText::new("Efekty").size(18.0).strong())
            .on_hover_text("Gitara przechodzi przez efekty po kolei, od 1. do ostatniego");
        let actions = pedals::board(ui, &mut self.config.pedals, &wah);
        if actions.changed {
            self.pedals_unsent = !self.audio.set_pedals(&self.config.pedals);
            self.pedals_changed = Some(Instant::now());
        }
        if let Some(position) = actions.wah {
            self.audio.set_wah(position);
        }
        if actions.relearn {
            self.audio.monitor.wah_pedal.store(NO_PEDAL, Relaxed);
            self.config.wah_pedal = None;
            self.config.save();
        }
    }

    fn levels(&mut self, ui: &mut egui::Ui, h: f32) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            ui.vertical(|ui| {
                ui.label(RichText::new("Gitara").size(18.0).strong())
                    .on_hover_text(
                        "Poziom gitary na wejściu karty. Czerwone = za głośno: \
                     skręć wzmocnienie na karcie dźwiękowej.",
                    );
                ui.label(RichText::new(level_text(self.meters[0])).monospace());
                meter(ui, self.meters[0], Vec2::new(22.0, h));
            });
            ui.vertical(|ui| {
                ui.label(RichText::new("Z efektami").size(18.0).strong())
                    .on_hover_text(
                        "Poziom tego, co idzie do recordera. Czerwone = za głośno: \
                     ścisz „Głośność” w przesterach.",
                    );
                ui.label(RichText::new(level_text(self.meters[1])).monospace());
                meter(ui, self.meters[1], Vec2::new(22.0, h));
            });
            fader(
                ui,
                "Miks",
                "Głośność tego, co przychodzi z recordera (reszta zespołu)",
                &mut self.mix_db,
                self.meters[2],
                h,
            );
            fader(
                ui,
                "Ja",
                "Głośność Twojej gitary w słuchawkach (bez opóźnienia sieci)",
                &mut self.self_db,
                self.meters[1],
                h,
            );
        });
    }

    fn status(&self, ui: &mut egui::Ui) {
        let xruns = self.audio.monitor.xruns.load(Relaxed);
        let buffer = self.audio.buffer_size();
        let mut parts = vec![format!(
            "bufor dźwięku {buffer} ({:.1} ms)",
            buffer as f64 * 1000.0 / self.audio.sample_rate as f64
        )];
        if let Some(link) = &self.link {
            let rx = link.rx.snapshot();
            if rx.stream != 0 {
                let ms = |f: i64| f as f64 * 1000.0 / self.audio.sample_rate as f64;
                parts.push(format!(
                    "bufor {:.1} ms, zgubione {}, ukryte ramki {}",
                    ms(rx.fill),
                    rx.lost,
                    rx.concealed_frames
                ));
            }
            if rx.rtt_us > 0 {
                parts.push(format!("ping {:.1} ms", rx.rtt_us as f64 / 1000.0));
            }
            if let Some(w) = &link.rt_warning {
                ui.colored_label(
                    ORANGE,
                    "Wątki sieciowe bez priorytetu czasu rzeczywistego - możliwe trzaski. \
                     Naprawa: sudo usermod -aG pipewire $USER, potem wyloguj się i zaloguj.",
                )
                .on_hover_text(w);
            }
        }
        if xruns > 0 {
            parts.push(format!("przerwy dźwięku (xrun): {xruns}"));
        }
        ui.label(
            RichText::new(format!(
                "{} Hz · {}",
                self.audio.sample_rate,
                parts.join(" · ")
            ))
            .small()
            .weak(),
        );
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        let found = self.found();
        self.rejoin(&found);
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);
            self.name_row(ui);
            ui.add_space(10.0);
            self.recorder(ui, &found);
            if !self.message.is_empty() {
                ui.colored_label(ORANGE, &self.message);
            }
            ui.add_space(8.0);
            self.transport(ui);
            ui.add_space(8.0);
            // Pedals on the left, the input and the headphones on the right.
            let side = 300.0;
            let height = ui.available_height();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - side - 24.0).max(CARD_ROW));
                    egui::ScrollArea::vertical()
                        .id_salt("pedals")
                        .max_height(height)
                        .show(ui, |ui| self.pedals(ui));
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(side);
                    self.input(ui);
                    ui.add_space(10.0);
                    self.levels(ui, (height - 160.0).clamp(150.0, 420.0));
                    ui.add_space(6.0);
                    self.status(ui);
                });
            });
        });
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.config.save();
        if let Some(link) = self.link.take() {
            link.close(&mut self.audio);
        }
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Record,
    Play,
    Stop,
}

/// Transport symbols, drawn (the font has no such glyphs).
fn paint_icon(p: &egui::Painter, icon: Icon, c: Pos2, r: f32) {
    match icon {
        Icon::Record => {
            p.circle_filled(c, r, Color32::WHITE);
        }
        Icon::Play => {
            let pts = vec![
                c + Vec2::new(-r * 0.7, -r),
                c + Vec2::new(r, 0.0),
                c + Vec2::new(-r * 0.7, r),
            ];
            p.add(egui::Shape::convex_polygon(
                pts,
                Color32::WHITE,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(c, Vec2::splat(r * 1.6)),
                2.0,
                Color32::WHITE,
            );
        }
    }
}

/// A JACK port name without the long device prefix PipeWire gives it.
fn short_port(port: &str) -> String {
    let (device, channel) = port.rsplit_once(':').unwrap_or(("", port));
    let device = device
        .trim_start_matches("alsa_input.")
        .split(['.', '-'])
        .filter(|w| !w.is_empty() && *w != "usb" && *w != "pci")
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");
    if device.is_empty() {
        channel.to_string()
    } else {
        format!("{device}: {channel}")
    }
}

fn level_text(db: f32) -> String {
    if db <= METER_FLOOR {
        "−∞".into()
    } else {
        format!("{db:+.1} dB")
    }
}

/// A vertical level meter: green, yellow from −12 dB, red from −1 dB, a mark at 0 dB.
fn meter(ui: &mut egui::Ui, db: f32, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, Color32::from_gray(30));
    let pos = |d: f32| ((d - METER_FLOOR) / (METER_TOP - METER_FLOOR)).clamp(0.0, 1.0);
    let y = rect.bottom() - rect.height() * pos(db);
    let color = if db > -1.0 {
        RED
    } else if db > -12.0 {
        YELLOW
    } else {
        GREEN
    };
    p.rect_filled(
        Rect::from_min_max(Pos2::new(rect.left(), y), rect.max),
        2.0,
        color,
    );
    let zero = rect.bottom() - rect.height() * pos(0.0);
    p.line_segment(
        [Pos2::new(rect.left(), zero), Pos2::new(rect.right(), zero)],
        Stroke::new(1.0, Color32::GRAY),
    );
}

/// A vertical fader with a meter; double click sets 0 dB.
fn fader(ui: &mut egui::Ui, name: &str, help: &str, db: &mut f32, level: f32, h: f32) {
    ui.vertical(|ui| {
        ui.label(RichText::new(name).size(18.0).strong())
            .on_hover_text(help);
        let text = if *db <= FADER_MIN_DB {
            "−∞".to_string()
        } else {
            format!("{db:+.1} dB")
        };
        ui.label(RichText::new(text).monospace());
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = h;
            let r = ui
                .add(
                    egui::Slider::new(db, FADER_MIN_DB..=FADER_MAX_DB)
                        .vertical()
                        .show_value(false),
                )
                .on_hover_text(format!("{help}\nDwuklik: 0 dB"));
            if r.double_clicked() {
                *db = 0.0;
            }
            meter(ui, level, Vec2::new(10.0, h));
        });
    });
}
