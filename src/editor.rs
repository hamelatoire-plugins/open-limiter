use crate::presets::{current, KEPT, PRESETS};
use crate::user_presets::{Factory, PresetMenu};
use crate::{LimiterParams, OpenLimiter, Shared, HISTORY_LEN};
use egui::{
    self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Vec2,
};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, prelude::*};
use nice_plug_egui::{
    create_egui_editor, EguiEditor, EguiEditorState, EguiNiceSettings, NiceEguiApp, RepaintNotifier,
};
use std::f32::consts::PI;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const BG: Color32 = Color32::from_rgb(16, 19, 24);
const PANEL: Color32 = Color32::from_rgb(25, 30, 38);
const TRACK: Color32 = Color32::from_rgb(36, 43, 54);
const GRID: Color32 = Color32::from_rgb(44, 52, 64);
const TEXT: Color32 = Color32::from_rgb(214, 222, 232);
const MUTED: Color32 = Color32::from_rgb(128, 140, 156);
const INPUT: Color32 = Color32::from_rgb(92, 104, 122);
const OUTPUT: Color32 = Color32::from_rgb(74, 160, 214);
const GREEN: Color32 = Color32::from_rgb(88, 204, 120);
const AMBER: Color32 = Color32::from_rgb(240, 170, 60);
const RED: Color32 = Color32::from_rgb(236, 84, 76);

/// The level scale of the graph and the bars, in dBFS.
const LEVEL_RANGE: (f32, f32) = (-36.0, 12.0);
/// The gain reduction scale, from the top of the graph down, in dB.
const GR_RANGE: f32 = 24.0;
/// How fast the bars fall, in dB per second.
const FALL_DB: f32 = 30.0;

const WINDOW_SIZE: LogicalSize<f32> = LogicalSize::new(900.0, 540.0);

pub type Editor = EguiEditor<LimiterEditor>;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(WINDOW_SIZE, 1.0)
}

pub fn create(
    editor_state: Arc<EguiEditorState>,
    params: Arc<LimiterParams>,
    shared: Arc<Shared>,
) -> Option<Editor> {
    let presets = PresetMenu::new(
        OpenLimiter::NAME,
        OpenLimiter::CLAP_ID,
        &KEPT,
        params.user_preset.clone(),
    );
    create_egui_editor(
        editor_state,
        RepaintNotifier::new(),
        EguiNiceSettings::new().with_resize_hint(ResizeHint::non_resizable()),
        LimiterEditor {
            params,
            shared,
            gui: None,
            view: View::default(),
            presets,
        },
    )
}

/// The bars, which jump up and fall back slowly. All in dB.
struct View {
    input: [f32; 2],
    output: [f32; 2],
    reduction: [f32; 2],
}

impl Default for View {
    fn default() -> Self {
        Self {
            input: [f32::NEG_INFINITY; 2],
            output: [f32::NEG_INFINITY; 2],
            reduction: [0.0; 2],
        }
    }
}

pub struct LimiterEditor {
    params: Arc<LimiterParams>,
    shared: Arc<Shared>,
    /// Only set while the window is open.
    gui: Option<GuiContext>,
    view: View,
    /// The preset menu, with the user presets (ADR 0016).
    presets: PresetMenu,
}

fn amp_to_db(amp: f32) -> f32 {
    if amp > 0.0 {
        20.0 * amp.log10()
    } else {
        f32::NEG_INFINITY
    }
}

