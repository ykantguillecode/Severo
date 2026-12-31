//! What is counted and measured, by purpose, and the panel that asks for it.

use egui::{DragValue, Ui};
use severo_core::counts::SquareCount;
use severo_core::images::{ImageRecord, Mark, Method, Polarity, Purpose, Roi, Stain, cfu_per_ml};
use severo_image::colour::{self, luminance};
use severo_image::detect::{self, Params};
use severo_image::measure::{self, RegionStats};
use severo_image::threshold::otsu;
use severo_image::{Plane, Region, region_of};

use crate::calculators::parts::number;
use crate::theme::{self, SP_SM};
use crate::widgets;

/// The decoded pixels of one channel.
pub enum Pixels {
    Grey(Plane),
    Rgb([Plane; 3]),
}

impl Pixels {
    pub fn size(&self) -> (usize, usize) {
        let plane = match self {
            Self::Grey(p) => p,
            Self::Rgb([r, ..]) => r,
        };
        (plane.w, plane.h)
    }

    pub fn map(&self, f: impl Fn(&Plane) -> Plane) -> Self {
        match self {
            Self::Grey(p) => Self::Grey(f(p)),
            Self::Rgb(planes) => Self::Rgb(planes.each_ref().map(f)),
        }
    }

    pub fn grey(&self) -> Plane {
        match self {
            Self::Grey(p) => p.clone(),
            Self::Rgb([r, g, b]) => luminance(r, g, b),
        }
    }
}

/// `plane` moved by whole pixels, black where it no longer reaches.
fn shifted(plane: &Plane, dx: i32, dy: i32) -> Plane {
    let (w, h) = (plane.w, plane.h);
    let mut data = vec![0.0; w * h];
    for y in 0..h {
        let Some(from_y) = y.checked_add_signed(-dy as isize).filter(|&y| y < h) else {
            continue;
        };
        for x in 0..w {
            if let Some(from_x) = x.checked_add_signed(-dx as isize).filter(|&x| x < w) {
                data[y * w + x] = plane.data[from_y * w + from_x];
            }
        }
    }
    plane.with(data)
}

/// Channel `i` in the coordinates of the canvas, its shift applied.
pub fn aligned(record: &ImageRecord, pixels: &[Option<Pixels>], i: usize) -> Option<Pixels> {
    let channel = record.channels.get(i)?;
    let pixels = pixels.get(i)?.as_ref()?;
    Some(pixels.map(|p| shifted(p, channel.dx, channel.dy)))
}

fn region(roi: &Roi) -> Region {
    Region {
        ellipse: roi.ellipse,
        x: roi.x,
        y: roi.y,
        w: roi.w,
        h: roi.h,
    }
}

/// The regions objects are counted in.
fn counting_regions(record: &ImageRecord) -> Vec<Region> {
    record
        .rois
        .iter()
        .filter(|r| !r.background)
        .map(region)
        .collect()
}

