//! TIFF (8, 16 and 32 bit, several pages), PNG and JPEG.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use image::{DynamicImage, ImageReader};
use tiff::ColorType;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

use crate::Plane;

const MAX_PIXELS: u64 = 100_000_000;
/// All pages and colours together: 1.2 GB as `f32`.
const MAX_SAMPLES: u64 = 300_000_000;
const UNSUPPORTED: &str = "Export it as TIFF or PNG from the microscope software";

#[derive(Debug)]
pub struct Loaded {
    pub planes: Vec<Plane>,
    /// The planes are exactly the R, G and B of one colour image.
    pub rgb: bool,
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "tif" | "tiff" => tiff(path),
        "png" | "jpg" | "jpeg" => picture(path),
        _ => Err(UNSUPPORTED.to_owned()),
    }
}

fn unreadable(error: impl std::fmt::Display) -> String {
    format!("Cannot read the image ({error}). {UNSUPPORTED}")
}

fn check_size(w: u32, h: u32) -> Result<(), String> {
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!(
            "The image is larger than 100 megapixels ({w} × {h})"
        ));
    }
    Ok(())
}

/// Splits interleaved samples into planes, keeping the first `keep` of each pixel.
fn split(w: usize, h: usize, samples: &[f32], channels: usize, max: Option<f32>) -> Vec<Plane> {
    let keep = if channels >= 3 { 3 } else { 1 };
    (0..keep)
        .map(|c| {
            let data: Vec<f32> = samples
                .iter()
                .skip(c)
                .step_by(channels)
                .map(|&v| if v.is_finite() { v } else { 0.0 })
                .collect();
            let max = max.unwrap_or_else(|| {
                let top = data.iter().copied().fold(0.0, f32::max);
                if top > 0.0 { top } else { 1.0 }
            });
            Plane::new(w, h, data, max)
        })
        .collect()
}

fn tiff(path: &Path) -> Result<Loaded, String> {
    let file = BufReader::new(File::open(path).map_err(unreadable)?);
    let mut decoder = Decoder::new(file)
        .map_err(unreadable)?
        .with_limits(Limits::unlimited());
    let mut planes = Vec::new();
    let mut size = None;
    let (mut pages, mut total) = (0, 0u64);
    let colour = loop {
        let (w, h) = decoder.dimensions().map_err(unreadable)?;
        check_size(w, h)?;
        if *size.get_or_insert((w, h)) != (w, h) {
            return Err(format!("The pages have different sizes. {UNSUPPORTED}"));
        }
        let channels = match decoder.colortype().map_err(unreadable)? {
            ColorType::Gray(8 | 16 | 32) => 1,
            ColorType::RGB(8 | 16) => 3,
            ColorType::RGBA(8 | 16) => 4,
            other => return Err(unreadable(format!("{other:?} pixels"))),
        };
        let planar = decoder
            .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
            .map_err(unreadable)?;
        if channels > 1 && planar == Some(2) {
            return Err(unreadable("colours stored as separate planes"));
        }
        total += u64::from(w) * u64::from(h) * channels as u64;
        if total > MAX_SAMPLES {
            return Err("The file holds too many pages to open at once".to_owned());
        }
        let (samples, max): (Vec<f32>, Option<f32>) =
            match decoder.read_image().map_err(unreadable)? {
                DecodingResult::U8(v) => (v.into_iter().map(f32::from).collect(), Some(255.0)),
                DecodingResult::U16(v) => (v.into_iter().map(f32::from).collect(), Some(65535.0)),
                DecodingResult::U32(v) => (v.into_iter().map(|v| v as f32).collect(), None),
                DecodingResult::F32(v) => (v, None),
                _ => return Err(unreadable("unusual pixel type")),
            };
        let (w, h) = (w as usize, h as usize);
        if samples.len() != w * h * channels {
            return Err(unreadable("unexpected amount of data"));
        }
        planes.extend(split(w, h, &samples, channels, max));
        pages += 1;
        if !decoder.more_images() {
            break channels >= 3;
        }
        decoder.next_image().map_err(unreadable)?;
    };
    Ok(Loaded {
        planes,
        rgb: pages == 1 && colour,
    })
}

fn picture(path: &Path) -> Result<Loaded, String> {
    let open = || {
        ImageReader::open(path)
            .map_err(unreadable)?
            .with_guessed_format()
            .map_err(unreadable)
    };
    let (w, h) = open()?.into_dimensions().map_err(unreadable)?;
    check_size(w, h)?;
    let mut reader = open()?;
    reader.no_limits();
    let image = reader.decode().map_err(unreadable)?;
    let channels = usize::from(image.color().channel_count());
    let deep = image.color().bytes_per_pixel() / image.color().channel_count() > 1;
    let (samples, max): (Vec<f32>, f32) = match image {
        DynamicImage::ImageLuma8(i) => (i.into_raw().into_iter().map(f32::from).collect(), 255.0),
        DynamicImage::ImageLumaA8(i) => (i.into_raw().into_iter().map(f32::from).collect(), 255.0),
        DynamicImage::ImageRgb8(i) => (i.into_raw().into_iter().map(f32::from).collect(), 255.0),
        DynamicImage::ImageRgba8(i) => (i.into_raw().into_iter().map(f32::from).collect(), 255.0),
        DynamicImage::ImageLuma16(i) => {
            (i.into_raw().into_iter().map(f32::from).collect(), 65535.0)
        }
        DynamicImage::ImageLumaA16(i) => {
            (i.into_raw().into_iter().map(f32::from).collect(), 65535.0)
        }
        DynamicImage::ImageRgb16(i) => (i.into_raw().into_iter().map(f32::from).collect(), 65535.0),
        DynamicImage::ImageRgba16(i) => {
            (i.into_raw().into_iter().map(f32::from).collect(), 65535.0)
        }
        _ => return Err(unreadable(if deep { "float pixels" } else { "pixel type" })),
    };
    let planes = split(w as usize, h as usize, &samples, channels, Some(max));
    Ok(Loaded {
        rgb: planes.len() == 3,
        planes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiff::encoder::{TiffEncoder, colortype};

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("severo-image-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_16_bit_two_page_tiff_loads_as_two_planes_with_exact_values() {
        let path = temp("two.tif");
        let pages: [[u16; 6]; 2] = [[0, 1, 2, 300, 4000, 65535], [9, 8, 7, 6, 5, 4]];
        {
            let mut encoder = TiffEncoder::new(File::create(&path).unwrap()).unwrap();
            for page in &pages {
                encoder
                    .write_image::<colortype::Gray16>(3, 2, page)
                    .unwrap();
            }
        }
        let loaded = load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(!loaded.rgb);
        assert_eq!(loaded.planes.len(), 2);
        for (plane, page) in loaded.planes.iter().zip(pages) {
            assert_eq!((plane.w, plane.h, plane.max), (3, 2, 65535.0));
            assert_eq!(plane.data, page.map(f32::from));
        }
    }

    #[test]
    fn a_colour_png_is_three_planes_and_a_16_bit_one_keeps_its_depth() {
        let path = temp("rgb.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();
        let loaded = load(&path).unwrap();
        assert!(loaded.rgb);
        assert_eq!(loaded.planes[2].data, [3.0; 4]);
        image::ImageBuffer::from_pixel(2, 2, image::Luma([40000u16]))
            .save(&path)
            .unwrap();
        let loaded = load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(loaded.planes[0].data, [40000.0; 4]);
        assert!(load(Path::new("x.czi")).unwrap_err().contains("Export it"));
    }
}
