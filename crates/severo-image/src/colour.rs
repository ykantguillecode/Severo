//! Colour images to single planes, including histology stain separation.

use crate::Plane;

fn combine(r: &Plane, g: &Plane, b: &Plane, f: impl Fn(f32, f32, f32) -> f32) -> Plane {
    let data = (0..r.data.len())
        .map(|i| f(r.data[i], g.data[i], b.data[i]))
        .collect();
    r.with(data)
}

pub fn luminance(r: &Plane, g: &Plane, b: &Plane) -> Plane {
    combine(r, g, b, |r, g, b| 0.299 * r + 0.587 * g + 0.114 * b)
}

/// The brightest of the three: a pseudo-coloured single channel back to grey.
pub fn brightest(r: &Plane, g: &Plane, b: &Plane) -> Plane {
    combine(r, g, b, |r, g, b| r.max(g).max(b))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stain {
    /// Haematoxylin and DAB.
    HDab,
    /// Haematoxylin and eosin.
    He,
}

const HAEMATOXYLIN: [f64; 3] = [0.650, 0.704, 0.286];

/// Optical density of each stain (Ruifrok and Johnston): haematoxylin first,
/// then DAB or eosin.
pub fn separate(r: &Plane, g: &Plane, b: &Plane, stain: Stain) -> (Plane, Plane) {
    let second = match stain {
        Stain::HDab => [0.268, 0.570, 0.776],
        Stain::He => [0.072, 0.990, 0.105],
    };
    let unit = |v: [f64; 3]| {
        let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| x / length)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let (h, s) = (unit(HAEMATOXYLIN), unit(second));
    let third = unit(cross(h, s));
    let det = dot(h, cross(s, third));
    // The columns of the inverse of the matrix whose rows are the stains.
    let to_h = cross(s, third).map(|x| x / det);
    let to_s = cross(third, h).map(|x| x / det);

    let top = f64::from(r.max);
    let density = |v: f32| -((f64::from(v) * 255.0 / top + 1.0) / 256.0).log10();
    let mut out = [
        Vec::with_capacity(r.data.len()),
        Vec::with_capacity(r.data.len()),
    ];
    for i in 0..r.data.len() {
        let od = [density(r.data[i]), density(g.data[i]), density(b.data[i])];
        out[0].push(dot(od, to_h).max(0.0) as f32);
        out[1].push(dot(od, to_s).max(0.0) as f32);
    }
    // log10(256): the density of a black pixel.
    let max = 256f32.log10();
    let [a, b] = out.map(|data| Plane::new(r.w, r.h, data, max));
    (a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pure_dab_pixel_has_no_haematoxylin() {
        // The colour DAB alone gives at density 0.8.
        let dab = [0.268, 0.570, 0.776];
        let length: f64 = dab.iter().map(|x| x * x).sum::<f64>().sqrt();
        let [r, g, b] = dab.map(|c: f64| {
            let v = 256.0 * 10f64.powf(-0.8 * c / length) - 1.0;
            Plane::new(1, 1, vec![v as f32], 255.0)
        });
        let (h, d) = separate(&r, &g, &b, Stain::HDab);
        assert!(h.data[0] < 1e-4, "{}", h.data[0]);
        assert!((d.data[0] - 0.8).abs() < 1e-4, "{}", d.data[0]);
    }
}