/// The automatic marks for `record`.
pub fn count(record: &ImageRecord, pixels: &[Option<Pixels>]) -> Result<Vec<Mark>, String> {
    let d = &record.detect;
    let image = aligned(
        record,
        pixels,
        d.channel.min(record.channels.len().saturating_sub(1)),
    )
    .ok_or("There is no image to count on.")?;
    let regions = counting_regions(record);
    let area = |v: f32| (v > 0.0).then_some(v);
    let params = Params {
        diameter: d.diameter,
        sensitivity: d.sensitivity,
        method: match d.method {
            Method::Otsu => detect::Method::Otsu,
            Method::Triangle => detect::Method::Triangle,
            Method::Manual => detect::Method::Manual(d.manual),
        },
        min_area: area(d.min_area),
        max_area: area(d.max_area),
        exclude_edges: d.edges,
        subtract_background: true,
    };
    // The plane that a blob's mean is read on to call it positive.
    let mut positive = None;
    let blobs = match record.purpose {
        Purpose::Fluorescence => {
            positive = d
                .positive_channel
                .and_then(|i| aligned(record, pixels, i))
                .map(|p| p.grey());
            detect::nuclei(&image.grey(), &params, &regions)
        }
        Purpose::Histology => {
            let Pixels::Rgb([r, g, b]) = &image else {
                return Err("Stain separation needs a colour image.".to_owned());
            };
            let stain = match d.stain {
                Stain::HDab => colour::Stain::HDab,
                Stain::He => colour::Stain::He,
            };
            let (mut nuclei, second) = colour::separate(r, g, b, stain);
            if d.stain == Stain::HDab {
                nuclei
                    .data
                    .iter_mut()
                    .zip(&second.data)
                    .for_each(|(h, dab)| *h += dab);
                positive = Some(second);
            }
            detect::nuclei(&nuclei, &params, &regions)
        }
        Purpose::Colonies => {
            let polarity = match d.polarity {
                Polarity::Auto => detect::Polarity::Auto,
                Polarity::Lighter => detect::Polarity::Lighter,
                Polarity::Darker => detect::Polarity::Darker,
            };
            detect::colonies(&image.grey(), polarity, &params, &regions)
        }
        Purpose::Hemocytometer => {
            let blue = match &image {
                Pixels::Rgb([r, _, b]) => {
                    Some(r.with(b.data.iter().zip(&r.data).map(|(b, r)| b - r).collect()))
                }
                Pixels::Grey(_) => None,
            };
            detect::chamber_cells(&image.grey(), blue.as_ref(), &params, &regions)
        }
    };
    Ok(blobs
        .into_iter()
        .map(|b| {
            let above = positive.as_ref().is_some_and(|p| {
                measure::disc_mean(p, b.x, b.y, b.r)
                    .is_some_and(|m| m > f64::from(d.positive_above))
            });
            Mark {
                x: b.x,
                y: b.y,
                r: b.r,
                class: if above { 1 } else { b.class },
                manual: false,
            }
        })
        .collect())
}

/// Live (class 0) and dead per counting region; with none, the whole image.
pub fn squares(record: &ImageRecord) -> Vec<SquareCount> {
    let regions = counting_regions(record);
    let mut squares = vec![SquareCount::default(); regions.len().max(1)];
    for mark in &record.marks {
        let index = if regions.is_empty() {
            Some(0)
        } else {
            region_of(&regions, mark.x, mark.y)
        };
        if let Some(square) = index.map(|i| &mut squares[i]) {
            if mark.class == 0 {
                square.live += 1;
            } else {
                square.dead += 1;
            }
        }
    }
    squares
}

/// Intensities that only change with the regions and the channels.
#[derive(Default)]
pub struct Stats {
    pearson: Option<f64>,
    manders: Option<(f64, f64)>,
    /// Region index, its figures, and CTCF when there is a background region.
    rois: Vec<(usize, RegionStats, Option<f64>)>,
}

/// The second channel of a colocalisation: the positive one, or else the next.
fn pair_of(record: &ImageRecord) -> Option<(usize, usize)> {
    let n = record.channels.len();
    let a = record.detect.channel.min(n.checked_sub(1)?);
    let b = record
        .detect
        .positive_channel
        .filter(|&b| b != a && b < n)
        .or_else(|| (0..n).find(|&b| b != a))?;
    Some((a, b))
}