fn fraction(value: f32, (low, high): (f32, f32)) -> f32 {
    if value.is_finite() {
        ((value - low) / (high - low)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn lufs_text(lufs: f32) -> String {
    if lufs.is_finite() {
        format!("{lufs:.1} LUFS")
    } else {
        "– LUFS".to_owned()
    }
}

impl NiceEguiApp for LimiterEditor {
    fn build(
        &mut self,
        ctx: egui::Context,
        gui: GuiContext,
        _frame: &mut nice_plug_egui::Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        let mut style = (*ctx.global_style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BG;
        style.visuals.override_text_color = Some(TEXT);
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        ctx.set_global_style(style);
        self.gui = Some(gui);
        self.presets.refresh();
        Ok(())
    }

    fn editor_closed(&mut self) {
        self.gui = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut nice_plug_egui::Frame) {
        let Some(gui) = self.gui.as_ref() else {
            return;
        };
        let setter = &gui.param_setter();
        let (params, shared, view, presets) =
            (&*self.params, &*self.shared, &mut self.view, &mut self.presets);

        ui.ctx().request_repaint();
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let fall = FALL_DB * dt;
        for ch in 0..2 {
            let input = amp_to_db(shared.recent_input[ch].swap(0.0, Ordering::Relaxed));
            view.input[ch] = input.max(view.input[ch] - fall);
            let output = amp_to_db(shared.recent_output[ch].swap(0.0, Ordering::Relaxed));
            view.output[ch] = output.max(view.output[ch] - fall);
            let gr = -amp_to_db(shared.recent_gain[ch].swap(1.0, Ordering::Relaxed));
            view.reduction[ch] = gr.max(view.reduction[ch] - fall).max(0.0);
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(BG).inner_margin(14.0))
            .show(ui, |ui| {
                header(ui, gui, setter, params, shared, presets);
                ui.add_space(8.0);
                let body = ui.available_rect_before_wrap();
                let knobs_h = 104.0;
                let top = Rect::from_min_max(
                    body.min,
                    Pos2::new(body.right(), body.bottom() - knobs_h - 10.0),
                );
                let graph_rect =
                    Rect::from_min_max(top.min, Pos2::new(top.right() - 250.0, top.bottom()));
                let meter_rect =
                    Rect::from_min_max(Pos2::new(graph_rect.right() + 10.0, top.top()), top.max);
                let knob_rect =
                    Rect::from_min_max(Pos2::new(body.left(), body.bottom() - knobs_h), body.max);
                ui.allocate_rect(top, Sense::hover());
                graph(ui, graph_rect, params, shared);
                meters(ui, meter_rect, view, shared, params);
                knobs(ui, setter, knob_rect, params);
            });
    }
}

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

fn toggle(ui: &mut egui::Ui, setter: &ParamSetter, param: &BoolParam, label: &str, hover: &str) {
    let on = param.value();
    if ui
        .selectable_label(on, RichText::new(label).strong())
        .on_hover_text(hover)
        .clicked()
    {
        set(setter, param, !on);
    }
}

fn header(
    ui: &mut egui::Ui,
    gui: &GuiContext,
    setter: &ParamSetter,
    params: &LimiterParams,
    shared: &Shared,
    presets: &mut PresetMenu,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Open Limiter").size(20.0).strong());
        ui.label(
            RichText::new("Brickwall · lookahead · true peak")
                .size(12.0)
                .color(MUTED),
        );
        ui.add_space(12.0);
        top_bar_presets(ui, gui, params, presets);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            toggle(
                ui,
                setter,
                &params.true_peak,
                "True peak",
                "Also limit the peaks between samples, found by oversampling 4x, so the output \
                 never passes the ceiling in dBTP. Adds half a millisecond of latency.",
            );
            toggle(
                ui,
                setter,
                &params.auto_release,
                "Auto release",
                "Release quickly after short peaks and slowly after long stretches of limiting. \
                 The Release knob is ignored.",
            );
            let latency = shared.latency_samples.load(Ordering::Relaxed);
            let rate = shared.sample_rate.load(Ordering::Relaxed).max(1.0);
            if latency != u32::MAX {
                ui.label(
                    RichText::new(format!(
                        "{:.1} ms latency ({latency} samples)",
                        latency as f32 * 1000.0 / rate
                    ))
                    .color(MUTED),
                )
                .on_hover_text("Reported to the host, which delays the other tracks to match");
            }
        });
    });
}

