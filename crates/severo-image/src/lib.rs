//! Image analysis on plain pixel arrays: no interface, no lab records.
//!
//! The operations match those of ImageJ (public domain, National Institutes of
//! Health), written from the published algorithms.

pub mod colour;
pub mod composite;
pub mod detect;
pub mod filter;
pub mod load;
pub mod measure;
pub mod segment;
pub mod threshold;

#[cfg(test)]
mod synthetic;

/// One greyscale image.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
    /// 255, 65535, or the largest value of float data.
    pub max: f32,
}

impl Plane {
    pub fn new(w: usize, h: usize, data: Vec<f32>, max: f32) -> Self {
        assert_eq!(data.len(), w * h);
        Self { w, h, data, max }
    }

    /// Same size and scale, other pixels.
    pub fn with(&self, data: Vec<f32>) -> Self {
        Self::new(self.w, self.h, data, self.max)
    }
}

/// A rectangle, or the ellipse inside it, in image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub ellipse: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Region {
    /// Half open, so a point on the line between two rectangles is in one only.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if self.ellipse {
            let (rx, ry) = (self.w / 2.0, self.h / 2.0);
            let (dx, dy) = ((x - self.x - rx) / rx, (y - self.y - ry) / ry);
            dx * dx + dy * dy <= 1.0
        } else {
            x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
        }
    }

    /// The pixels of a `w` × `h` image whose centre is inside, as indices.
    pub fn pixels(&self, w: usize, h: usize) -> impl Iterator<Item = usize> + '_ {
        let span = |from: f32, len: f32, limit: usize| {
            let first = from.floor().max(0.0) as usize;
            let end = ((from + len).ceil().max(0.0) as usize).min(limit);
            first..end
        };
        let columns = span(self.x, self.w, w);
        span(self.y, self.h, h).flat_map(move |y| {
            columns
                .clone()
                .filter(move |&x| self.contains(x as f32 + 0.5, y as f32 + 0.5))
                .map(move |x| y * w + x)
        })
    }
}

/// The first region that holds the point, so nothing is counted twice.
pub fn region_of(regions: &[Region], x: f32, y: f32) -> Option<usize> {
    regions.iter().position(|r| r.contains(x, y))
}