pub fn stats(record: &ImageRecord, pixels: &[Option<Pixels>]) -> Stats {
    let mut stats = Stats::default();
    let plane = |i| aligned(record, pixels, i).map(|p| p.grey());
    let Some(a) = plane(
        record
            .detect
            .channel
            .min(record.channels.len().saturating_sub(1)),
    ) else {
        return stats;
    };
    if let Some((_, b)) = pair_of(record)
        && let Some(b) = plane(b)
    {
        stats.pearson = measure::pearson(&a, &b);
        stats.manders = measure::manders(&a, &b);
    }
    let of = |background: bool| {
        record
            .rois
            .iter()
            .enumerate()
            .filter(move |(_, r)| r.background == background)
            .filter_map(|(i, r)| Some((i, measure::region_stats(&a, &region(r))?)))
    };
    let (sum, area) = of(true).fold((0.0, 0.0), |(s, n), (_, r)| (s + r.integrated, n + r.area));
    let under = (area > 0.0).then_some(sum / area);
    stats.rois = of(false)
        .map(|(i, r)| (i, r, under.map(|u| measure::ctcf(&r, u))))
        .collect();
    stats
}

/// What the analysis panel asks the screen to do.
#[derive(Default)]
pub struct Asked {
    pub changed: bool,
    pub count: bool,
    pub measure: bool,
    pub save_count: bool,
}

fn drag(ui: &mut Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    let mut changed = false;
    widgets::field(ui, label, |ui| {
        let speed = (value.abs() / 100.0).max(0.01);
        changed = ui
            .add(DragValue::new(value).speed(speed).range(range))
            .changed();
    });
    changed
}

fn channel_combo(
    ui: &mut Ui,
    label: &str,
    record: &ImageRecord,
    current: &mut Option<usize>,
    none: Option<&str>,
) -> bool {
    let options: Vec<(Option<usize>, &str)> = none
        .map(|text| (None, text))
        .into_iter()
        .chain(
            record
                .channels
                .iter()
                .enumerate()
                .map(|(i, c)| (Some(i), c.name.as_str())),
        )
        .collect();
    widgets::combo(ui, label, (label, record.id), current, &options)
}

pub fn panel(
    ui: &mut Ui,
    record: &mut ImageRecord,
    pixels: &[Option<Pixels>],
    stats: &Stats,
    counting: bool,
) -> Asked {
    let mut asked = Asked::default();
    let id = record.id;
    let purpose = record.purpose;
    widgets::section(ui, "Analysis");
    if record.channels.len() > 1 {
        let mut channel = Some(record.detect.channel.min(record.channels.len() - 1));
        if channel_combo(ui, "Count on", record, &mut channel, None) {
            record.detect.channel = channel.unwrap_or(0);
            asked.changed = true;
        }
    }
    let d = &mut record.detect;
    asked.changed |= drag(
        ui,
        "Diameter of one object, px",
        &mut d.diameter,
        3.0..=2000.0,
    );
    ui.horizontal(|ui| {
        let button = widgets::primary(ui, "Count");
        let ready = !counting && pixels.iter().any(Option::is_some);
        asked.count = ui.add_enabled(ready, button).clicked();
        asked.measure = ui
            .button("Measure")
            .on_hover_text("Drag across one object on the image to set the diameter")
            .clicked();
        if counting {
            ui.spinner();
        }
    });
    widgets::caption(
        ui,
        "Automatic counts are a starting point. Check the marks before you use the number.",
    );
    ui.add_space(SP_SM);
    match purpose {
        Purpose::Fluorescence | Purpose::Histology => {
            asked.changed |= widgets::combo(
                ui,
                "Threshold",
                ("image-method", id),
                &mut d.method,
                &[
                    (Method::Otsu, "Otsu"),
                    (Method::Triangle, "Triangle"),
                    (Method::Manual, "Manual"),
                ],
            );
            if d.method == Method::Manual {
                asked.changed |= drag(ui, "Cut above", &mut d.manual, 0.0..=1e9);
            }
        }
        Purpose::Colonies => {
            asked.changed |= widgets::combo(
                ui,
                "Colonies are",
                ("image-polarity", id),
                &mut d.polarity,
                &[
                    (Polarity::Auto, "Automatic"),
                    (Polarity::Lighter, "Lighter than the agar"),
                    (Polarity::Darker, "Darker than the agar"),
                ],
            );
        }
        Purpose::Hemocytometer => {}
    }
    asked.changed |= drag(
        ui,
        "Sensitivity (higher finds fewer)",
        &mut d.sensitivity,
        0.5..=50.0,
    );
    if purpose != Purpose::Hemocytometer {
        asked.changed |= drag(
            ui,
            "Smallest area, px (0: auto)",
            &mut d.min_area,
            0.0..=1e8,
        );
        asked.changed |= drag(ui, "Largest area, px (0: auto)", &mut d.max_area, 0.0..=1e8);
        asked.changed |= ui
            .checkbox(&mut d.edges, "Leave out objects on the edge")
            .changed();
    }
    if purpose == Purpose::Histology {
        asked.changed |= widgets::combo(
            ui,
            "Stains",
            ("image-stain", id),
            &mut d.stain,
            &[(Stain::HDab, "Haematoxylin and DAB"), (Stain::He, "H&E")],
        );
        if d.stain == Stain::HDab {
            asked.changed |= drag(
                ui,
                "DAB positive above (OD)",
                &mut d.positive_above,
                0.0..=2.4,
            );
        }
    }
    if purpose == Purpose::Fluorescence && record.channels.len() > 1 {
        let mut positive = record.detect.positive_channel;
        if channel_combo(ui, "Positive for", record, &mut positive, Some("Nothing")) {
            record.detect.positive_channel = positive;
            // A starting point, to be adjusted by eye.
            if let Some(plane) = positive.and_then(|i| aligned(record, pixels, i)) {
                record.detect.positive_above = otsu(&plane.grey().data);
            }
            asked.changed = true;
        }
        if record.detect.positive_channel.is_some() {
            asked.changed |= drag(
                ui,
                "Positive when the mean is above",
                &mut record.detect.positive_above,
                0.0..=1e9,
            );
        }
    }
    results(ui, record, stats, &mut asked);
    asked
}

