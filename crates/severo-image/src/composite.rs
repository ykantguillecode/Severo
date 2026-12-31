//! Channels painted over each other in their colours.

use crate::Plane;

#[derive(Clone, Copy, Debug)]
pub struct Layer<'a> {
    pub plane: &'a Plane,
    pub colour: [u8; 3],
    /// Black and white points.
    pub lo: f32,
    pub hi: f32,
    pub gamma: f32,
    /// Shift of this layer, pixels.
    pub dx: i32,
    pub dy: i32,
}

/// The sum of the layers as RGBA, `w` × `h`.
pub fn composite(layers: &[Layer<'_>], w: usize, h: usize) -> Vec<u8> {
    let mut sum = vec![[0.0f32; 3]; w * h];
    for layer in layers {
        let plane = layer.plane;
        let range = (layer.hi - layer.lo).max(f32::EPSILON);
        let colour = layer.colour.map(f32::from);
        let (dx, dy) = (layer.dx as isize, layer.dy as isize);
        for y in 0..h {
            let Some(from_y) = y.checked_add_signed(-dy).filter(|&y| y < plane.h) else {
                continue;
            };
            for x in 0..w {
                let Some(from_x) = x.checked_add_signed(-dx).filter(|&x| x < plane.w) else {
                    continue;
                };
                let v = plane.data[from_y * plane.w + from_x];
                let mut level = ((v - layer.lo) / range).clamp(0.0, 1.0);
                if layer.gamma != 1.0 {
                    level = level.powf(layer.gamma);
                }
                for (s, c) in sum[y * w + x].iter_mut().zip(colour) {
                    *s += c * level;
                }
            }
        }
    }
    sum.into_iter()
        .flat_map(|[r, g, b]| {
            let byte = |v: f32| v.round().min(255.0) as u8;
            [byte(r), byte(g), byte(b), 255]
        })
        .collect()
}
