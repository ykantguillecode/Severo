//! Test images from a fixed seed.

use crate::Plane;
use crate::filter::gaussian;

pub struct Canvas {
    w: usize,
    h: usize,
    data: Vec<f32>,
    seed: u64,
}

impl Canvas {
    pub fn new(seed: u64, w: usize, h: usize, level: f32) -> Self {
        Self {
            w,
            h,
            data: vec![level; w * h],
            seed: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        }
    }

    /// Uniform in 0..1 (xorshift).
    pub fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, value: f32) {
        for y in (cy - ry).max(0.0) as usize..((cy + ry) as usize + 2).min(self.h) {
            for x in (cx - rx).max(0.0) as usize..((cx + rx) as usize + 2).min(self.w) {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.data[y * self.w + x] = value;
                }
            }
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, r: f32, value: f32) {
        self.ellipse(x, y, r, r, value);
    }

    /// `n` places at least `apart` from each other and `margin` from the edge.
    pub fn scatter(
        &mut self,
        n: usize,
        apart: f32,
        margin: f32,
        mut draw: impl FnMut(&mut Self, f32, f32),
    ) -> Vec<(f32, f32)> {
        let mut places: Vec<(f32, f32)> = Vec::new();
        for _ in 0..1_000_000 {
            if places.len() == n {
                break;
            }
            let x = margin + self.random() * (self.w as f32 - 2.0 * margin);
            let y = margin + self.random() * (self.h as f32 - 2.0 * margin);
            if places.iter().all(|p| (p.0 - x).hypot(p.1 - y) >= apart) {
                places.push((x, y));
            }
        }
        assert_eq!(places.len(), n, "the canvas is too small");
        for &(x, y) in &places {
            draw(self, x, y);
        }
        places
    }

    /// Lines every `step` pixels, `width` wide.
    pub fn grid(&mut self, step: usize, width: usize, value: f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                if x % step < width || y % step < width {
                    self.data[y * self.w + x] = value;
                }
            }
        }
    }

    /// Adds 0 at the left up to `rise` at the right.
    pub fn gradient(&mut self, rise: f32) {
        for (i, v) in self.data.iter_mut().enumerate() {
            *v += rise * (i % self.w) as f32 / self.w as f32;
        }
    }

    pub fn blur(&mut self, sigma: f32) {
        self.data = gaussian(&self.data, self.w, self.h, sigma);
    }

    /// Gaussian noise of standard deviation `sigma` (Box-Muller).
    pub fn noise(&mut self, sigma: f32) {
        for i in 0..self.data.len() {
            let (a, b) = (self.random().max(1e-7), self.random());
            self.data[i] += sigma * (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos();
        }
    }

    /// As an 8-bit image.
    pub fn plane(&self) -> Plane {
        let data = self
            .data
            .iter()
            .map(|v| v.round().clamp(0.0, 255.0))
            .collect();
        Plane::new(self.w, self.h, data, 255.0)
    }
}