fn results(ui: &mut Ui, record: &mut ImageRecord, stats: &Stats, asked: &mut Asked) {
    widgets::section(ui, "Result");
    let total = record.marks.len();
    let ones = record.marks.iter().filter(|m| m.class == 1).count();
    let percent = |n: usize| 100.0 * n as f64 / total.max(1) as f64;
    let p = theme::palette(ui);
    ui.label(format!("{total} marked"));
    match record.purpose {
        Purpose::Fluorescence => {
            if record.detect.positive_channel.is_some() || ones > 0 {
                ui.label(format!("{ones} positive ({:.1} %)", percent(ones)));
            }
            if let Some(r) = stats.pearson {
                ui.label(format!("Pearson r = {r:.3}"));
            }
            if let Some((m1, m2)) = stats.manders {
                ui.label(format!("Manders M1 = {m1:.3}, M2 = {m2:.3}"));
            }
        }
        Purpose::Histology => {
            if record.detect.stain == Stain::HDab {
                ui.label(format!("{ones} DAB positive ({:.1} %)", percent(ones)));
            }
        }
        Purpose::Colonies => {
            asked.changed |= number(ui, "Volume plated", &mut record.plated_ml, 0.01, " mL");
            let speed = record.plate_dilution.abs() / 100.0;
            asked.changed |= number(
                ui,
                "Dilution plated, as a fraction (1e-6)",
                &mut record.plate_dilution,
                speed,
                "",
            );
            match cfu_per_ml(total, record.plated_ml, record.plate_dilution) {
                Some(cfu) => ui.label(format!("{cfu:.2e} CFU/mL")),
                None => ui.label("Set a volume and a dilution above zero."),
            };
            if !(25..=250).contains(&total) {
                widgets::small(ui, "Count plates with 25 to 250 colonies.", p.warn);
            }
        }
        Purpose::Hemocytometer => {
            ui.label(format!("{} live, {ones} dead", total - ones));
            if counting_regions(record).is_empty() {
                widgets::caption(
                    ui,
                    "No rectangle drawn: the whole image counts as one large square.",
                );
            } else {
                widgets::caption(ui, "Each rectangle is one large square.");
            }
            asked.save_count = ui
                .add_enabled(total > 0, egui::Button::new("Save as cell count"))
                .clicked();
        }
    }
    let mut remove = None;
    if !record.rois.is_empty() && record.purpose != Purpose::Colonies {
        widgets::section(ui, "Regions");
    }
    if record.purpose != Purpose::Colonies {
        for (i, roi) in record.rois.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}", i + 1));
                asked.changed |= ui.checkbox(&mut roi.background, "Background").changed();
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
            });
            if record.purpose == Purpose::Fluorescence
                && let Some((_, s, ctcf)) = stats.rois.iter().find(|r| r.0 == i)
            {
                let ctcf = ctcf.map_or_else(String::new, |v| format!(" · CTCF {v:.0}"));
                widgets::caption(
                    ui,
                    &format!(
                        "Area {:.0} · mean {:.1} · integrated {:.0}{ctcf}",
                        s.area, s.mean, s.integrated
                    ),
                );
            }
        }
    } else if !record.rois.is_empty() {
        widgets::caption(ui, "Pan and drag the dots to move or resize the plate.");
    }
    if let Some(i) = remove {
        record.rois.remove(i);
        asked.changed = true;
    }
}