/// The preset menu (ADR 0016): the user presets and the factory presets (ADR 0012). Shows the
/// name of the preset the settings match, or "Custom".
fn top_bar_presets(ui: &mut egui::Ui, gui: &GuiContext, params: &LimiterParams, presets: &mut PresetMenu) {
    ui.label(RichText::new("PRESET").size(12.0).color(MUTED));
    let factory: Vec<Factory> = PRESETS
        .iter()
        .map(|p| Factory { name: p.name, description: p.description })
        .collect();
    let selected = current(params).and_then(|c| PRESETS.iter().position(|p| p.name == c.name));
    if let Some(preset) = presets
        .ui(ui, params, gui, &factory, selected)
        .and_then(|i| PRESETS.get(i))
    {
        preset.apply(params, gui);
    }
}

fn graph(ui: &mut egui::Ui, rect: Rect, params: &LimiterParams, shared: &Shared) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, PANEL);
    let plot = Rect::from_min_max(
        rect.min + Vec2::new(40.0, 12.0),
        rect.max - Vec2::new(40.0, 26.0),
    );
    painter.rect_filled(plot, 2.0, BG);
    let y_for = |db: f32| plot.bottom() - plot.height() * fraction(db, LEVEL_RANGE);

    // The level scale on the left, the gain reduction scale on the right.
    let mut db = LEVEL_RANGE.0;
    while db <= LEVEL_RANGE.1 + 0.01 {
        let y = y_for(db);
        let zero = db.abs() < 0.01;
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(
                1.0_f32,
                if zero {
                    TEXT.gamma_multiply(0.35)
                } else {
                    GRID
                },
            ),
        );
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{db:.0}"),
            FontId::proportional(10.5),
            MUTED,
        );
        db += 6.0;
    }
    for gr in [0.0, 6.0, 12.0, 18.0, 24.0] {
        let y = plot.top() + plot.height() * gr / GR_RANGE;
        painter.text(
            Pos2::new(plot.right() + 6.0, y),
            Align2::LEFT_CENTER,
            format!("-{gr:.0}"),
            FontId::proportional(10.5),
            RED.gamma_multiply(0.8),
        );
    }
    painter.text(
        Pos2::new(plot.left(), plot.bottom() + 6.0),
        Align2::LEFT_TOP,
        "-8 s",
        FontId::proportional(10.5),
        MUTED,
    );
    painter.text(
        Pos2::new(plot.right(), plot.bottom() + 6.0),
        Align2::RIGHT_TOP,
        "now",
        FontId::proportional(10.5),
        MUTED,
    );

    // One column per pixel: the input behind, the output in front, the reduction from the top.
    let history = &shared.history;
    let written = history.written.load(Ordering::Acquire);
    let available = written.min(HISTORY_LEN);
    let columns = plot.width().floor().max(1.0) as usize;
    let mut reduction_line = Vec::with_capacity(columns);
    for col in 0..columns {
        let age_hi = HISTORY_LEN * (columns - col) / columns;
        let age_lo = HISTORY_LEN * (columns - col - 1) / columns;
        let (mut input, mut output, mut gain) = (0.0f32, 0.0f32, 1.0f32);
        let mut any = false;
        for age in age_lo..age_hi.max(age_lo + 1) {
            if age >= available {
                break;
            }
            let slot = (written - 1 - age) % HISTORY_LEN;
            input = input.max(history.input[slot].load(Ordering::Relaxed));
            output = output.max(history.output[slot].load(Ordering::Relaxed));
            gain = gain.min(history.gain[slot].load(Ordering::Relaxed));
            any = true;
        }
        let x = plot.left() + col as f32 + 0.5;
        if !any {
            continue;
        }
        for (level, color) in [(input, INPUT), (output, OUTPUT)] {
            let db = amp_to_db(level);
            if db > LEVEL_RANGE.0 {
                painter.line_segment(
                    [Pos2::new(x, plot.bottom()), Pos2::new(x, y_for(db))],
                    Stroke::new(1.0_f32, color),
                );
            }
        }
        let gr = (-amp_to_db(gain)).clamp(0.0, GR_RANGE);
        let y = plot.top() + plot.height() * gr / GR_RANGE;
        if gr > 0.05 {
            painter.line_segment(
                [Pos2::new(x, plot.top()), Pos2::new(x, y)],
                Stroke::new(1.0_f32, RED.gamma_multiply(0.25)),
            );
        }
        reduction_line.push(Pos2::new(x, y));
    }
    if reduction_line.len() > 1 {
        painter.add(Shape::line(reduction_line, Stroke::new(1.5_f32, RED)));
    }

    // The ceiling.
    let ceiling = params.ceiling.value();
    let y = y_for(ceiling);
    painter.add(Shape::dashed_line(
        &[Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
        Stroke::new(1.5_f32, AMBER),
        6.0,
        4.0,
    ));
    painter.text(
        Pos2::new(plot.left() + 6.0, y - 3.0),
        Align2::LEFT_BOTTOM,
        format!(
            "Ceiling {ceiling:.1} {}",
            if params.true_peak.value() {
                "dBTP"
            } else {
                "dB"
            }
        ),
        FontId::proportional(11.0),
        AMBER,
    );
    painter.rect_stroke(
        plot,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, GRID),
        StrokeKind::Inside,
    );

    // A legend in the bottom left.
    let font = FontId::proportional(11.0);
    let mut x = plot.left() + 8.0;
    let y = plot.bottom() - 12.0;
    for (name, color) in [
        ("input", INPUT),
        ("output", OUTPUT),
        ("gain reduction", RED),
    ] {
        let swatch = Rect::from_center_size(Pos2::new(x + 4.0, y), Vec2::new(8.0, 8.0));
        painter.rect_filled(swatch, 1.0, color);
        let text = painter.text(
            Pos2::new(swatch.right() + 5.0, y),
            Align2::LEFT_CENTER,
            name,
            font.clone(),
            TEXT.gamma_multiply(0.8),
        );
        x = text.right() + 14.0;
    }
}

