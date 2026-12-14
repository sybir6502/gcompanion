//! The pedals in the window: one card per pedal, in chain order (the guitar goes from
//! the first to the last). Each card has its on/off switch, its knobs and arrows that
//! move it along the chain.

use dsp::{DriveSettings, Pedal, PedalboardSettings};
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};

const CARD_WIDTH: f32 = 190.0;

/// What the wah card shows besides its settings.
pub struct WahState {
    pub position: f32,
    /// MIDI channel (0-15) and controller of the pedal.
    pub pedal: Option<(u8, u8)>,
    /// A MIDI controller moved lately.
    pub midi_seen: bool,
}

/// What the player did on the board this frame.
#[derive(Default)]
pub struct Actions {
    /// Settings changed (switch, knob or order).
    pub changed: bool,
    /// The wah was moved with the mouse.
    pub wah: Option<f32>,
    /// Assign another MIDI pedal to the wah.
    pub relearn: bool,
}

fn name(p: Pedal) -> &'static str {
    match p {
        Pedal::Wah => "Wah-wah",
        Pedal::OctaveFuzz => "Fuzz oktawowy",
        Pedal::Fuzz => "Fuzz",
        Pedal::Boost => "Boost",
        Pedal::Overdrive => "Overdrive",
        Pedal::Distortion => "Distortion",
        Pedal::Chorus => "Chorus",
        Pedal::Flanger => "Flanger",
        Pedal::Delay => "Delay",
    }
}

fn help(p: Pedal) -> &'static str {
    match p {
        Pedal::Wah => "Filtr przesuwany pedałem ekspresji (MIDI) albo suwakiem „pozycja”",
        Pedal::OctaveFuzz => "Fuzz z dodaną oktawą w górę - najlepiej brzmi na wyższych strunach",
        Pedal::Fuzz => "Bardzo mocny, „włochaty” przester",
        Pedal::Boost => "Czyste podbicie głośności, bez przesteru",
        Pedal::Overdrive => "Łagodny przester środka pasma, bas zostaje czysty",
        Pedal::Distortion => "Ostry, mocny przester całego pasma",
        Pedal::Chorus => "Druga, lekko rozstrojona gitara obok pierwszej",
        Pedal::Flanger => "Przesuwający się w górę i w dół filtr grzebieniowy („odrzutowiec”)",
        Pedal::Delay => "Echo: powtórzenia tego, co grasz",
    }
}

/// The colour of a pedal's box, like real pedals have.
fn color(p: Pedal) -> Color32 {
    match p {
        Pedal::Wah => Color32::from_rgb(140, 140, 155),
        Pedal::OctaveFuzz => Color32::from_rgb(150, 90, 30),
        Pedal::Fuzz => Color32::from_rgb(200, 110, 30),
        Pedal::Boost => Color32::from_rgb(170, 40, 40),
        Pedal::Overdrive => Color32::from_rgb(40, 140, 70),
        Pedal::Distortion => Color32::from_rgb(190, 150, 30),
        Pedal::Chorus => Color32::from_rgb(40, 110, 170),
        Pedal::Flanger => Color32::from_rgb(120, 60, 150),
        Pedal::Delay => Color32::from_rgb(30, 130, 130),
    }
}

/// The whole board; returns what changed.
pub fn board(ui: &mut egui::Ui, s: &mut PedalboardSettings, wah: &WahState) -> Actions {
    let mut actions = Actions::default();
    let mut swap = None;
    let gap = 10.0;
    // Card, its margins and border.
    let outer = CARD_WIDTH + 24.0;
    let per_row = ((ui.available_width() + gap) / (outer + gap))
        .floor()
        .max(1.0) as usize;
    let count = s.order.len();
    for first in (0..count).step_by(per_row) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for k in first..(first + per_row).min(count) {
                let p = s.order[k];
                let moves = (k > 0, k + 1 < count);
                let (changed, step) = card(ui, s, p, k + 1, moves, wah, &mut actions);
                actions.changed |= changed;
                if let Some(step) = step {
                    swap = Some((k, step));
                }
            }
        });
        ui.add_space(gap);
    }
    if let Some((k, step)) = swap {
        let other = if step < 0 { k - 1 } else { k + 1 };
        s.order.swap(k, other);
        actions.changed = true;
    }
    actions
}