#[cfg(test)]
mod tests {
    use severo_core::images::Channel;

    use super::*;

    /// A colour picture with a disc of radius 15 at each place.
    fn painted(background: [f32; 3], discs: &[(f32, f32, [f32; 3])]) -> Vec<Option<Pixels>> {
        let (w, h) = (300, 200);
        let planes = [0, 1, 2].map(|c| {
            let data = (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    discs
                        .iter()
                        .find(|d| (x - d.0).hypot(y - d.1) <= 15.0)
                        .map_or(background[c], |d| d.2[c])
                })
                .collect();
            Plane::new(w, h, data, 255.0)
        });
        vec![Some(Pixels::Rgb(planes))]
    }

    fn record(purpose: Purpose) -> ImageRecord {
        ImageRecord {
            purpose,
            channels: vec![Channel::default()],
            ..ImageRecord::default()
        }
    }

    fn classes(marks: &[Mark]) -> (usize, usize) {
        let ones = marks.iter().filter(|m| m.class == 1).count();
        (marks.len() - ones, ones)
    }

    #[test]
    fn every_purpose_counts_a_colour_picture() {
        // Blue haematoxylin nuclei, and two brown with DAB.
        let (blue, brown) = ([100.0, 90.0, 180.0], [140.0, 85.0, 45.0]);
        let tissue = painted(
            [235.0; 3],
            &[
                (50.0, 50.0, blue),
                (130.0, 50.0, blue),
                (210.0, 50.0, blue),
                (50.0, 140.0, brown),
                (130.0, 140.0, brown),
            ],
        );
        let marks = count(&record(Purpose::Histology), &tissue).unwrap();
        assert_eq!(classes(&marks), (3, 2));

        let dark = [60.0; 3];
        let plate = painted(
            [170.0; 3],
            &[
                (80.0, 60.0, dark),
                (160.0, 100.0, dark),
                (230.0, 150.0, dark),
            ],
        );
        let marks = count(&record(Purpose::Colonies), &plate).unwrap();
        assert_eq!(classes(&marks), (3, 0));

        let chamber = painted(
            [180.0; 3],
            &[
                (60.0, 60.0, [230.0; 3]),
                (150.0, 120.0, [230.0; 3]),
                (240.0, 60.0, [50.0, 70.0, 170.0]),
            ],
        );
        let counted = record(Purpose::Hemocytometer);
        let marks = count(&counted, &chamber).unwrap();
        assert_eq!(classes(&marks), (2, 1));

        let grey = vec![Some(Pixels::Grey(Plane::new(2, 2, vec![0.0; 4], 255.0)))];
        assert!(count(&record(Purpose::Histology), &grey).is_err());
    }
}
