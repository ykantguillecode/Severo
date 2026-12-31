//! Figures and data written to files, and the PNG that resvg draws from SVG.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use resvg::{tiny_skia, usvg};
use severo_core::figure::{self, FigureColours};
use severo_core::growth::export;

use crate::attach::block_on;
use crate::growth::model::GrowthCurve;
use crate::lab::Lab;

const DPI: f32 = 300.0;

/// What was saved and where, `None` when the dialog was cancelled.
pub type Outcome = Result<Option<String>, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Svg,
    Png,
    Csv,
    Python,
    R,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Svg, Self::Png, Self::Csv, Self::Python, Self::R];

    pub fn label(self) -> &'static str {
        match self {
            Self::Svg => "SVG",
            Self::Png => "PNG, 300 dpi",
            Self::Csv => "CSV",
            Self::Python => "Python script",
            Self::R => "R script",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Png => "png",
            Self::Csv => "csv",
            Self::Python => "py",
            Self::R => "R",
        }
    }
}

/// `name` as a file name every system takes.
pub fn file_name(name: &str, extension: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    format!("{}.{extension}", stem.trim().trim_start_matches('.'))
}

/// The figure in the light colours, whatever the theme.
pub fn svg(curve: &GrowthCurve, lab: &Lab) -> String {
    figure::to_svg(&figure::growth_scene(curve, lab, &FigureColours::LIGHT))
}

/// Draws `svg` at `zoom` times its size in pixels, with the bundled Inter.
pub fn pixmap(svg: &str, zoom: f32) -> Result<tiny_skia::Pixmap, String> {
    let fonts = usvg::FontdbResolver::new(|| {
        let mut db = usvg::fontdb::Database::new();
        for bytes in [
            &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..],
            &include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")[..],
        ] {
            db.load_font_data(bytes.to_vec());
        }
        db.set_sans_serif_family("Inter");
        db
    });
    let resolvers = usvg::Resolvers {
        font: &fonts,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &resolvers)
        .map_err(|e| format!("Could not draw the figure: {e}"))?;
    let size = tree.size();
    let (w, h) = (
        (size.width() * zoom).round() as u32,
        (size.height() * zoom).round() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("The figure has no size.")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(zoom, zoom),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

/// Rasterises `svg`, sized in points, at [`DPI`].
pub fn png(svg: &str) -> Result<Vec<u8>, String> {
    // usvg reads a point as 96/72 px.
    let pixmap = pixmap(svg, DPI / 96.0)?;
    let (w, h) = (pixmap.width(), pixmap.height());
    // The white background makes every pixel opaque, so premultiplied is plain.
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(w, h, pixmap.take())
        .ok_or("The figure has no size.")?
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("Could not encode the figure: {e}"))?;
    Ok(out.into_inner())
}

fn text(curve: &GrowthCurve, lab: &Lab, kind: Kind) -> String {
    match kind {
        Kind::Svg | Kind::Png => svg(curve, lab),
        Kind::Csv => export::csv(curve, lab),
        Kind::Python => export::python(curve, lab),
        Kind::R => export::r(curve, lab),
    }
}

/// Asks where to save and writes there, off the UI thread.
pub fn save(ctx: &egui::Context, curve: &GrowthCurve, lab: &Lab, kind: Kind) -> Receiver<Outcome> {
    let text = text(curve, lab, kind);
    let name = file_name(curve.display_name(), kind.extension());
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let dialog = rfd::AsyncFileDialog::new()
            .set_file_name(name)
            .add_filter(kind.label(), &[kind.extension()]);
        let outcome = block_on(dialog.save_file()).map_or(Ok(None), |file| {
            let bytes = match kind {
                Kind::Png => png(&text)?,
                _ => text.into_bytes(),
            };
            std::fs::write(file.path(), bytes)
                .map(|()| Some(format!("Saved {}", file.file_name())))
                .map_err(|e| format!("Could not write {}: {e}", file.file_name()))
        });
        let _ = tx.send(outcome);
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_png_has_the_size_of_the_figure_at_300_dpi() {
        let lab = severo_core::demo::lab();
        let curve = &lab.growth[0];
        let bytes = png(&svg(curve, &lab)).unwrap();
        let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (2000, 1333));
        // Something dark was drawn: the text found its font.
        assert!(img.pixels().any(|p| p[0] < 60 && p[1] < 60 && p[2] < 60));
    }
}