/// One pedal's card. Returns whether its settings changed and a move (−1 or 1) along
/// the chain.
fn card(
    ui: &mut egui::Ui,
    s: &mut PedalboardSettings,
    p: Pedal,
    place: usize,
    (back, forward): (bool, bool),
    wah: &WahState,
    actions: &mut Actions,
) -> (bool, Option<i32>) {
    let on = s.on[p.index()];
    let base = color(p);
    let fill = if on {
        base.gamma_multiply(0.55)
    } else {
        Color32::from_gray(38)
    };
    let mut changed = false;
    let mut step = None;
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(
            2.0,
            if on { base } else { Color32::from_gray(60) },
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(CARD_WIDTH);
                ui.set_min_height(196.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{place}.")).weak());
                    ui.label(RichText::new(name(p)).size(17.0).strong())
                        .on_hover_text(help(p));
                });
                ui.horizontal(|ui| {
                    if switch(ui, on).clicked() {
                        s.on[p.index()] = !on;
                        changed = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if arrow(ui, false, forward)
                            .on_hover_text("Przesuń dalej w łańcuchu")
                            .clicked()
                        {
                            step = Some(1);
                        }
                        if arrow(ui, true, back)
                            .on_hover_text("Przesuń bliżej gitary")
                            .clicked()
                        {
                            step = Some(-1);
                        }
                    });
                });
                ui.add_space(4.0);
                changed |= knobs(ui, s, p, wah, actions);
            });
        });
    (changed, step)
}

/// A button with a drawn arrow (the font has no arrows).
fn arrow(ui: &mut egui::Ui, left: bool, enabled: bool) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), sense);
    let p = ui.painter();
    let (bg, fg) = match (enabled, r.hovered()) {
        (false, _) => (Color32::from_gray(45), Color32::from_gray(80)),
        (true, true) => (Color32::from_gray(80), Color32::WHITE),
        (true, false) => (Color32::from_gray(60), Color32::from_gray(220)),
    };
    p.rect_filled(rect, CornerRadius::same(4), bg);
    let c = rect.center();
    let d = if left { -1.0 } else { 1.0 };
    let pts = vec![
        c + Vec2::new(-5.0 * d, -6.0),
        c + Vec2::new(6.0 * d, 0.0),
        c + Vec2::new(-5.0 * d, 6.0),
    ];
    p.add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
    r
}

/// The footswitch: a lit lamp when on.
fn switch(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(64.0, 28.0), Sense::click());
    let p = ui.painter();
    let bg = if r.hovered() {
        Color32::from_gray(70)
    } else {
        Color32::from_gray(55)
    };
    p.rect_filled(rect, CornerRadius::same(6), bg);
    let lamp = if on {
        Color32::from_rgb(255, 60, 50)
    } else {
        Color32::from_rgb(80, 30, 30)
    };
    let c = rect.left_center() + Vec2::new(14.0, 0.0);
    p.circle_filled(c, 6.0, lamp);
    p.text(
        rect.left_center() + Vec2::new(28.0, 0.0),
        egui::Align2::LEFT_CENTER,
        if on { "WŁ" } else { "wył" },
        egui::FontId::proportional(15.0),
        Color32::WHITE,
    );
    r.on_hover_text("Włącz albo wyłącz efekt")
}

fn knob(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    text: impl Fn(f32) -> String,
    logarithmic: bool,
) -> bool {
    ui.label(RichText::new(label).small());
    ui.spacing_mut().slider_width = CARD_WIDTH - 70.0;
    ui.add(
        egui::Slider::new(v, range)
            .logarithmic(logarithmic)
            .custom_formatter(move |x, _| text(x as f32)),
    )
    .changed()
}

fn percent(x: f32) -> String {
    format!("{:.0}%", x * 100.0)
}

