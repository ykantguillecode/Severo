//! A growth curve as a list of shapes, drawn by the UI and written as SVG.
//! Coordinates are points, y down.
// shortcut: text width estimated as 0.55 em; measure with the font if labels ever clip.

use std::ops::Range;

use crate::growth::calc::{self, Group};
use crate::growth::model::{ErrorKind, Fit, GrowthCurve, GrowthSeries, Legend, Quantity, Scale};
use crate::lab::Lab;

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug)]
pub struct FigureColours {
    pub text: Rgb,
    pub muted: Rgb,
    pub grid: Rgb,
    pub axis: Rgb,
    pub surface: Rgb,
}

impl FigureColours {
    /// What every export uses.
    pub const LIGHT: Self = Self {
        text: [0x1b, 0x1e, 0x1c],
        muted: [0x66, 0x6c, 0x67],
        grid: [0xe8, 0xe9, 0xe5],
        axis: [0x9a, 0x9f, 0x99],
        surface: [0xff, 0xff, 0xff],
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Middle,
    End,
}

#[derive(Clone, Debug)]
pub enum Prim {
    Line {
        pts: Vec<[f32; 2]>,
        width: f32,
        colour: Rgb,
        dash: bool,
    },
    /// A ribbon: the upper edge left to right, then the lower one back.
    Area {
        pts: Vec<[f32; 2]>,
        colour: Rgb,
        alpha: f32,
    },
    Circle {
        c: [f32; 2],
        r: f32,
        fill: Option<Rgb>,
        stroke: (Rgb, f32),
    },
    /// `pos` is on the vertical middle of the text; `rotated` reads upwards.
    Text {
        pos: [f32; 2],
        anchor: Anchor,
        size: f32,
        colour: Rgb,
        text: String,
        rotated: bool,
        bold: bool,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect4 {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[derive(Clone, Debug)]
pub struct Axis {
    pub lo: f64,
    pub hi: f64,
    pub log: bool,
    pub ticks: Vec<(f64, String)>,
    pub minor: Vec<f64>,
}

impl Axis {
    /// Where `v` falls, 0 at `lo` and 1 at `hi`.
    pub fn fraction(&self, v: f64) -> f64 {
        if self.log {
            (v.ln() - self.lo.ln()) / (self.hi.ln() - self.lo.ln())
        } else {
            (v - self.lo) / (self.hi - self.lo)
        }
    }
}

/// A point the pointer can read.
#[derive(Clone, Debug)]
pub struct Readout {
    pub at: [f32; 2],
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub size: [f32; 2],
    pub prims: Vec<Prim>,
    /// The prims clipped to the plot.
    pub data: Range<usize>,
    pub plot: Rect4,
    pub x: Axis,
    pub y: Axis,
    pub readouts: Vec<Readout>,
}

/// The step between round ticks that cuts `lo..hi` into about `parts`, and the
/// ends widened to it.
pub fn linear_axis(lo: f64, hi: f64, parts: f64) -> (f64, f64, f64) {
    let span = (hi - lo).max(f64::EPSILON);
    let rough = span / parts;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= rough)
        .unwrap_or(10.0 * magnitude);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

fn superscript(n: i32) -> String {
    n.to_string()
        .chars()
        .map(|c| match c {
            '-' => '⁻',
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            _ => c,
        })
        .collect()
}

fn trimmed(v: f64, decimals: usize) -> String {
    let text = format!("{v:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// `2.5×10⁵` for large and tiny numbers, plain otherwise.
pub fn number(v: f64) -> String {
    let a = v.abs();
    if !v.is_finite() {
        return "—".to_owned();
    }
    if a != 0.0 && !(1e-3..1e4).contains(&a) {
        let mut exp = a.log10().floor() as i32;
        let mut m = v / 10f64.powi(exp);
        if m.abs() >= 9.995 {
            m /= 10.0;
            exp += 1;
        }
        let m = trimmed(m, 2);
        return match m.as_str() {
            "1" => format!("10{}", superscript(exp)),
            _ => format!("{m}×10{}", superscript(exp)),
        };
    }
    trimmed(v, 3)
}

fn text_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * 0.55 * size
}

fn shorten(text: &str, size: f32, width: f32) -> String {
    if text_width(text, size) <= width {
        return text.to_owned();
    }
    let keep = (width / (0.55 * size)).floor().max(2.0) as usize - 1;
    format!("{}…", text.chars().take(keep).collect::<String>())
}

/// The (hours, value) pairs the figure shows: divided by the first mean when
/// normalised.
pub fn plotted(curve: &GrowthCurve, series: &GrowthSeries, lab: &Lab) -> Vec<(f64, f64)> {
    let mut data = curve.data(series, lab);
    if curve.style.normalise
        && let Some(first) = calc::groups(&data)
            .iter()
            .map(|g| g.mean)
            .find(|m| *m > 0.0)
    {
        for point in &mut data {
            point.1 /= first;
        }
    }
    data
}

pub fn x_label(curve: &GrowthCurve) -> String {
    if !curve.style.x_label.trim().is_empty() {
        return curve.style.x_label.clone();
    }
    if curve.style.days {
        "Time (days)".to_owned()
    } else {
        "Time (h)".to_owned()
    }
}

pub fn y_label(curve: &GrowthCurve) -> String {
    if !curve.style.y_label.trim().is_empty() {
        return curve.style.y_label.clone();
    }
    match (curve.style.normalise, curve.quantity) {
        (true, _) => "Fold change".to_owned(),
        (false, Quantity::Other) => "Value".to_owned(),
        (false, q) => q.label().to_owned(),
    }
}

fn log_axis(lo: f64, hi: f64, base2: bool) -> Axis {
    let within = |v: &f64| *v >= lo * (1.0 - 1e-9) && *v <= hi * (1.0 + 1e-9);
    let base: f64 = if base2 { 2.0 } else { 10.0 };
    let first = lo.log(base).floor() as i32;
    let last = hi.log(base).ceil() as i32;
    let powers = |mults: &[f64]| -> Vec<f64> {
        (first..=last)
            .flat_map(|e| mults.iter().map(move |m| m * base.powi(e)))
            .filter(within)
            .collect()
    };
    let mut ticks = powers(&[1.0]);
    let mut minor = Vec::new();
    if base2 {
        let every = ticks.len().div_ceil(8).max(1);
        ticks = ticks.into_iter().step_by(every).collect();
    } else {
        if ticks.len() < 3 {
            ticks = powers(&[1.0, 2.0, 5.0]);
        }
        minor = powers(&[2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        minor.retain(|m| !ticks.contains(m));
    }
    if ticks.len() < 2 {
        // Less than one step of the base: round numbers, still placed on a log scale.
        let (from, to, step) = linear_axis(lo, hi, 4.0);
        ticks = (0..=((to - from) / step).round() as usize)
            .map(|i| from + i as f64 * step)
            .filter(|v| *v > 0.0)
            .filter(within)
            .collect();
        minor.clear();
    }
    Axis {
        lo,
        hi,
        log: true,
        ticks: ticks.into_iter().map(|t| (t, number(t))).collect(),
        minor,
    }
}

/// Ticks inside `lo..hi`, about `parts` of them.
fn ticks_within(lo: f64, hi: f64, step: f64) -> Vec<(f64, String)> {
    let first = (lo / step - 1e-9).ceil() as i64;
    let last = (hi / step + 1e-9).floor() as i64;
    (first..=last.min(first + 40))
        .map(|i| {
            let v = i as f64 * step;
            (v, number(v))
        })
        .collect()
}

fn usable(range: Option<(f64, f64)>, log: bool) -> Option<(f64, f64)> {
    range.filter(|(a, b)| a.is_finite() && b.is_finite() && a < b && (!log || *a > 0.0))
}

struct Shown<'a> {
    series: &'a GrowthSeries,
    data: Vec<(f64, f64)>,
    groups: Vec<Group>,
    /// The fitted curve in (hours, value).
    fit: Vec<(f64, f64)>,
}

fn fitted(curve: &GrowthCurve, series: &GrowthSeries, data: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let sample = |from: f64, to: f64, f: &dyn Fn(f64) -> f64| {
        (0..=80)
            .map(|i| from + (to - from) * f64::from(i) / 80.0)
            .map(|t| (t, f(t)))
            .collect::<Vec<_>>()
    };
    match curve.style.fit {
        Fit::None => Vec::new(),
        Fit::Exponential => {
            let summary = calc::summary(data, series.window);
            match (summary.exponential, summary.window) {
                (Ok(fit), Some((from, to))) => sample(from, to, &|t| fit.at(t)),
                _ => Vec::new(),
            }
        }
        Fit::Logistic => match (calc::logistic(data), data.first(), data.last()) {
            (Ok(fit), Some(a), Some(b)) => sample(a.0, b.0, &|t| fit.at(t)),
            _ => Vec::new(),
        },
    }
}

pub fn growth_scene(curve: &GrowthCurve, lab: &Lab, colours: &FigureColours) -> Scene {
    let style = &curve.style;
    let log = style.y_scale.is_log();
    let per = if style.days { 24.0 } else { 1.0 };
    let clamp = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo };
    let width = clamp(style.width_pt, 200.0, 2000.0);
    let height = clamp(style.height_pt, 150.0, 2000.0);
    let font = clamp(style.font_size, 6.0, 30.0);
    let line_width = clamp(style.line_width, 0.25, 10.0);
    let radius = clamp(style.marker_size, 1.0, 20.0) / 2.0;

    let shown: Vec<Shown> = curve
        .series
        .iter()
        .map(|series| {
            let mut data = plotted(curve, series, lab);
            let fit = fitted(curve, series, &data);
            data.retain(|(_, v)| !log || *v > 0.0);
            Shown {
                series,
                groups: calc::groups(&data),
                data,
                fit,
            }
        })
        .collect();

    let spread = |g: &Group| {
        match style.error {
            ErrorKind::None => None,
            ErrorKind::Sd => g.sd,
            ErrorKind::Sem => g.sem,
        }
        .filter(|s| *s > 0.0)
    };

    // The extent of what is drawn.
    let mut xs = (f64::INFINITY, f64::NEG_INFINITY);
    let mut ys = (f64::INFINITY, f64::NEG_INFINITY);
    let see = |range: &mut (f64, f64), v: f64| {
        *range = (range.0.min(v), range.1.max(v));
    };
    for s in &shown {
        for g in &s.groups {
            see(&mut xs, g.t / per);
            see(&mut ys, g.mean);
            if let Some(e) = spread(g) {
                see(&mut ys, g.mean + e);
                if !log || g.mean - e > 0.0 {
                    see(&mut ys, g.mean - e);
                }
            }
        }
        if style.raw_points {
            for (_, v) in &s.data {
                see(&mut ys, *v);
            }
        }
    }

    // Vertical layout first: the y ticks decide the left margin.
    let line_h = font * 1.5;
    let title_h = if style.title.trim().is_empty() {
        0.0
    } else {
        font * 2.2
    };
    let legend = if shown.is_empty() {
        Legend::None
    } else {
        style.legend
    };
    let entry = |s: &Shown| text_width(s.series.display_name(), font) + 26.0;
    let legend_w = if legend == Legend::Right {
        shown.iter().map(entry).fold(0.0, f32::max).min(width * 0.3) + 8.0
    } else {
        0.0
    };
    // Where each entry of a top legend goes: (x from the left, row).
    let mut top_rows = Vec::new();
    if legend == Legend::Top {
        let (mut x, mut row) = (0.0, 0);
        for s in &shown {
            let w = entry(s).min(width - 70.0);
            if x > 0.0 && x + w > width - 70.0 {
                (x, row) = (0.0, row + 1);
            }
            top_rows.push((x, row));
            x += w + 6.0;
        }
    }
    let legend_h = top_rows
        .last()
        .map_or(0.0, |(_, row)| (*row + 1) as f32 * line_h + font * 0.8);
    let top = 8.0 + title_h + legend_h;
    let bottom = height - (font * 1.6 + line_h + 8.0);
    let plot_h = (bottom - top).max(20.0);

    let y = {
        let chosen = usable(style.y_range, log);
        let (lo, hi) = if ys.0 <= ys.1 {
            ys
        } else if log {
            (1.0, 10.0)
        } else {
            (0.0, 1.0)
        };
        if log {
            let (lo, hi) = chosen.unwrap_or((lo / 1.15, hi * 1.15));
            log_axis(lo, hi, style.y_scale == Scale::Log2)
        } else {
            let parts = f64::from(plot_h / (font * 3.5)).clamp(2.0, 8.0);
            // Zero stays in view unless the data sit far from it.
            let from = if lo > 0.0 && lo < hi * 0.5 { 0.0 } else { lo };
            let to = if hi > from { hi } else { from + 1.0 };
            let (nice_lo, nice_hi, _) = linear_axis(from, to, parts);
            let (lo, hi) = chosen.unwrap_or((nice_lo, nice_hi));
            let (_, _, step) = linear_axis(lo, hi, parts);
            Axis {
                lo,
                hi,
                log: false,
                ticks: ticks_within(lo, hi, step),
                minor: Vec::new(),
            }
        }
    };

    let tick_w = y
        .ticks
        .iter()
        .map(|(_, t)| text_width(t, font))
        .fold(0.0, f32::max);
    let left = font * 1.8 + tick_w + 12.0;
    let right = (width - legend_w - 10.0).max(left + 20.0);
    let plot = Rect4 {
        x0: left,
        y0: top,
        x1: right,
        y1: top + plot_h,
    };

    let x = {
        let (lo, hi) = if xs.0 <= xs.1 { xs } else { (0.0, 1.0) };
        let hi = if hi > lo { hi } else { lo + 1.0 };
        let pad = (hi - lo) * 0.025;
        let (lo, hi) = usable(style.x_range, false).unwrap_or((lo - pad, hi + pad));
        let parts = f64::from((right - left) / (font * 5.5)).clamp(2.0, 10.0);
        let rough = (hi - lo) / parts;
        // Hours read best in halves and quarters of a day.
        let step = if !style.days && (1.0..=168.0).contains(&rough) {
            [1.0, 2.0, 4.0, 6.0, 12.0, 24.0, 48.0, 72.0, 96.0, 168.0]
                .into_iter()
                .find(|s| *s >= rough)
                .unwrap_or(168.0)
        } else {
            linear_axis(lo, hi, parts).2
        };
        Axis {
            lo,
            hi,
            log: false,
            ticks: ticks_within(lo, hi, step),
            minor: Vec::new(),
        }
    };

    let x_of = |t: f64| plot.x0 + (x.fraction(t) as f32) * (plot.x1 - plot.x0);
    // Values a log axis cannot hold sit far below the plot and are clipped.
    let y_of = |v: f64| {
        let f = if y.log && v <= 0.0 {
            -1.0
        } else {
            y.fraction(v)
        };
        plot.y1 - (f.clamp(-10.0, 10.0) as f32) * (plot.y1 - plot.y0)
    };

    let mut prims = Vec::new();
    let line = |pts: Vec<[f32; 2]>, width: f32, colour: Rgb, dash: bool| Prim::Line {
        pts,
        width,
        colour,
        dash,
    };
    let text = |pos: [f32; 2], anchor: Anchor, size: f32, colour: Rgb, text: String| Prim::Text {
        pos,
        anchor,
        size,
        colour,
        text,
        rotated: false,
        bold: false,
    };

    for (v, label) in &y.ticks {
        let at = y_of(*v);
        if style.grid {
            prims.push(line(
                vec![[plot.x0, at], [plot.x1, at]],
                0.8,
                colours.grid,
                false,
            ));
        }
        prims.push(text(
            [plot.x0 - 6.0, at],
            Anchor::End,
            font,
            colours.muted,
            label.clone(),
        ));
    }
    for v in &y.minor {
        let at = y_of(*v);
        prims.push(line(
            vec![[plot.x0, at], [plot.x0 + 3.0, at]],
            0.8,
            if style.grid {
                colours.grid
            } else {
                colours.axis
            },
            false,
        ));
    }
    prims.push(line(
        vec![[plot.x0, plot.y1], [plot.x1, plot.y1]],
        1.0,
        colours.axis,
        false,
    ));
    let mut free_from = f32::NEG_INFINITY;
    for (v, label) in &x.ticks {
        let at = x_of(*v);
        prims.push(line(
            vec![[at, plot.y1], [at, plot.y1 + 3.5]],
            1.0,
            colours.axis,
            false,
        ));
        let half = text_width(label, font) / 2.0;
        if at - half > free_from {
            free_from = at + half + 4.0;
            prims.push(text(
                [at, plot.y1 + 5.0 + font * 0.7],
                Anchor::Middle,
                font,
                colours.muted,
                label.clone(),
            ));
        }
    }
    let middle_x = (plot.x0 + plot.x1) / 2.0;
    prims.push(text(
        [middle_x, height - font],
        Anchor::Middle,
        font,
        colours.text,
        shorten(&x_label(curve), font, plot.x1 - plot.x0),
    ));
    prims.push(Prim::Text {
        pos: [font, (plot.y0 + plot.y1) / 2.0],
        anchor: Anchor::Middle,
        size: font,
        colour: colours.text,
        text: shorten(&y_label(curve), font, plot_h),
        rotated: true,
        bold: false,
    });
    if title_h > 0.0 {
        prims.push(Prim::Text {
            pos: [plot.x0, 8.0 + font * 0.8],
            anchor: Anchor::Start,
            size: font * 1.3,
            colour: colours.text,
            text: shorten(&style.title, font * 1.3, width - plot.x0 - 8.0),
            rotated: false,
            bold: true,
        });
    }

    let data_from = prims.len();
    let mut readouts = Vec::new();
    // Ribbons below every line.
    if style.band {
        for s in &shown {
            let edge = |g: &Group, sign: f64| {
                let v = g.mean + sign * spread(g).unwrap_or(0.0);
                [x_of(g.t / per), y_of(v).min(plot.y1)]
            };
            if s.groups.len() > 1 && s.groups.iter().any(|g| spread(g).is_some()) {
                prims.push(Prim::Area {
                    pts: s
                        .groups
                        .iter()
                        .map(|g| edge(g, 1.0))
                        .chain(s.groups.iter().rev().map(|g| edge(g, -1.0)))
                        .collect(),
                    colour: s.series.colour,
                    alpha: 0.18,
                });
            }
        }
    }
    for s in &shown {
        let colour = s.series.colour;
        if !style.band {
            for g in &s.groups {
                let Some(e) = spread(g) else { continue };
                let at = x_of(g.t / per);
                let (top, bottom) = (y_of(g.mean + e), y_of(g.mean - e).min(plot.y1));
                let cap = radius.max(2.5);
                for pts in [
                    [[at, top], [at, bottom]],
                    [[at - cap, top], [at + cap, top]],
                    [[at - cap, bottom], [at + cap, bottom]],
                ] {
                    prims.push(line(pts.to_vec(), 1.0, colour, false));
                }
            }
        }
        if style.line && s.groups.len() > 1 {
            let pts = s
                .groups
                .iter()
                .map(|g| [x_of(g.t / per), y_of(g.mean)])
                .collect();
            prims.push(line(pts, line_width, colour, false));
        }
        if !s.fit.is_empty() {
            let pts = s
                .fit
                .iter()
                .map(|(t, v)| [x_of(t / per), y_of(*v)])
                .collect();
            prims.push(line(pts, line_width * 0.8, colour, true));
        }
        if style.raw_points {
            for (t, v) in &s.data {
                prims.push(Prim::Circle {
                    c: [x_of(t / per), y_of(*v)],
                    r: radius * 0.7,
                    fill: None,
                    stroke: (colour, 0.8),
                });
            }
        }
        for g in &s.groups {
            let at = [x_of(g.t / per), y_of(g.mean)];
            if style.markers {
                prims.push(Prim::Circle {
                    c: at,
                    r: radius,
                    fill: Some(colour),
                    stroke: (colours.surface, 1.2),
                });
            }
            if at[0] >= plot.x0 && at[0] <= plot.x1 && at[1] >= plot.y0 && at[1] <= plot.y1 {
                let time = if style.days {
                    format!("day {}", trimmed(g.t / per, 2))
                } else {
                    format!("{} h", trimmed(g.t, 2))
                };
                let error = spread(g).map_or_else(String::new, |e| format!(" ± {}", number(e)));
                readouts.push(Readout {
                    at,
                    text: format!(
                        "{}\n{time}: {}{error} (n = {})",
                        s.series.display_name(),
                        number(g.mean),
                        g.values.len()
                    ),
                });
            }
        }
    }
    let data = data_from..prims.len();

    if legend != Legend::None {
        for (i, s) in shown.iter().enumerate() {
            let (at_x, at_y, room) = if legend == Legend::Right {
                (
                    plot.x1 + 12.0,
                    plot.y0 + font * 0.7 + i as f32 * line_h,
                    legend_w - 30.0,
                )
            } else {
                let (x, row) = top_rows[i];
                (
                    plot.x0 + x,
                    8.0 + title_h + (row as f32 + 0.5) * line_h,
                    width - 96.0,
                )
            };
            if at_y > height - 4.0 {
                break;
            }
            let colour = s.series.colour;
            if style.line {
                prims.push(line(
                    vec![[at_x, at_y], [at_x + 16.0, at_y]],
                    line_width,
                    colour,
                    false,
                ));
            }
            if style.markers || !style.line {
                prims.push(Prim::Circle {
                    c: [at_x + 8.0, at_y],
                    r: radius,
                    fill: Some(colour),
                    stroke: (colours.surface, 1.2),
                });
            }
            prims.push(text(
                [at_x + 21.0, at_y],
                Anchor::Start,
                font,
                colours.text,
                shorten(s.series.display_name(), font, room),
            ));
        }
    }

    Scene {
        size: [width, height],
        prims,
        data,
        plot,
        x,
        y,
        readouts,
    }
}

fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn escape(text: &str) -> String {
    text.chars()
        // XML has no way to hold the other control characters.
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn svg_prim(out: &mut String, prim: &Prim) {
    let points = |pts: &[[f32; 2]]| {
        pts.iter()
            .map(|p| format!("{:.2},{:.2}", p[0], p[1]))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let piece = match prim {
        Prim::Line {
            pts,
            width,
            colour,
            dash,
        } => {
            let dash = if *dash {
                " stroke-dasharray=\"5 3\""
            } else {
                ""
            };
            let stroke = format!(
                "stroke=\"{}\" stroke-width=\"{width:.2}\"{dash}",
                hex(*colour)
            );
            match pts.as_slice() {
                [a, b] => format!(
                    "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" {stroke}/>",
                    a[0], a[1], b[0], b[1]
                ),
                _ => format!(
                    "<polyline points=\"{}\" fill=\"none\" stroke-linejoin=\"round\" stroke-linecap=\"round\" {stroke}/>",
                    points(pts)
                ),
            }
        }
        Prim::Area { pts, colour, alpha } => format!(
            "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{alpha}\"/>",
            points(pts),
            hex(*colour)
        ),
        Prim::Circle { c, r, fill, stroke } => format!(
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{r:.2}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.2}\"/>",
            c[0],
            c[1],
            fill.map_or_else(|| "none".to_owned(), hex),
            hex(stroke.0),
            stroke.1
        ),
        Prim::Text {
            pos,
            anchor,
            size,
            colour,
            text,
            rotated,
            bold,
        } => {
            let anchor = match anchor {
                Anchor::Start => "start",
                Anchor::Middle => "middle",
                Anchor::End => "end",
            };
            let turn = if *rotated {
                format!(" transform=\"rotate(-90 {:.2} {:.2})\"", pos[0], pos[1])
            } else {
                String::new()
            };
            let weight = if *bold { " font-weight=\"600\"" } else { "" };
            // The baseline, a third of the size under the middle.
            format!(
                "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"{size:.2}\" text-anchor=\"{anchor}\" fill=\"{}\"{weight}{turn}>{}</text>",
                pos[0],
                pos[1] + size * 0.35,
                hex(*colour),
                escape(text)
            )
        }
    };
    out.push_str(&piece);
    out.push('\n');
}

pub fn to_svg(scene: &Scene) -> String {
    let [w, h] = scene.size;
    let plot = scene.plot;
    // Room for the markers that sit on the edge of the plot.
    let margin = 6.0;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\" font-family=\"Inter, Helvetica, Arial, sans-serif\">\n\
         <clipPath id=\"plot\"><rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\"/></clipPath>\n\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\n",
        plot.x0 - margin,
        plot.y0 - margin,
        plot.x1 - plot.x0 + 2.0 * margin,
        plot.y1 - plot.y0 + 2.0 * margin,
    );
    for (i, prim) in scene.prims.iter().enumerate() {
        if i == scene.data.start && !scene.data.is_empty() {
            out.push_str("<g clip-path=\"url(#plot)\">\n");
        }
        if i == scene.data.end && !scene.data.is_empty() {
            out.push_str("</g>\n");
        }
        svg_prim(&mut out, prim);
    }
    if scene.data.end == scene.prims.len() && !scene.data.is_empty() {
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::growth::model::GrowthPoint;

    fn curve(names: &[&str], values: &[f64]) -> GrowthCurve {
        GrowthCurve {
            series: names
                .iter()
                .map(|name| GrowthSeries {
                    name: (*name).to_owned(),
                    points: values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| GrowthPoint {
                            hours: i as f64 * 24.0,
                            value: *v,
                            count_id: None,
                        })
                        .collect(),
                    ..GrowthSeries::default()
                })
                .collect(),
            ..GrowthCurve::default()
        }
    }

    #[test]
    fn the_svg_has_a_polyline_per_series_and_escapes_text() {
        let mut c = curve(&["A & <B>", "C"], &[1e5, 2e5, 4e5]);
        c.style.title = "x < y & z".to_owned();
        let svg = to_svg(&growth_scene(&c, &Lab::default(), &FigureColours::LIGHT));
        assert_eq!(svg.matches("<polyline").count(), 2, "{svg}");
        assert!(svg.contains("A &amp; &lt;B&gt;") && svg.contains("x &lt; y &amp; z"));
        assert!(svg.contains("10⁵"), "{svg}");
    }

    #[test]
    fn zeros_on_a_log_axis_give_no_nan() {
        for values in [&[0.0, 0.0, 0.0][..], &[0.0, 5.0, -1.0, 10.0], &[], &[7.0]] {
            for fit in [Fit::None, Fit::Exponential, Fit::Logistic] {
                for scale in [Scale::Linear, Scale::Log10, Scale::Log2] {
                    let mut c = curve(&["A"], values);
                    (c.style.fit, c.style.y_scale, c.style.band) = (fit, scale, true);
                    c.style.normalise = true;
                    let svg = to_svg(&growth_scene(&c, &Lab::default(), &FigureColours::LIGHT));
                    assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
                }
            }
        }
    }

    #[test]
    fn large_numbers_read_as_powers_of_ten() {
        assert_eq!(number(100000.0), "10⁵");
        assert_eq!(number(250000.0), "2.5×10⁵");
        assert_eq!(number(0.5), "0.5");
        assert_eq!(number(9999999.0), "10⁷");
    }
}
