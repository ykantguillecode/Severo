//! Intensities and colocalisation.

use crate::threshold::otsu;
use crate::{Plane, Region};

/// Mean of the pixels within `r` of a point; `None` when it is outside.
pub fn disc_mean(plane: &Plane, x: f32, y: f32, r: f32) -> Option<f64> {
    let r = r.max(0.75);
    let disc = Region {
        ellipse: true,
        x: x - r,
        y: y - r,
        w: 2.0 * r,
        h: 2.0 * r,
    };
    mean_of(plane, disc.pixels(plane.w, plane.h)).map(|m| m.1)
}

/// Count and mean of some pixels.
fn mean_of(plane: &Plane, pixels: impl Iterator<Item = usize>) -> Option<(f64, f64)> {
    let (sum, n) = pixels.fold((0.0, 0.0), |(s, n), i| {
        (s + f64::from(plane.data[i]), n + 1.0)
    });
    (n > 0.0).then_some((n, sum / n))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionStats {
    /// Pixels.
    pub area: f64,
    pub mean: f64,
    pub integrated: f64,
}

pub fn region_stats(plane: &Plane, region: &Region) -> Option<RegionStats> {
    mean_of(plane, region.pixels(plane.w, plane.h)).map(|(area, mean)| RegionStats {
        area,
        mean,
        integrated: area * mean,
    })
}

/// Corrected total fluorescence: what the region holds above the background.
pub fn ctcf(stats: &RegionStats, background_mean: f64) -> f64 {
    stats.integrated - stats.area * background_mean
}

/// Pearson's correlation of two planes of the same size.
pub fn pearson(a: &Plane, b: &Plane) -> Option<f64> {
    let n = a.data.len().min(b.data.len()) as f64;
    if n < 2.0 {
        return None;
    }
    let mean = |p: &Plane| p.data.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.data.iter().zip(&b.data) {
        let (x, y) = (f64::from(x) - ma, f64::from(y) - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    (aa > 0.0 && bb > 0.0).then(|| ab / (aa * bb).sqrt())
}

/// Manders' M1 and M2: the share of each channel's signal that lies where the
/// other is above its Otsu threshold.
pub fn manders(a: &Plane, b: &Plane) -> Option<(f64, f64)> {
    let share = |of: &Plane, within: &Plane| {
        let cut = otsu(&within.data);
        let (mut inside, mut total) = (0.0, 0.0);
        for (&v, &w) in of.data.iter().zip(&within.data) {
            total += f64::from(v);
            if w > cut {
                inside += f64::from(v);
            }
        }
        (total > 0.0).then_some(inside / total)
    };
    Some((share(a, b)?, share(b, a)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_and_the_colocalisation_of_a_plane_with_itself() {
        let mut data = vec![10.0; 100];
        data[..50].fill(110.0);
        let plane = Plane::new(10, 10, data, 255.0);
        let top = Region {
            ellipse: false,
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 5.0,
        };
        let stats = region_stats(&plane, &top).unwrap();
        assert_eq!(
            (stats.area, stats.mean, stats.integrated),
            (50.0, 110.0, 5500.0)
        );
        assert_eq!(ctcf(&stats, 10.0), 5000.0);
        assert!((pearson(&plane, &plane).unwrap() - 1.0).abs() < 1e-12);
        let (m1, m2) = manders(&plane, &plane).unwrap();
        assert_eq!(m1, m2);
        assert!((m1 - 5500.0 / 6000.0).abs() < 1e-12);
        assert_eq!(disc_mean(&plane, 5.0, 2.0, 1.0), Some(110.0));
    }
}