/// A vertical bar on a scale, filled from the bottom (or from the top for gain reduction).
fn bar(painter: &Painter, rect: Rect, amount: f32, color: Color32, from_top: bool) {
    painter.rect_filled(rect, 2.0, TRACK);
    if amount > 0.0 {
        let h = rect.height() * amount;
        let filled = if from_top {
            Rect::from_min_size(rect.min, Vec2::new(rect.width(), h))
        } else {
            Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - h), rect.max)
        };
        painter.rect_filled(filled, 2.0, color);
    }
}

fn meters(ui: &mut egui::Ui, rect: Rect, view: &View, shared: &Shared, params: &LimiterParams) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, PANEL);
    let channels = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
    let ceiling = params.ceiling.value();

    // Three groups of bars: in, gain reduction, out.
    let bars_top = rect.top() + 28.0;
    let bars = Rect::from_min_max(
        Pos2::new(rect.left() + 34.0, bars_top),
        Pos2::new(rect.right() - 12.0, rect.top() + 220.0),
    );
    let group_w = bars.width() / 3.0;
    let y_for = |db: f32| bars.bottom() - bars.height() * fraction(db, LEVEL_RANGE);
    for db in [12.0, 6.0, 0.0, -6.0, -12.0, -18.0, -24.0, -30.0, -36.0] {
        painter.text(
            Pos2::new(bars.left() - 6.0, y_for(db)),
            Align2::RIGHT_CENTER,
            format!("{db:.0}"),
            FontId::proportional(10.0),
            MUTED,
        );
    }
    let groups: [(&str, [f32; 2], bool); 3] = [
        ("IN", view.input, false),
        ("GR", view.reduction, true),
        ("OUT", view.output, false),
    ];
    for (g, (name, values, is_gr)) in groups.into_iter().enumerate() {
        let left = bars.left() + group_w * g as f32 + 6.0;
        let w = group_w - 12.0;
        painter.text(
            Pos2::new(left + w / 2.0, rect.top() + 10.0),
            Align2::CENTER_TOP,
            name,
            FontId::proportional(11.0),
            if is_gr { RED } else { MUTED },
        );
        let lane_w = (w - 3.0 * (channels - 1) as f32) / channels as f32;
        for ch in 0..channels {
            let lane = Rect::from_min_size(
                Pos2::new(left + ch as f32 * (lane_w + 3.0), bars.top()),
                Vec2::new(lane_w, bars.height()),
            );
            if is_gr {
                bar(
                    &painter,
                    lane,
                    (values[ch] / GR_RANGE).clamp(0.0, 1.0),
                    RED,
                    true,
                );
            } else {
                let color = if values[ch] > ceiling + 0.05 {
                    AMBER
                } else if g == 2 {
                    OUTPUT
                } else {
                    GREEN.gamma_multiply(0.8)
                };
                bar(
                    &painter,
                    lane,
                    fraction(values[ch], LEVEL_RANGE),
                    color,
                    false,
                );
            }
        }
        if !is_gr {
            let y = y_for(ceiling);
            painter.line_segment(
                [Pos2::new(left - 2.0, y), Pos2::new(left + w + 2.0, y)],
                Stroke::new(1.0_f32, AMBER),
            );
        }
    }

    // Readings underneath.
    let gr_now = view.reduction[0].max(view.reduction[1]);
    let gr_max = -amp_to_db(shared.min_gain.load(Ordering::Relaxed));
    let tp_max = amp_to_db(shared.max_true_peak.load(Ordering::Relaxed));
    let short_term = shared.short_term.load(Ordering::Relaxed);
    let integrated = shared.integrated.load(Ordering::Relaxed);
    let rows = [
        ("Gain reduction", format!("{:.1} dB", gr_now), RED),
        ("Max reduction", format!("{:.1} dB", gr_max.max(0.0)), TEXT),
        (
            "Output true peak",
            if tp_max.is_finite() {
                format!("{tp_max:.1} dBTP")
            } else {
                "–∞ dBTP".to_owned()
            },
            if tp_max > ceiling + 0.05 { AMBER } else { TEXT },
        ),
        ("Short-term", lufs_text(short_term), TEXT),
        ("Integrated", lufs_text(integrated), GREEN),
    ];
    let mut y = bars.bottom() + 14.0;
    for (name, value, color) in rows {
        painter.text(
            Pos2::new(rect.left() + 12.0, y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.0),
            MUTED,
        );
        painter.text(
            Pos2::new(rect.right() - 12.0, y),
            Align2::RIGHT_CENTER,
            value,
            FontId::monospace(13.0),
            color,
        );
        y += 19.0;
    }
    let button = Rect::from_min_size(
        Pos2::new(rect.right() - 82.0, rect.bottom() - 32.0),
        Vec2::new(70.0, 24.0),
    );
    if ui
        .put(button, egui::Button::new("Reset"))
        .on_hover_text("Start the loudness, the true peak and the maximum reduction again")
        .clicked()
    {
        shared.reset_requested.store(true, Ordering::Relaxed);
    }
}

