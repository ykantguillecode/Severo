//! The channel panel.

use egui::{DragValue, Ui};
use severo_core::images::{Channel, ImageRecord};
use severo_image::threshold::auto_contrast;

use super::analysis::Pixels;
use super::canvas::Show;
use crate::theme::SP_SM;
use crate::widgets;

/// Black and white points to start from: a colour image as it is, a single
/// channel stretched.
pub fn levels(pixels: &Pixels) -> (f32, f32) {
    match pixels {
        Pixels::Grey(p) => auto_contrast(&p.data),
        Pixels::Rgb([r, ..]) => (0.0, r.max),
    }
}

/// Returns whether the record changed.
pub fn panel(
    ui: &mut Ui,
    record: &mut ImageRecord,
    pixels: &[Option<Pixels>],
    show: &mut Show,
) -> bool {
    let mut changed = false;
    widgets::section(ui, "Channels");
    let mut options = vec![(Show::All, "All channels".to_owned())];
    if record.purpose == severo_core::images::Purpose::Histology {
        options.push((Show::Stain(false), "Haematoxylin".to_owned()));
        options.push((Show::Stain(true), "DAB or eosin".to_owned()));
    }
    for (i, c) in record.channels.iter().enumerate() {
        options.push((Show::Grey(i), format!("{} in grey", c.name)));
    }
    let options: Vec<(Show, &str)> = options.iter().map(|(v, s)| (*v, s.as_str())).collect();
    widgets::combo(ui, "Show", ("image-show", record.id), show, &options);

    let mut remove = None;
    for (i, channel) in record.channels.iter_mut().enumerate() {
        ui.push_id(("channel", i), |ui| {
            let loaded = pixels.get(i).and_then(Option::as_ref);
            let (edited, gone) = row(ui, channel, loaded);
            changed |= edited;
            if gone {
                remove = Some(i);
            }
        });
        ui.separator();
    }
    if let Some(i) = remove {
        record.channels.remove(i);
        let d = &mut record.detect;
        d.channel = 0;
        d.positive_channel = None;
        *show = Show::All;
        changed = true;
    }
    changed
}

/// Whether the channel changed, and whether to remove it.
fn row(ui: &mut Ui, channel: &mut Channel, pixels: Option<&Pixels>) -> (bool, bool) {
    let (mut changed, mut gone) = (false, false);
    ui.horizontal(|ui| {
        changed |= ui
            .checkbox(&mut channel.visible, "")
            .on_hover_text("Visible")
            .changed();
        if !matches!(pixels, Some(Pixels::Rgb(_))) {
            changed |= ui
                .color_edit_button_srgb(&mut channel.colour)
                .on_hover_text("Colour")
                .changed();
        }
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut channel.name)
                    .desired_width(ui.available_width() - SP_SM),
            )
            .changed();
    });
    let speed = ((channel.hi - channel.lo).abs() / 200.0).max(0.01);
    ui.horizontal_wrapped(|ui| {
        ui.label("Black");
        changed |= ui
            .add(DragValue::new(&mut channel.lo).speed(speed))
            .changed();
        ui.label("White");
        changed |= ui
            .add(DragValue::new(&mut channel.hi).speed(speed))
            .changed();
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Gamma");
        changed |= ui
            .add(
                DragValue::new(&mut channel.gamma)
                    .speed(0.01)
                    .range(0.1..=5.0),
            )
            .changed();
        if let Some(pixels) = pixels
            && ui.button("Auto").clicked()
        {
            (channel.lo, channel.hi) = levels(pixels);
            channel.gamma = 1.0;
            changed = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Shift x");
        changed |= ui.add(DragValue::new(&mut channel.dx)).changed();
        ui.label("y");
        changed |= ui.add(DragValue::new(&mut channel.dy)).changed();
        gone = ui.button("Remove").clicked();
    });
    (changed, gone)
}
