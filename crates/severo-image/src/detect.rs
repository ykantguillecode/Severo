//! Nuclei, colonies and cells in a counting chamber.
// shortcut: classical thresholds and watershed, no learned model; marks are
// meant to be checked and corrected by hand.

use crate::filter::{background, gaussian, open_columns, open_rows};
use crate::segment::{fill_holes, objects, split_touching};
use crate::threshold::{median, median_and_spread, otsu, triangle};
use crate::{Plane, Region, region_of};

/// How much shallower than a pixel a neck can be and still not split.
const SPLIT_TOLERANCE: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Method {
    Otsu,
    Triangle,
    /// An intensity, on the scale of the image.
    Manual(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarity {
    Auto,
    Lighter,
    Darker,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Diameter of one object, pixels.
    pub diameter: f32,
    /// Higher asks for more contrast, so finds fewer. 5 is the usual value.
    pub sensitivity: f32,
    pub method: Method,
    /// Area limits in pixels; `None` is a quarter and four times the disc.
    pub min_area: Option<f32>,
    pub max_area: Option<f32>,
    pub exclude_edges: bool,
    /// Nuclei only: remove uneven illumination first.
    pub subtract_background: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            diameter: 30.0,
            sensitivity: 5.0,
            method: Method::Otsu,
            min_area: None,
            max_area: None,
            exclude_edges: false,
            subtract_background: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blob {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub class: u8,
}

impl Params {
    fn d(&self) -> f32 {
        if self.diameter.is_finite() {
            self.diameter.clamp(3.0, 2000.0)
        } else {
            30.0
        }
    }

    fn smoothing(&self) -> f32 {
        (self.d() / 10.0).max(1.0)
    }
}

/// Pixel noise from the steps between neighbours, which objects barely move.
fn noise(plane: &Plane) -> f32 {
    let mut steps: Vec<f32> = plane
        .data
        .chunks(plane.w)
        .flat_map(|row| row.windows(2).map(|p| (p[1] - p[0]).abs()))
        .collect();
    (median(&mut steps) / 0.954).max(plane.max / 510.0)
}

/// Fill holes, split, and keep what has the size and shape of one object.
fn blobs(
    mut mask: Vec<bool>,
    w: usize,
    h: usize,
    params: &Params,
    roundness: f32,
    regions: &[Region],
) -> Vec<Blob> {
    fill_holes(&mut mask, w, h);
    let disc = std::f32::consts::PI * (params.d() / 2.0).powi(2);
    let min = params.min_area.unwrap_or(disc / 4.0);
    let max = params.max_area.unwrap_or(disc * 4.0);
    objects(&split_touching(&mask, w, h, SPLIT_TOLERANCE), w, h)
        .into_iter()
        .filter(|o| o.area >= min && o.area <= max && o.circularity >= roundness)
        .filter(|o| !(params.exclude_edges && o.touches_edge))
        .filter(|o| regions.is_empty() || region_of(regions, o.x, o.y).is_some())
        .map(|o| Blob {
            x: o.x,
            y: o.y,
            r: (o.area / std::f32::consts::PI).sqrt(),
            class: 0,
        })
        .collect()
}

/// Bright nuclei on a dark background.
pub fn nuclei(plane: &Plane, params: &Params, regions: &[Region]) -> Vec<Blob> {
    let Plane { w, h, .. } = *plane;
    if plane.data.is_empty() {
        return Vec::new();
    }
    let flat = if params.subtract_background && !matches!(params.method, Method::Manual(_)) {
        let under = background(plane, 2.0 * params.d(), None);
        plane.data.iter().zip(under).map(|(v, b)| v - b).collect()
    } else {
        plane.data.clone()
    };
    let smooth = gaussian(&flat, w, h, params.smoothing());
    let cut = match params.method {
        Method::Otsu => otsu(&smooth),
        Method::Triangle => triangle(&smooth),
        Method::Manual(value) => value,
    };
    let mask: Vec<bool> = smooth.iter().map(|&v| v > cut).collect();
    // Otsu and Triangle cut pure noise in two as well: ask the two sides to
    // differ by more than the noise does.
    if !matches!(params.method, Method::Manual(_)) {
        let mean = |side: bool| {
            let (sum, n) = smooth
                .iter()
                .zip(&mask)
                .filter(|(_, m)| **m == side)
                .fold((0.0f64, 0.0f64), |(s, n), (v, _)| {
                    (s + f64::from(*v), n + 1.0)
                });
            (sum / n.max(1.0)) as f32
        };
        if mean(true) - mean(false) <= 0.4 * params.sensitivity * noise(plane) {
            return Vec::new();
        }
    }
    blobs(mask, w, h, params, 0.4, regions)
}

/// Colonies on a plate; `regions` is the plate, or nothing for the whole image.
pub fn colonies(
    luminance: &Plane,
    polarity: Polarity,
    params: &Params,
    regions: &[Region],
) -> Vec<Blob> {
    let Plane { w, h, .. } = *luminance;
    let mut plate = vec![regions.is_empty(); w * h];
    for region in regions {
        for i in region.pixels(w, h) {
            plate[i] = true;
        }
    }
    let inside = |data: &[f32]| -> Vec<f32> {
        data.iter()
            .zip(&plate)
            .filter(|(_, p)| **p)
            .map(|(v, _)| *v)
            .collect()
    };
    if !plate.contains(&true) {
        return Vec::new();
    }
    let under = background(luminance, 3.0 * params.d(), Some(&plate));
    let difference: Vec<f32> = luminance
        .data
        .iter()
        .zip(under)
        .map(|(v, b)| v - b)
        .collect();
    let smooth = background(
        &luminance.with(difference),
        params.smoothing(),
        Some(&plate),
    );
    let values = inside(&smooth);
    // From the median: colonies raise the estimate of the agar around them.
    let (middle, spread) = median_and_spread(&values);
    let values: Vec<f32> = values.iter().map(|v| v - middle).collect();
    let sign = match polarity {
        Polarity::Lighter => 1.0,
        Polarity::Darker => -1.0,
        Polarity::Auto => {
            let beyond = |sign: f32| values.iter().filter(|&&v| sign * v > 4.0 * spread).count();
            if beyond(1.0) >= beyond(-1.0) {
                1.0
            } else {
                -1.0
            }
        }
    };
    let signed: Vec<f32> = values.iter().map(|v| sign * v).collect();
    // The floor matters on flat images, where the spread is close to nothing.
    let cut = (params.sensitivity * spread).max(luminance.max * 0.02);
    // Half way up each colony, so a soft rim does not inflate its size.
    let strong: Vec<f32> = signed.iter().copied().filter(|&v| v > cut).collect();
    let half = if strong.is_empty() {
        cut
    } else {
        cut.max(median(&mut strong.clone()) / 2.0)
    };
    let mask: Vec<bool> = smooth
        .iter()
        .zip(&plate)
        .map(|(&v, &p)| p && sign * (v - middle) > half)
        .collect();
    blobs(mask, w, h, params, 0.5, regions)
}

/// Cells in a hemocytometer. Class 1 marks trypan-blue (dead) cells, which
/// needs a colour image; grey images give class 0 for all.
// shortcut: the grid is removed as horizontal and vertical lines; straighten a
// photo that is tilted by more than a degree or two.
pub fn chamber_cells(
    luminance: &Plane,
    blue_minus_red: Option<&Plane>,
    params: &Params,
    regions: &[Region],
) -> Vec<Blob> {
    let Plane { w, h, .. } = *luminance;
    if luminance.data.is_empty() {
        return Vec::new();
    }
    let d = params.d();
    let under = background(luminance, 2.0 * d, None);
    let contrast: Vec<f32> = luminance
        .data
        .iter()
        .zip(&under)
        .map(|(v, b)| (v - b).abs())
        .collect();
    let len = (3.0 * d).round() as usize;
    let rows = open_rows(&contrast, w, len);
    let columns = open_columns(&contrast, w, h, len);
    let cells: Vec<f32> = contrast
        .iter()
        .zip(rows.iter().zip(&columns))
        .map(|(v, (r, c))| (v - r.max(*c)).max(0.0))
        .collect();
    let narrow = gaussian(&cells, w, h, 0.22 * d);
    let wide = gaussian(&cells, w, h, 0.5 * d);
    let response: Vec<f32> = narrow.iter().zip(wide).map(|(a, b)| a - b).collect();
    let (middle, spread) = median_and_spread(&response);
    let cut = middle + (params.sensitivity * spread).max(luminance.max * 0.02);

    let mut peaks: Vec<(f32, usize)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let v = response[i];
            if v <= cut {
                continue;
            }
            let top = (y.saturating_sub(1)..(y + 2).min(h)).all(|ny| {
                (x.saturating_sub(1)..(x + 2).min(w)).all(|nx| v >= response[ny * w + nx])
            });
            if top {
                peaks.push((v, i));
            }
        }
    }
    peaks.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

    let apart = 0.7 * d;
    let mut kept: Vec<(f32, f32)> = Vec::new();
    // Buckets the size of the spacing: only the neighbouring ones can clash.
    let mut buckets = std::collections::HashMap::<(i32, i32), Vec<(f32, f32)>>::new();
    for (_, i) in peaks {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        let (bx, by) = ((x / apart) as i32, (y / apart) as i32);
        let clash = (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                buckets.get(&(bx + dx, by + dy)).is_some_and(|near| {
                    near.iter()
                        .any(|p| (p.0 - x).powi(2) + (p.1 - y).powi(2) < apart * apart)
                })
            })
        });
        if !clash {
            buckets.entry((bx, by)).or_default().push((x, y));
            kept.push((x, y));
        }
    }

    let colour = blue_minus_red.map(|c| (c, background(c, 2.0 * d, None)));
    kept.into_iter()
        .filter(|&(x, y)| regions.is_empty() || region_of(regions, x, y).is_some())
        .map(|(x, y)| {
            let dead = colour.as_ref().is_some_and(|(c, around)| {
                let core = Region {
                    ellipse: true,
                    x: x - 0.25 * d,
                    y: y - 0.25 * d,
                    w: 0.5 * d,
                    h: 0.5 * d,
                };
                let (mut light, mut blue, mut n) = (0.0, 0.0, 0.0f32);
                for i in core.pixels(w, h) {
                    light += luminance.data[i] - under[i];
                    blue += c.data[i] - around[i];
                    n += 1.0;
                }
                light < 0.0 && blue / n.max(1.0) > 0.08 * c.max
            });
            Blob {
                x,
                y,
                r: d / 2.0,
                class: u8::from(dead),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::Canvas;

    fn params(d: f32) -> Params {
        Params {
            diameter: d,
            ..Params::default()
        }
    }

    /// Every truth has one blob within `near`, and there are no others.
    fn matched(found: &[Blob], truth: &[(f32, f32)], near: f32) -> usize {
        truth
            .iter()
            .filter(|(x, y)| {
                found
                    .iter()
                    .filter(|b| (b.x - x).hypot(b.y - y) < near)
                    .count()
                    == 1
            })
            .count()
    }

    #[test]
    fn separate_noisy_discs_are_all_counted() {
        for (seed, d, noise, level) in [
            (1, 30.0, 8.0, 150.0),
            (2, 14.0, 6.0, 90.0),
            (3, 60.0, 20.0, 120.0),
            (4, 30.0, 15.0, 70.0),
        ] {
            let mut c = Canvas::new(seed, (d * 20.0) as usize, (d * 14.0) as usize, 20.0);
            let truth = c.scatter(60, d * 1.4, d, |c, x, y| {
                c.disc(x, y, d / 2.0, 20.0 + level)
            });
            c.noise(noise);
            let found = nuclei(&c.plane(), &params(d), &[]);
            assert_eq!(found.len(), 60, "d {d} noise {noise}");
            assert_eq!(matched(&found, &truth, d / 4.0), 60, "d {d}");
        }
    }

    #[test]
    fn varied_sizes_and_brightness_are_counted() {
        for seed in 1..=5 {
            let mut c = Canvas::new(seed, 700, 500, 15.0);
            let truth = c.scatter(50, 48.0, 36.0, |c, x, y| {
                let r = 12.0 + c.random() * 6.0;
                let level = 100.0 + c.random() * 120.0;
                let stretch = 1.0 + c.random() * 0.3;
                c.ellipse(x, y, r * stretch, r / stretch, level);
            });
            c.blur(1.5);
            c.noise(8.0);
            let found = nuclei(&c.plane(), &params(30.0), &[]);
            assert_eq!(found.len(), 50, "seed {seed}");
            assert_eq!(matched(&found, &truth, 8.0), 50, "seed {seed}");
        }
    }

    #[test]
    fn touching_pairs_count_twice() {
        for (seed, d, overlap) in [(1, 30.0, 0.95), (2, 24.0, 0.9), (3, 44.0, 0.92)] {
            let mut c = Canvas::new(seed, (d * 22.0) as usize, (d * 17.0) as usize, 10.0);
            c.scatter(20, d * 2.6, d * 1.5, |c, x, y| {
                let angle = c.random() * std::f32::consts::TAU;
                let (dx, dy) = (
                    angle.cos() * d * overlap / 2.0,
                    angle.sin() * d * overlap / 2.0,
                );
                c.disc(x - dx, y - dy, d / 2.0, 180.0);
                c.disc(x + dx, y + dy, d / 2.0, 180.0);
            });
            c.noise(5.0);
            let found = nuclei(&c.plane(), &params(d), &[]);
            assert_eq!(
                found.len(),
                40,
                "d {d} overlap {overlap} {:?}",
                found
                    .iter()
                    .map(|b| (b.x as i32, b.y as i32, b.r as i32))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_brightness_gradient_does_not_change_the_count_and_blank_gives_none() {
        let mut c = Canvas::new(5, 600, 420, 20.0);
        c.scatter(40, 45.0, 30.0, |c, x, y| c.disc(x, y, 15.0, 110.0));
        c.gradient(100.0);
        c.noise(6.0);
        assert_eq!(nuclei(&c.plane(), &params(30.0), &[]).len(), 40);

        for noise in [1.0, 8.0, 30.0] {
            let mut blank = Canvas::new(6, 600, 420, 60.0);
            blank.noise(noise);
            for method in [Method::Otsu, Method::Triangle] {
                let p = Params {
                    method,
                    ..params(30.0)
                };
                assert_eq!(nuclei(&blank.plane(), &p, &[]), [], "{noise}");
            }
            assert_eq!(
                colonies(&blank.plane(), Polarity::Auto, &params(20.0), &[]),
                []
            );
            assert_eq!(
                chamber_cells(&blank.plane(), None, &params(20.0), &[]),
                [],
                "{noise}"
            );
        }
    }

    #[test]
    fn edges_and_regions_limit_the_count() {
        let mut c = Canvas::new(7, 200, 100, 10.0);
        for x in [0.0, 60.0, 140.0] {
            c.disc(x, 50.0, 15.0, 200.0);
        }
        let mut p = params(30.0);
        assert_eq!(nuclei(&c.plane(), &p, &[]).len(), 3);
        p.exclude_edges = true;
        assert_eq!(nuclei(&c.plane(), &p, &[]).len(), 2);
        let left = Region {
            ellipse: false,
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        };
        assert_eq!(nuclei(&c.plane(), &p, &[left]).len(), 1);
    }

    #[test]
    fn colonies_are_counted_inside_the_plate_only() {
        for (seed, background, colony, rim) in [
            (8, 90.0, 180.0, 250.0),
            (9, 170.0, 90.0, 240.0),
            (10, 60.0, 100.0, 230.0),
        ] {
            let mut c = Canvas::new(seed, 640, 640, 25.0);
            c.disc(320.0, 320.0, 310.0, rim);
            c.disc(320.0, 320.0, 290.0, background);
            let mut truth = Vec::new();
            // Rings of colonies, so none leaves the plate or meets another.
            for (ring, n) in [(80.0, 8), (160.0, 14), (240.0, 18)] {
                for k in 0..n {
                    let a = k as f32 / n as f32 * std::f32::consts::TAU + ring;
                    let (x, y) = (320.0 + ring * a.cos(), 320.0 + ring * a.sin());
                    let r = 7.0 + c.random() * 5.0;
                    c.disc(x, y, r, colony);
                    truth.push((x, y));
                }
            }
            // Colonies on the bench around the plate must not count.
            c.disc(20.0, 20.0, 10.0, 200.0);
            c.disc(620.0, 620.0, 10.0, 200.0);
            c.gradient(30.0);
            c.blur(1.0);
            c.noise(5.0);
            let plate = Region {
                ellipse: true,
                x: 38.0,
                y: 38.0,
                w: 564.0,
                h: 564.0,
            };
            let found = colonies(&c.plane(), Polarity::Auto, &params(20.0), &[plate]);
            assert_eq!(found.len(), 40, "seed {seed}");
            assert_eq!(matched(&found, &truth, 6.0), 40, "seed {seed}");
        }
    }

    #[test]
    fn a_chamber_gives_live_and_dead_cells_and_no_grid() {
        for (seed, d, light) in [(11, 20.0, 230.0), (12, 30.0, 225.0), (13, 14.0, 235.0)] {
            let (w, h) = ((d * 24.0) as usize, (d * 18.0) as usize);
            let mut c = [180.0, 180.0, 180.0].map(|v| Canvas::new(seed, w, h, v));
            for channel in &mut c {
                channel.grid((d * 5.0) as usize, 2, 90.0);
            }
            let mut live = Vec::new();
            let mut dead = Vec::new();
            let mut layout = Canvas::new(seed, w, h, 0.0);
            let spots = layout.scatter(40, d * 1.5, d, |_, _, _| {});
            for (i, &(x, y)) in spots.iter().enumerate() {
                if i % 4 == 0 {
                    for (channel, v) in c.iter_mut().zip([50.0, 70.0, 170.0]) {
                        channel.disc(x, y, d / 2.0, v);
                    }
                    dead.push((x, y));
                } else {
                    // A live cell: bright, with a darker rim.
                    for channel in &mut c {
                        channel.disc(x, y, d / 2.0, 130.0);
                        channel.disc(x, y, d * 0.36, light);
                    }
                    live.push((x, y));
                }
            }
            for channel in &mut c {
                channel.gradient(25.0);
                channel.blur(0.8);
                channel.noise(4.0);
            }
            let [r, g, b] = c.map(|c| c.plane());
            let lum = crate::colour::luminance(&r, &g, &b);
            let blue = r.with(b.data.iter().zip(&r.data).map(|(b, r)| b - r).collect());
            let found = chamber_cells(&lum, Some(&blue), &params(d), &[]);
            let of = |class| -> Vec<Blob> {
                found.iter().copied().filter(|b| b.class == class).collect()
            };
            let (alive, gone) = (of(0), of(1));
            assert!(alive.len().abs_diff(30) <= 1, "d {d}: {} live", alive.len());
            assert!(gone.len().abs_diff(10) <= 1, "d {d}: {} dead", gone.len());
            assert!(matched(&alive, &live, d / 2.0) >= 29, "d {d}");
            assert!(matched(&gone, &dead, d / 2.0) >= 9, "d {d}");
            // Grey images cannot tell dead from live.
            let grey = chamber_cells(&lum, None, &params(d), &[]);
            assert!(grey.iter().all(|b| b.class == 0));
        }
    }

    /// `cargo test -p severo-image --release -- --ignored --nocapture`
    #[test]
    #[ignore = "timing"]
    fn time_on_a_large_field() {
        let mut c = Canvas::new(14, 2048, 2048, 20.0);
        c.scatter(500, 45.0, 30.0, |c, x, y| c.disc(x, y, 15.0, 170.0));
        c.noise(8.0);
        let plane = c.plane();
        for (name, run) in [
            (
                "nuclei",
                Box::new(|| nuclei(&plane, &params(30.0), &[]).len()) as Box<dyn Fn() -> usize>,
            ),
            (
                "colonies",
                Box::new(|| colonies(&plane, Polarity::Auto, &params(30.0), &[]).len()),
            ),
            (
                "chamber",
                Box::new(|| chamber_cells(&plane, None, &params(30.0), &[]).len()),
            ),
        ] {
            let start = std::time::Instant::now();
            let n = run();
            println!("{name}: {n} in {:?}", start.elapsed());
        }
    }
}
