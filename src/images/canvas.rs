//! The composite picture, its marks and regions, and the pointer on them.

use egui::{Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use severo_core::images::{ImageRecord, Mark, Purpose, Roi, Stain};
use severo_image::colour;
use severo_image::composite::{Layer, composite};

use super::analysis::Pixels;
use crate::theme;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Show {
    #[default]
    All,
    Grey(usize),
    /// Histology: haematoxylin (`false`) or the second stain.
    Stain(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Pan,
    Mark,
    Rectangle,
    Ellipse,
    /// Drag across one object to set the diameter.
    Measure,
}

#[derive(Clone, Copy)]
enum Drag {
    Pan,
    /// Where it started, image pixels.
    From(Pos2),
    MovePlate(usize),
    SizePlate(usize),
}

/// Where the image is on screen.
#[derive(Default)]
pub struct Camera {
    /// Screen points per image pixel; 0 asks for a fit.
    pub zoom: f32,
    /// The image pixel at the middle of the canvas.
    pub centre: Pos2,
    drag: Option<Drag>,
}

/// The channels painted over each other, `w` × `h`, from pixels reduced by
/// `factor`.
pub fn render(
    record: &ImageRecord,
    pixels: &[Option<Pixels>],
    show: Show,
    factor: usize,
    w: usize,
    h: usize,
) -> Vec<u8> {
    const RGB: [[u8; 3]; 3] = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    const WHITE: [u8; 3] = [255, 255, 255];
    let shift = |v: i32| (v as f32 / factor as f32).round() as i32;
    // Planes made on the fly, kept while the layers borrow them.
    let mut made = Vec::new();
    for (i, (channel, pixels)) in record.channels.iter().zip(pixels).enumerate() {
        let Some(pixels) = pixels else { continue };
        match (show, pixels) {
            (Show::Stain(second), Pixels::Rgb([r, g, b])) if made.is_empty() => {
                let stain = match record.detect.stain {
                    Stain::HDab => colour::Stain::HDab,
                    Stain::He => colour::Stain::He,
                };
                let (h, s) = colour::separate(r, g, b, stain);
                let plane = if second { s } else { h };
                made.push((i, plane, WHITE, Some((0.0, 1.2))));
            }
            (Show::Grey(only), _) if only == i => made.push((i, pixels.grey(), WHITE, None)),
            (Show::All, _) if channel.visible => match pixels {
                Pixels::Grey(p) => made.push((i, p.clone(), channel.colour, None)),
                Pixels::Rgb(planes) => made.extend(
                    planes
                        .iter()
                        .zip(RGB)
                        .map(|(p, colour)| (i, p.clone(), colour, None)),
                ),
            },
            _ => {}
        }
    }
    let layers: Vec<Layer<'_>> = made
        .iter()
        .map(|(i, plane, colour, levels)| {
            let channel = &record.channels[*i];
            let (lo, hi) = levels.unwrap_or((channel.lo, channel.hi));
            Layer {
                plane,
                colour: *colour,
                lo,
                hi,
                gamma: if levels.is_some() { 1.0 } else { channel.gamma },
                dx: shift(channel.dx),
                dy: shift(channel.dy),
            }
        })
        .collect();
    composite(&layers, w, h)
}

const CLASS: [Color32; 2] = [
    Color32::from_rgb(255, 215, 0),
    Color32::from_rgb(0, 230, 230),
];

/// Class 0 is a solid circle, class 1 a dashed one, so colour is not the only
/// difference.
fn draw_mark(painter: &egui::Painter, centre: Pos2, radius: f32, class: u8) {
    let under = Stroke::new(3.0, Color32::from_black_alpha(160));
    let over = Stroke::new(1.5, CLASS[usize::from(class.min(1))]);
    painter.circle_stroke(centre, radius, under);
    if class == 0 {
        painter.circle_stroke(centre, radius, over);
    } else {
        let points: Vec<Pos2> = (0..=32)
            .map(|i| {
                let a = i as f32 / 32.0 * std::f32::consts::TAU;
                centre + radius * vec2(a.cos(), a.sin())
            })
            .collect();
        let dash = (radius * 0.6).clamp(2.0, 4.0);
        painter.extend(Shape::dashed_line(&points, over, dash, dash * 0.6));
    }
}

fn draw_roi(painter: &egui::Painter, rect: Rect, roi: &Roi, colour: Color32) {
    let stroke = Stroke::new(1.5, colour);
    if roi.ellipse {
        painter.add(Shape::ellipse_stroke(
            rect.center(),
            rect.size() / 2.0,
            stroke,
        ));
    } else {
        painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Middle);
    }
}

fn roi_between(ellipse: bool, a: Pos2, b: Pos2) -> Roi {
    let r = Rect::from_two_pos(a, b);
    Roi {
        ellipse,
        x: r.min.x,
        y: r.min.y,
        w: r.width(),
        h: r.height(),
        background: false,
    }
}

/// The plate of a colony count: the region drawn with handles.
fn plate(record: &ImageRecord) -> Option<usize> {
    (record.purpose == Purpose::Colonies)
        .then(|| record.rois.iter().position(|r| !r.background))
        .flatten()
}

/// What the pointer changed.
#[derive(Default)]
pub struct Edited {
    pub changed: bool,
    /// The marks as they were before an edit, for undo.
    pub marks_were: Option<Vec<Mark>>,
}

/// `size` is the image in pixels; `drawn` how much of it the texture covers.
pub fn show(
    ui: &mut Ui,
    record: &mut ImageRecord,
    texture: egui::TextureId,
    size: Vec2,
    drawn: Vec2,
    camera: &mut Camera,
    tool: &mut Tool,
) -> Edited {
    let mut edited = Edited::default();
    let (rect, response) = ui.allocate_exact_size(
        ui.available_size().max(vec2(80.0, 80.0)),
        Sense::click_and_drag(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Image canvas"));
    if camera.zoom <= 0.0 {
        camera.zoom = (rect.width() / size.x)
            .min(rect.height() / size.y)
            .max(1e-3);
        camera.centre = (size / 2.0).to_pos2();
    }
    if response.hovered()
        && let Some(pointer) = response.hover_pos()
    {
        let factor = ui.input(|i| (i.smooth_scroll_delta().y * 0.003).exp() * i.zoom_delta());
        if factor != 1.0 {
            let zoom = (camera.zoom * factor).clamp(0.01, 64.0);
            // The pixel under the pointer stays there.
            let offset = pointer - rect.center();
            camera.centre += offset / camera.zoom - offset / zoom;
            camera.zoom = zoom;
        }
    }
    let zoom = camera.zoom;
    let centre = camera.centre;
    let to_screen = |p: Pos2| rect.center() + (p - centre) * zoom;
    let to_image = |p: Pos2| centre + (p - rect.center()) / zoom;
    let screen_rect = |r: &Roi| {
        Rect::from_min_max(
            to_screen(pos2(r.x, r.y)),
            to_screen(pos2(r.x + r.w, r.y + r.h)),
        )
    };
    let plate = plate(record);

    if response.drag_started()
        && let Some(at) = ui.input(|i| i.pointer.press_origin())
    {
        let handle = plate.and_then(|i| {
            let r = screen_rect(&record.rois[i]);
            if at.distance(r.center()) < 12.0 {
                Some(Drag::MovePlate(i))
            } else {
                (at.distance(r.right_center()) < 12.0).then_some(Drag::SizePlate(i))
            }
        });
        let middle = response.dragged_by(egui::PointerButton::Middle);
        camera.drag = Some(match *tool {
            _ if middle => Drag::Pan,
            Tool::Pan => handle.unwrap_or(Drag::Pan),
            Tool::Mark => Drag::Pan,
            Tool::Rectangle | Tool::Ellipse | Tool::Measure => Drag::From(to_image(at)),
        });
    }
    if response.dragged() {
        let delta = response.drag_delta() / zoom;
        match camera.drag {
            Some(Drag::Pan) => camera.centre -= delta,
            Some(Drag::MovePlate(i)) => {
                if let Some(roi) = record.rois.get_mut(i) {
                    roi.x += delta.x;
                    roi.y += delta.y;
                    edited.changed = true;
                }
            }
            Some(Drag::SizePlate(i)) => {
                if let Some(roi) = record.rois.get_mut(i) {
                    let grow = delta.x.max(-roi.w.min(roi.h) / 2.0 + 4.0);
                    roi.x -= grow;
                    roi.y -= grow;
                    roi.w += 2.0 * grow;
                    roi.h += 2.0 * grow;
                    edited.changed = true;
                }
            }
            _ => {}
        }
    }
    let pointer = response.interact_pointer_pos().map(to_image);
    if response.drag_stopped() {
        if let (Some(Drag::From(from)), Some(to)) = (camera.drag, pointer) {
            if *tool == Tool::Measure {
                if from.distance(to) >= 3.0 {
                    record.detect.diameter = from.distance(to);
                    edited.changed = true;
                }
                *tool = Tool::Pan;
            } else {
                let roi = roi_between(*tool == Tool::Ellipse, from, to);
                if roi.w >= 4.0 && roi.h >= 4.0 {
                    // Colonies have one plate: a new one replaces it.
                    if record.purpose == Purpose::Colonies {
                        record.rois.clear();
                    }
                    record.rois.push(roi);
                    edited.changed = true;
                }
            }
        }
        camera.drag = None;
    }

    let secondary = response.secondary_clicked();
    if *tool == Tool::Mark
        && (response.clicked() || secondary)
        && let Some(at) = pointer
    {
        let hit = record
            .marks
            .iter()
            .enumerate()
            .map(|(i, m)| (i, at.distance(pos2(m.x, m.y)), m.r.max(6.0 / zoom)))
            .filter(|(_, d, r)| d <= r)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, ..)| i);
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < size.x && at.y < size.y;
        if hit.is_some() || (inside && !secondary) {
            edited.marks_were = Some(record.marks.clone());
            edited.changed = true;
            match hit {
                Some(i) if secondary => {
                    let mark = &mut record.marks[i];
                    mark.class = u8::from(mark.class == 0);
                    mark.manual = true;
                }
                Some(i) => {
                    record.marks.remove(i);
                }
                None => record.marks.push(Mark {
                    x: at.x,
                    y: at.y,
                    r: record.detect.diameter / 2.0,
                    class: 0,
                    manual: true,
                }),
            }
        }
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    let full = Rect::from_min_size(Pos2::ZERO, drawn);
    painter.image(
        texture,
        Rect::from_min_max(to_screen(full.min), to_screen(full.max)),
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    let accent = theme::palette(ui).accent;
    for (i, roi) in record.rois.iter().enumerate() {
        let r = screen_rect(roi);
        let colour = if roi.background {
            Color32::GRAY
        } else {
            accent
        };
        draw_roi(&painter, r, roi, colour);
        if Some(i) == plate {
            painter.circle_filled(r.center(), 5.0, colour);
            painter.circle_filled(r.right_center(), 5.0, colour);
        } else {
            painter.text(
                r.min,
                egui::Align2::LEFT_BOTTOM,
                i + 1,
                egui::FontId::proportional(theme::T_LABEL),
                colour,
            );
        }
    }
    for mark in &record.marks {
        let at = to_screen(pos2(mark.x, mark.y));
        if rect.expand(mark.r * zoom).contains(at) {
            draw_mark(&painter, at, (mark.r * zoom).max(3.0), mark.class);
        }
    }
    if let (Some(Drag::From(from)), Some(to)) = (camera.drag, pointer) {
        if *tool == Tool::Measure {
            painter.line_segment([to_screen(from), to_screen(to)], Stroke::new(2.0, accent));
        } else {
            let roi = roi_between(*tool == Tool::Ellipse, from, to);
            draw_roi(&painter, screen_rect(&roi), &roi, accent);
        }
    }
    edited
}