fn drive_knobs(ui: &mut egui::Ui, d: &mut DriveSettings, boost: bool) -> bool {
    let mut changed = knob(
        ui,
        if boost { "Podbicie" } else { "Przester" },
        &mut d.drive,
        0.0..=1.0,
        percent,
        false,
    );
    changed |= knob(ui, "Barwa", &mut d.tone, 0.0..=1.0, percent, false);
    changed |= knob(
        ui,
        "Głośność",
        &mut d.level_db,
        dsp::drive::MIN_LEVEL_DB..=dsp::drive::MAX_LEVEL_DB,
        |x| format!("{x:+.0} dB"),
        false,
    );
    changed
}

fn knobs(
    ui: &mut egui::Ui,
    s: &mut PedalboardSettings,
    p: Pedal,
    wah: &WahState,
    actions: &mut Actions,
) -> bool {
    let hz = |x: f32| format!("{x:.2} Hz");
    match p {
        Pedal::Wah => {
            let mut position = wah.position;
            if knob(ui, "Pozycja", &mut position, 0.0..=1.0, percent, false) {
                actions.wah = Some(position);
            }
            let changed = knob(
                ui,
                "Rezonans",
                &mut s.wah.q,
                1.0..=12.0,
                |x| format!("{x:.1}"),
                false,
            );
            ui.add_space(4.0);
            match wah.pedal {
                Some((ch, cc)) => {
                    ui.horizontal(|ui| {
                        let lamp = if wah.midi_seen {
                            Color32::from_rgb(80, 220, 100)
                        } else {
                            Color32::from_gray(80)
                        };
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, lamp);
                        ui.label(
                            RichText::new(format!("Pedał MIDI: CC {cc}, kanał {}", ch + 1)).small(),
                        );
                    });
                    if ui
                        .small_button("Przypisz inny pedał")
                        .on_hover_text("Potem porusz pedałem, który ma sterować wah")
                        .clicked()
                    {
                        actions.relearn = true;
                    }
                }
                None => {
                    ui.label(
                        RichText::new("Porusz pedałem ekspresji (MIDI) - sam się przypisze.")
                            .small()
                            .weak(),
                    );
                }
            }
            changed
        }
        Pedal::Chorus => {
            let c = &mut s.chorus;
            let mut changed = knob(ui, "Tempo", &mut c.rate_hz, 0.05..=5.0, hz, true);
            changed |= knob(ui, "Głębokość", &mut c.depth, 0.0..=1.0, percent, false);
            changed |= knob(ui, "Miks", &mut c.mix, 0.0..=1.0, percent, false);
            changed
        }
        Pedal::Flanger => {
            let f = &mut s.flanger;
            let mut changed = knob(ui, "Tempo", &mut f.rate_hz, 0.05..=5.0, hz, true);
            changed |= knob(ui, "Głębokość", &mut f.depth, 0.0..=1.0, percent, false);
            changed |= knob(
                ui,
                "Sprzężenie",
                &mut f.feedback,
                -dsp::modulation::MAX_FEEDBACK..=dsp::modulation::MAX_FEEDBACK,
                percent,
                false,
            );
            changed |= knob(ui, "Miks", &mut f.mix, 0.0..=1.0, percent, false);
            changed
        }
        Pedal::Delay => {
            let d = &mut s.delay;
            let mut changed = knob(
                ui,
                "Czas",
                &mut d.time_ms,
                dsp::delay::MIN_TIME_MS..=dsp::delay::MAX_TIME_MS,
                |x| format!("{x:.0} ms"),
                true,
            );
            changed |= knob(
                ui,
                "Powtórzenia",
                &mut d.feedback,
                0.0..=dsp::delay::MAX_FEEDBACK,
                percent,
                false,
            );
            changed |= knob(
                ui,
                "Barwa",
                &mut d.damping_hz,
                dsp::delay::MIN_DAMPING_HZ..=dsp::delay::MAX_DAMPING_HZ,
                |x| format!("{:.1} kHz", x / 1000.0),
                true,
            );
            changed |= knob(ui, "Miks", &mut s.delay_mix, 0.0..=1.0, percent, false);
            changed
        }
        _ => match s.drive_mut(p) {
            Some(d) => drive_knobs(ui, d, p == Pedal::Boost),
            None => false,
        },
    }
}