fn knobs(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &LimiterParams) {
    ui.painter().rect_filled(rect, 6.0, PANEL);
    let auto = params.auto_release.value();
    let knobs: [(&FloatParam, &str, &str, bool); 5] = [
        (
            &params.gain,
            "GAIN",
            "Gain before the limiter. Turn it up to make the track louder.",
            true,
        ),
        (
            &params.ceiling,
            "CEILING",
            "The level the output never goes past",
            true,
        ),
        (
            &params.lookahead,
            "LOOKAHEAD",
            "How early the limiter starts turning down before a peak. Longer is smoother on \
             bass, shorter keeps transients punchier. Sets the latency.",
            true,
        ),
        (
            &params.release,
            "RELEASE",
            "How fast the gain recovers after a peak. Ignored while Auto release is on.",
            !auto,
        ),
        (
            &params.link,
            "STEREO LINK",
            "100% turns both channels down together, which keeps the stereo image. Lower \
             limits each channel more on its own.",
            true,
        ),
    ];
    let cell = rect.width() / knobs.len() as f32;
    for (i, (param, label, hover, enabled)) in knobs.into_iter().enumerate() {
        let area = Rect::from_min_size(
            Pos2::new(rect.left() + cell * i as f32, rect.top() + 10.0),
            Vec2::new(cell, rect.height() - 16.0),
        );
        knob(ui, setter, param, label, hover, enabled, area);
    }
}

/// A knob with its name and value under it. Drag up and down to turn it (hold Shift for fine
/// steps), double-click to reset it.
fn knob(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &FloatParam,
    label: &str,
    hover: &str,
    enabled: bool,
    area: Rect,
) {
    let size = 48.0;
    let knob_rect = Rect::from_center_size(
        Pos2::new(area.center().x, area.top() + size / 2.0),
        Vec2::splat(size),
    );
    let id = ui.scope_id().with(label);
    let response = ui
        .interact(knob_rect, id, Sense::click_and_drag())
        .on_hover_text(hover);

    if response.double_clicked() {
        set(setter, param, param.default_plain_value());
    } else if response.drag_started() {
        setter.begin_set_parameter(param);
        let start = param.unmodulated_normalized_value();
        ui.data_mut(|d| d.insert_temp(id, start));
    } else if response.dragged() {
        // Accumulate the drag separately, since the parameter rounds to its step size.
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = -response.drag_delta().y / if fine { 1000.0 } else { 200.0 };
        let normalized = ui.data_mut(|d| {
            let value = d.get_temp_mut_or(id, param.unmodulated_normalized_value());
            *value = (*value + delta).clamp(0.0, 1.0);
            *value
        });
        setter.set_parameter_normalized(param, normalized);
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }

    let painter = ui.painter();
    let centre = knob_rect.center();
    let radius = size / 2.0 - 3.0;
    let (start, sweep) = (0.75 * PI, 1.5 * PI);
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        (0..=32)
            .map(|i| {
                centre
                    + Vec2::angled(start + sweep * (from + (to - from) * i as f32 / 32.0)) * radius
            })
            .collect()
    };
    let value = param.unmodulated_normalized_value();
    // Knobs whose range spans zero, like Gain, fill from zero.
    let zero = param.preview_normalized(0.0).clamp(0.0, 1.0);
    let origin = if param.preview_plain(zero) == 0.0 {
        zero
    } else {
        0.0
    };
    let accent = if enabled {
        OUTPUT
    } else {
        MUTED.gamma_multiply(0.6)
    };
    painter.add(Shape::line(arc(0.0, 1.0), Stroke::new(4.0, GRID)));
    painter.add(Shape::line(
        arc(origin.min(value), origin.max(value)),
        Stroke::new(4.0, accent),
    ));
    let hovered = response.hovered() || response.dragged();
    painter.circle_filled(
        centre,
        radius - 6.0,
        Color32::from_gray(if hovered { 70 } else { 55 }),
    );
    let angle = start + sweep * value;
    painter.line_segment(
        [
            centre + Vec2::angled(angle) * (radius - 14.0),
            centre + Vec2::angled(angle) * (radius - 7.0),
        ],
        Stroke::new(3.0, if enabled { Color32::WHITE } else { MUTED }),
    );

    painter.text(
        Pos2::new(area.center().x, knob_rect.bottom() + 6.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(13.0),
        if enabled { TEXT } else { MUTED },
    );
    painter.text(
        Pos2::new(area.center().x, knob_rect.bottom() + 23.0),
        Align2::CENTER_TOP,
        if enabled {
            param.to_string()
        } else {
            "auto".to_owned()
        },
        FontId::proportional(12.0),
        MUTED,
    );
}
