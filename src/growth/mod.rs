//! Growth curves: values over time, their fits and the figure.

pub(crate) mod export;

pub use severo_core::growth::model;

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{DragValue, RichText, Ui};
use severo_core::figure::{self, Scene};
use severo_core::growth::{calc, import};

use crate::format::short_date;
use crate::lab::{Id, Lab};
use crate::theme::{self, SP_MD, SP_SM, T_LABEL};
use crate::ui_state::{UiState, View};
use crate::widgets::{self, Needle, RowAction};
use crate::{attach, chart, notebook};
use model::{
    COLOURS, ErrorKind, Fit, GrowthCurve, GrowthPoint, GrowthSeries, Legend, Quantity, Scale,
};

#[derive(Clone, Copy)]
enum Dialog {
    DeleteCurve(Id),
    DeleteSeries(Id, Id),
}

/// Never saved.
#[derive(Default)]
pub struct State {
    selected: Option<Id>,
    dialog: Option<Dialog>,
    paste: String,
    /// What the last paste could not read.
    rejected: Vec<String>,
    culture: Option<Id>,
    picked: HashSet<Id>,
    /// The series picked counts go to; `None` makes a new one.
    target: Option<Id>,
    /// The save dialog in flight.
    pending: Option<Receiver<export::Outcome>>,
}

impl State {
    pub fn modal_open(&self) -> bool {
        self.dialog.is_some() || self.pending.is_some()
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.dialog = None;
        self.reset_drafts();
    }

    /// What was typed or ticked for one experiment does not follow to another.
    fn reset_drafts(&mut self) {
        self.paste.clear();
        self.rejected.clear();
        self.picked.clear();
        self.culture = None;
        self.target = None;
    }

    fn select(&mut self, id: Id) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.reset_drafts();
        }
    }
}

pub fn open(st: &mut UiState, id: Id) {
    st.view = View::Growth;
    st.growth.select(id);
}

fn create(lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let id = lab.new_id();
    let mut curve = GrowthCurve {
        id,
        ..GrowthCurve::default()
    };
    add_series(lab, &mut curve, "Series 1".to_owned());
    lab.growth.push(curve);
    open(st, id);
    st.created(id);
    *dirty = true;
}

/// A series in the next unused colour.
fn add_series(lab: &mut Lab, curve: &mut GrowthCurve, name: String) -> Id {
    let id = lab.new_id();
    let colour = COLOURS
        .into_iter()
        .find(|c| curve.series.iter().all(|s| s.colour != *c))
        .unwrap_or(COLOURS[curve.series.len() % COLOURS.len()]);
    curve.series.push(GrowthSeries {
        id,
        name,
        colour,
        ..GrowthSeries::default()
    });
    id
}

pub fn show(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    widgets::ensure_selected(
        &mut st.growth.selected,
        |id| lab.growth.iter().any(|g| g.id == id),
        || lab.growth.iter().max_by_key(|g| g.date).map(|g| g.id),
    );
    finish_export(st);
    list(ui, lab, st, dirty);

    let Some(index) = st
        .growth
        .selected
        .and_then(|id| lab.growth.iter().position(|g| g.id == id))
    else {
        widgets::detail(ui, |ui| {
            if widgets::empty_state(
                ui,
                "No experiment selected",
                "Follow cells or a culture over time and fit how fast they grow.",
                "New experiment",
            ) {
                create(lab, st, dirty);
            }
        });
        return;
    };

    // Taken out, so it can be edited while the lab's counts are read.
    let mut curve = std::mem::take(&mut lab.growth[index]);
    widgets::detail(ui, |ui| detail(ui, lab, &mut curve, st, dirty));
    lab.growth[index] = curve;
    dialogs(ui, lab, st, dirty);
}

fn list(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let mut new_clicked = false;
    widgets::list_panel(ui, "growth-list").show(ui, |ui| {
        new_clicked = widgets::list_header(ui, "Growth curves", true);
        widgets::search(ui, &mut st.search, "Search experiments");
        ui.add_space(SP_SM);
        let needle = Needle::new(&st.search);
        let mut curves: Vec<&GrowthCurve> = lab
            .growth
            .iter()
            .filter(|g| needle.matches(&[&g.name, &g.notes]))
            .collect();
        curves.sort_by_key(|g| std::cmp::Reverse((g.date, g.id)));
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if curves.is_empty() {
                    if lab.growth.is_empty() {
                        new_clicked |= widgets::empty_state(
                            ui,
                            "No experiments yet",
                            "Type, paste or link cell counts to draw a growth curve.",
                            "New experiment",
                        );
                    } else {
                        widgets::caption(ui, "No experiment matches this search.");
                    }
                    return;
                }
                for curve in curves {
                    let response = widgets::list_item(
                        ui,
                        ("growth", curve.id),
                        curve.display_name(),
                        &format!(
                            "{} · {}",
                            short_date(curve.date),
                            crate::format::count(curve.series.len(), "condition")
                        ),
                        None,
                        st.growth.selected == Some(curve.id),
                    );
                    let mut action = response.clicked().then_some(RowAction::Open);
                    response.context_menu(|ui| {
                        ui.set_min_width(180.0);
                        action = widgets::record_menu(
                            ui,
                            "Open experiment",
                            "Copy name",
                            curve.display_name(),
                            "Remove experiment",
                        )
                        .or(action);
                    });
                    match action {
                        Some(RowAction::Open) => st.growth.select(curve.id),
                        Some(RowAction::Delete) => {
                            st.growth.dialog = Some(Dialog::DeleteCurve(curve.id));
                        }
                        None => {}
                    }
                }
            });
    });
    if new_clicked {
        create(lab, st, dirty);
    }
}

fn detail(ui: &mut Ui, lab: &mut Lab, curve: &mut GrowthCurve, st: &mut UiState, dirty: &mut bool) {
    header(ui, lab, curve, st, dirty);
    links(ui, lab, curve, st, dirty);
    ui.add_space(SP_SM);
    let scene = figure::growth_scene(curve, lab, &chart::figure_colours(ui));
    plot(ui, lab, curve, &scene);
    results(ui, lab, curve);
    widgets::section(ui, "Conditions");
    data(ui, lab, curve, st, dirty);
    if curve.quantity.from_counts() {
        widgets::section(ui, "Add from cell counts");
        from_counts(ui, lab, curve, st, dirty);
    }
    widgets::section(ui, "Paste a table");
    paste(ui, lab, curve, st, dirty);
    ui.add_space(SP_MD);
    egui::CollapsingHeader::new(RichText::new("Figure").font(theme::display(theme::T_SECTION)))
        .id_salt("growth-style")
        .default_open(true)
        .show(ui, |ui| *dirty |= style(ui, curve, &scene));
    widgets::section(ui, "Notes");
    *dirty |= widgets::multiline(ui, "Conditions, observations", &mut curve.notes, 3);
}

fn header(ui: &mut Ui, lab: &mut Lab, curve: &mut GrowthCurve, st: &mut UiState, dirty: &mut bool) {
    let focus = st.take_focus(curve.id);
    let attachable = st.store.is_some() && curve.note_id.is_some();
    let (mut delete, mut attach, mut chosen) = (false, false, None);
    *dirty |= widgets::record_header(ui, &mut curve.name, "Experiment", focus, |ui| {
        delete = widgets::more_menu(ui, "Delete experiment");
        ui.menu_button("Export", |ui| {
            ui.set_min_width(160.0);
            for kind in export::Kind::ALL {
                if ui.button(kind.label()).clicked() {
                    chosen = Some(kind);
                    ui.close();
                }
            }
        });
        attach = ui
            .add_enabled(attachable, egui::Button::new("Attach to entry"))
            .on_disabled_hover_text("Choose a notebook entry below; off in the example lab")
            .clicked();
    });
    if delete {
        st.growth.dialog = Some(Dialog::DeleteCurve(curve.id));
    }
    if let Some(kind) = chosen {
        st.growth.pending = Some(export::save(ui.ctx(), curve, lab, kind));
    }
    if attach && let (Some(store), Some(note)) = (st.store.clone(), curve.note_id) {
        let name = export::file_name(curve.display_name(), "png");
        let made = export::png(&export::svg(curve, lab))
            .and_then(|bytes| attach::attach_made(lab, note, &store, &name, &bytes));
        match made {
            Ok(()) => {
                *dirty = true;
                st.notify("Figure attached to the entry");
            }
            Err(err) => st.notify(err),
        }
    }
}

fn finish_export(st: &mut UiState) {
    let Some(rx) = &st.growth.pending else { return };
    let outcome = match rx.try_recv() {
        Ok(outcome) => outcome,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => Err("The export stopped.".to_owned()),
    };
    st.growth.pending = None;
    match outcome {
        Ok(Some(message)) | Err(message) => st.notify(message),
        Ok(None) => {}
    }
}

fn links(ui: &mut Ui, lab: &Lab, curve: &mut GrowthCurve, st: &mut UiState, dirty: &mut bool) {
    let id = curve.id;
    let cultures: Vec<(Option<Id>, &str)> = std::iter::once((None, "None"))
        .chain(lab.cultures.iter().map(|c| (Some(c.id), c.display_name())))
        .collect();
    let notes: Vec<(Option<Id>, &str)> = std::iter::once((None, "None"))
        .chain(
            lab.notes_newest_first()
                .into_iter()
                .map(|n| (Some(n.id), n.display_title())),
        )
        .collect();
    *dirty |= widgets::pair(
        ui,
        |ui| widgets::date_required(ui, ("growth-date", id), "Date", &mut curve.date),
        |ui| {
            widgets::combo(
                ui,
                "Measured",
                ("growth-quantity", id),
                &mut curve.quantity,
                &Quantity::ALL.map(|q| (q, q.label())),
            )
        },
    );
    *dirty |= widgets::pair(
        ui,
        |ui| {
            widgets::combo(
                ui,
                "Culture",
                ("growth-culture", id),
                &mut curve.culture_id,
                &cultures,
            )
        },
        |ui| {
            widgets::combo(
                ui,
                "Notebook entry",
                ("growth-note", id),
                &mut curve.note_id,
                &notes,
            )
        },
    );
    if let Some(note) = curve.note_id
        && ui.link("Open entry").clicked()
    {
        notebook::open_unfiltered(st, note);
    }
}

fn plot(ui: &mut Ui, lab: &Lab, curve: &GrowthCurve, scene: &Scene) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| chart::scene(ui, scene));
    });
    let excluded: usize = curve
        .series
        .iter()
        .map(|s| curve.data(s, lab).iter().filter(|p| p.1 <= 0.0).count())
        .sum();
    if excluded > 0 {
        let from = if curve.style.y_scale.is_log() {
            "the log axis and the fits"
        } else {
            "the fits"
        };
        widgets::caption(
            ui,
            &format!("Zero or negative values left out of {from}: {excluded}."),
        );
    }
}

fn results(ui: &mut Ui, lab: &Lab, curve: &GrowthCurve) {
    widgets::section(ui, "Growth rates");
    let logistic = curve.style.fit == Fit::Logistic;
    let p = theme::palette(ui);
    let dash = || "—".to_owned();
    let mut notes = Vec::new();
    let mut unfit = Vec::new();
    egui::ScrollArea::horizontal()
        .id_salt("growth-results")
        .show(ui, |ui| {
            egui::Grid::new(("growth-results-grid", curve.id))
                .striped(true)
                .spacing(egui::vec2(SP_MD, SP_SM))
                .show(ui, |ui| {
                    let mut heads = vec![
                        "Condition",
                        "µ (1/h)",
                        "Doubling time",
                        "R²",
                        "Doublings",
                        "Fit window",
                    ];
                    if logistic {
                        heads.extend(["K", "r (1/h)"]);
                    }
                    for head in heads {
                        widgets::small(ui, head, p.muted);
                    }
                    ui.end_row();
                    for series in &curve.series {
                        let data = curve.data(series, lab);
                        let s = calc::summary(&data, series.window);
                        let mono = |ui: &mut Ui, text: String| {
                            ui.label(RichText::new(text).size(T_LABEL).monospace());
                        };
                        ui.horizontal(|ui| {
                            swatch(ui, series.colour);
                            widgets::small(ui, series.display_name(), p.text);
                        });
                        match &s.exponential {
                            Ok(fit) => {
                                mono(ui, format!("{:.4}", fit.mu));
                                mono(ui, format!("{:.1} h", fit.doubling_time()));
                                mono(ui, format!("{:.3}", fit.r2));
                            }
                            Err(why) => {
                                widgets::small(ui, *why, p.warn);
                                mono(ui, dash());
                                mono(ui, dash());
                            }
                        }
                        mono(ui, s.doublings.map_or_else(dash, |d| format!("{d:.2}")));
                        let window = s.window.map_or_else(dash, |(a, b)| {
                            let how = match (series.window, s.whole) {
                                (Some(_), _) => " (chosen)",
                                (None, true) => " (all)",
                                (None, false) => "",
                            };
                            format!("{a}–{b} h{how}")
                        });
                        mono(ui, window);
                        if s.whole {
                            notes.push(series.display_name().to_owned());
                        }
                        if logistic {
                            match calc::logistic(&data) {
                                Ok(fit) => {
                                    // Proportional: the monospace face has no superscripts.
                                    widgets::small(ui, figure::number(fit.k), p.text);
                                    mono(ui, format!("{:.4}", fit.r));
                                }
                                Err(why) => {
                                    unfit.push(format!("{}: {why}.", series.display_name()));
                                    mono(ui, dash());
                                    mono(ui, dash());
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    for line in unfit {
        widgets::small(ui, line, p.warn);
    }
    if !notes.is_empty() {
        widgets::caption(
            ui,
            &format!(
                "No straight exponential run in {}: all its points were used.",
                notes.join(", ")
            ),
        );
    }
}

fn swatch(ui: &mut Ui, [r, g, b]: [u8; 3]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 4.0, egui::Color32::from_rgb(r, g, b));
}

/// A number that can never become NaN or infinite, which the file cannot hold.
fn value_drag(ui: &mut Ui, value: &mut f64, speed: f64) -> egui::Response {
    let before = *value;
    let response = ui.add_sized(
        [110.0, 26.0],
        DragValue::new(value).speed(speed).max_decimals(6),
    );
    if !value.is_finite() {
        *value = before;
    }
    response
}

fn data(ui: &mut Ui, lab: &mut Lab, curve: &mut GrowthCurve, st: &mut UiState, dirty: &mut bool) {
    let zero = curve.time_zero(lab);
    let curve_id = curve.id;
    let resolved: Vec<Vec<(f64, f64)>> = curve
        .series
        .iter()
        .map(|s| {
            s.points
                .iter()
                .map(|p| curve.resolve(p, lab, zero))
                .collect()
        })
        .collect();
    for (series, resolved) in curve.series.iter_mut().zip(resolved) {
        let id = series.id;
        ui.horizontal(|ui| {
            *dirty |= ui.color_edit_button_srgb(&mut series.colour).changed();
            *dirty |= ui
                .add(
                    egui::TextEdit::singleline(&mut series.name)
                        .hint_text("Condition name")
                        .desired_width(220.0),
                )
                .changed();
            if ui.button("Remove condition").clicked() {
                st.growth.dialog = Some(Dialog::DeleteSeries(curve_id, id));
            }
        });
        let title = crate::format::count(series.points.len(), "value");
        egui::CollapsingHeader::new(title)
            .id_salt(("growth-series", id))
            .default_open(series.points.len() <= 8)
            .show(ui, |ui| {
                *dirty |= points(ui, series, &resolved);
                *dirty |= window(ui, series, &resolved);
            });
        ui.add_space(SP_SM);
    }
    if ui.button("Add condition").clicked() {
        let name = format!("Series {}", curve.series.len() + 1);
        add_series(lab, curve, name);
        *dirty = true;
    }
}

fn points(ui: &mut Ui, series: &mut GrowthSeries, resolved: &[(f64, f64)]) -> bool {
    let mut changed = false;
    let mut remove = None;
    egui::Grid::new(("growth-points", series.id))
        .spacing(egui::vec2(SP_MD, SP_SM))
        .show(ui, |ui| {
            let muted = theme::palette(ui).muted;
            let hours = widgets::small(ui, "Hours", muted).id;
            let value = widgets::small(ui, "Value", muted).id;
            ui.end_row();
            for (i, (point, shown)) in series.points.iter_mut().zip(resolved).enumerate() {
                if point.count_id.is_some() {
                    widgets::small(ui, format!("{:.1}", shown.0), muted);
                    widgets::small(
                        ui,
                        format!("{} from a count", figure::number(shown.1)),
                        muted,
                    );
                } else {
                    changed |= value_drag(ui, &mut point.hours, 0.5)
                        .labelled_by(hours)
                        .changed();
                    let speed = (point.value.abs() / 100.0).max(0.01);
                    changed |= value_drag(ui, &mut point.value, speed)
                        .labelled_by(value)
                        .changed();
                }
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove {
        series.points.remove(i);
        changed = true;
    }
    if ui.button("Add value").clicked() {
        series.points.push(GrowthPoint {
            hours: resolved.last().map_or(0.0, |p| p.0 + 24.0),
            ..GrowthPoint::default()
        });
        changed = true;
    }
    changed
}

/// Lets the exponential fit's window be chosen by hand.
fn window(ui: &mut Ui, series: &mut GrowthSeries, resolved: &[(f64, f64)]) -> bool {
    let mut chosen = series.window.is_some();
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.checkbox(&mut chosen, "Choose the fit window").changed() {
            series.window =
                chosen.then(|| calc::summary(resolved, None).window.unwrap_or((0.0, 24.0)));
            changed = true;
        }
        if let Some((from, to)) = &mut series.window {
            changed |= value_drag(ui, from, 0.5).changed();
            widgets::caption(ui, "to");
            changed |= value_drag(ui, to, 0.5).changed();
            widgets::caption(ui, "h");
        }
    });
    changed
}

fn from_counts(
    ui: &mut Ui,
    lab: &mut Lab,
    curve: &mut GrowthCurve,
    st: &mut UiState,
    dirty: &mut bool,
) {
    if lab.counts.is_empty() {
        widgets::caption(ui, "No cell counts yet. Count under Cell culture.");
        return;
    }
    let cultures: Vec<(Option<Id>, &str)> = std::iter::once((None, "All cultures"))
        .chain(lab.cultures.iter().map(|c| (Some(c.id), c.display_name())))
        .collect();
    widgets::combo(
        ui,
        "Counts of",
        ("growth-count-filter", curve.id),
        &mut st.growth.culture,
        &cultures,
    );
    let linked: HashSet<Id> = curve
        .series
        .iter()
        .flat_map(|s| &s.points)
        .filter_map(|p| p.count_id)
        .collect();
    let mut counts: Vec<_> = lab
        .counts
        .iter()
        .filter(|c| st.growth.culture.is_none() || c.culture_id == st.growth.culture)
        .filter(|c| !linked.contains(&c.id) && c.result().is_some())
        .collect();
    counts.sort_by_key(|c| std::cmp::Reverse((c.at, c.id)));
    if counts.is_empty() {
        widgets::caption(ui, "Every count here is already on the curve.");
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("growth-counts")
        .max_height(180.0)
        .show(ui, |ui| {
            for count in &counts {
                let mut picked = st.growth.picked.contains(&count.id);
                let value = count.result().map_or(0.0, |r| match curve.quantity {
                    Quantity::TotalCells => r.total_live,
                    _ => r.live_per_ml,
                });
                let label = format!(
                    "{} · {} · {}",
                    count.display_name(),
                    count.at.format("%d %b %H:%M"),
                    figure::number(value)
                );
                if ui.checkbox(&mut picked, label).changed() {
                    if picked {
                        st.growth.picked.insert(count.id);
                    } else {
                        st.growth.picked.remove(&count.id);
                    }
                }
            }
        });
    if st
        .growth
        .target
        .is_some_and(|id| curve.series.iter().all(|s| s.id != id))
    {
        st.growth.target = None;
    }
    let mut targets: Vec<(Option<Id>, &str)> = curve
        .series
        .iter()
        .map(|s| (Some(s.id), s.display_name()))
        .collect();
    targets.push((None, "A new condition"));
    widgets::combo(
        ui,
        "Add to",
        ("growth-count-target", curve.id),
        &mut st.growth.target,
        &targets,
    );
    let picked: Vec<(Id, chrono::DateTime<chrono::Local>, f64)> = counts
        .iter()
        .filter(|c| st.growth.picked.contains(&c.id))
        .filter_map(|c| {
            let r = c.result()?;
            let value = match curve.quantity {
                Quantity::TotalCells => r.total_live,
                _ => r.live_per_ml,
            };
            Some((c.id, c.at, value))
        })
        .collect();
    let button = egui::Button::new("Add selected counts");
    if !ui.add_enabled(!picked.is_empty(), button).clicked() {
        return;
    }
    let target = st.growth.target.unwrap_or_else(|| {
        let name = format!("Series {}", curve.series.len() + 1);
        add_series(lab, curve, name)
    });
    // Without a start, the earliest linked count is time zero.
    let zero = curve
        .time_zero(lab)
        .into_iter()
        .chain(picked.iter().map(|p| p.1).filter(|_| curve.start.is_none()))
        .min();
    if let Some(series) = curve.series.iter_mut().find(|s| s.id == target) {
        for (id, at, value) in picked {
            // Kept beside the link in case the measured quantity changes.
            let hours = zero.map_or(0.0, |zero| (at - zero).num_seconds() as f64 / 3600.0);
            series.points.push(GrowthPoint {
                hours,
                value,
                count_id: Some(id),
            });
        }
    }
    st.growth.picked.clear();
    st.growth.target = Some(target);
    *dirty = true;
}

fn paste(ui: &mut Ui, lab: &mut Lab, curve: &mut GrowthCurve, st: &mut UiState, dirty: &mut bool) {
    widgets::caption(
        ui,
        "Time in hours first, then a column per condition. Repeated names or times are replicates.",
    );
    ui.add(
        egui::TextEdit::multiline(&mut st.growth.paste)
            .hint_text("Time\tControl\tDrug\n0\t50000\t50000\n24\t110000\t70000")
            .desired_width(f32::INFINITY)
            .desired_rows(3),
    );
    let button = egui::Button::new("Add from table");
    if ui
        .add_enabled(!st.growth.paste.trim().is_empty(), button)
        .clicked()
    {
        let parsed = import::parse(&st.growth.paste);
        let added = !parsed.series.is_empty();
        if added {
            // The blank series a new experiment starts with makes way.
            curve
                .series
                .retain(|s| !s.points.is_empty() || !s.name.starts_with("Series "));
        }
        for (name, values) in parsed.series {
            let id = match curve.series.iter().find(|s| s.name == name) {
                Some(series) => series.id,
                None => add_series(lab, curve, name),
            };
            if let Some(series) = curve.series.iter_mut().find(|s| s.id == id) {
                series
                    .points
                    .extend(values.into_iter().map(|(hours, value)| GrowthPoint {
                        hours,
                        value,
                        count_id: None,
                    }));
            }
        }
        st.growth.rejected = parsed
            .rejected
            .iter()
            .map(|r| format!("Line {}: {}", r.line, r.reason))
            .collect();
        if added {
            st.growth.paste.clear();
            *dirty = true;
        }
    }
    for line in &st.growth.rejected {
        widgets::small(ui, line.as_str(), theme::palette(ui).bad);
    }
}

fn style(ui: &mut Ui, curve: &mut GrowthCurve, scene: &Scene) -> bool {
    let before = curve.style.clone();
    let style = &mut curve.style;
    widgets::text(ui, "Title", &mut style.title);
    widgets::pair(
        ui,
        |ui| widgets::text(ui, "X label (blank is automatic)", &mut style.x_label),
        |ui| widgets::text(ui, "Y label (blank is automatic)", &mut style.y_label),
    );
    let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
        widgets::field(ui, label, add);
    };
    row(ui, "Time in", &mut |ui| {
        if widgets::tabs(ui, &mut style.days, &[(false, "Hours"), (true, "Days")]) {
            // The range was typed in the old unit.
            style.x_range = None;
        }
    });
    row(ui, "Y axis", &mut |ui| {
        widgets::tabs(
            ui,
            &mut style.y_scale,
            &[
                (Scale::Linear, "Linear"),
                (Scale::Log10, "Log 10"),
                (Scale::Log2, "Log 2"),
            ],
        );
    });
    row(ui, "Error", &mut |ui| {
        widgets::tabs(
            ui,
            &mut style.error,
            &[
                (ErrorKind::None, "None"),
                (ErrorKind::Sd, "SD"),
                (ErrorKind::Sem, "SEM"),
            ],
        );
    });
    row(ui, "Fitted curve", &mut |ui| {
        widgets::tabs(
            ui,
            &mut style.fit,
            &[
                (Fit::None, "None"),
                (Fit::Exponential, "Exponential"),
                (Fit::Logistic, "Logistic"),
            ],
        );
    });
    row(ui, "Legend", &mut |ui| {
        widgets::tabs(
            ui,
            &mut style.legend,
            &[
                (Legend::Right, "Right"),
                (Legend::Top, "Top"),
                (Legend::None, "Hidden"),
            ],
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut style.line, "Lines");
        ui.checkbox(&mut style.markers, "Markers");
        ui.checkbox(&mut style.raw_points, "Every replicate");
        ui.checkbox(&mut style.band, "Error as a band");
        ui.checkbox(&mut style.grid, "Grid");
        ui.checkbox(&mut style.normalise, "Divide by the first value");
    });
    ui.add_space(SP_SM);
    let slider = |ui: &mut Ui, label: &str, value: &mut f32, range| {
        let before = *value;
        ui.add(
            egui::Slider::new(value, range)
                .text(label)
                .trailing_fill(true),
        );
        if !value.is_finite() {
            *value = before;
        }
    };
    slider(ui, "Line width", &mut style.line_width, 0.5..=4.0);
    slider(ui, "Marker size", &mut style.marker_size, 2.0..=12.0);
    slider(ui, "Text size", &mut style.font_size, 7.0..=18.0);
    slider(ui, "Width (pt)", &mut style.width_pt, 240.0..=800.0);
    slider(ui, "Height (pt)", &mut style.height_pt, 180.0..=600.0);
    ui.add_space(SP_SM);
    range(
        ui,
        "Fix the x range",
        &mut style.x_range,
        scene.x.lo,
        scene.x.hi,
    );
    range(
        ui,
        "Fix the y range",
        &mut style.y_range,
        scene.y.lo,
        scene.y.hi,
    );
    if ui.button("Reset figure style").clicked() {
        *style = Default::default();
    }
    *style != before
}

fn range(ui: &mut Ui, label: &str, value: &mut Option<(f64, f64)>, lo: f64, hi: f64) {
    let mut fixed = value.is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut fixed, label).changed() {
            *value = fixed.then_some((lo, hi));
        }
        if let Some((from, to)) = value {
            let speed = ((*to - *from).abs() / 200.0).max(0.001);
            value_drag(ui, from, speed);
            widgets::caption(ui, "to");
            value_drag(ui, to, speed);
            if from >= to {
                widgets::small(ui, "Ignored: empty range", theme::palette(ui).bad);
            }
        }
    });
}

fn dialogs(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let Some(dialog) = st.growth.dialog else {
        return;
    };
    let (id, title, body, action) = match dialog {
        Dialog::DeleteCurve(_) => (
            "delete-growth",
            "Delete this experiment?",
            "Its values and figure settings will be removed. Cell counts stay.",
            "Delete experiment",
        ),
        Dialog::DeleteSeries(..) => (
            "delete-growth-series",
            "Remove this condition?",
            "Its values will be removed. Cell counts stay.",
            "Remove",
        ),
    };
    let Some(confirmed) = widgets::confirm(ui.ctx(), id, title, body, action) else {
        return;
    };
    if confirmed {
        match dialog {
            Dialog::DeleteCurve(curve) => {
                lab.growth.retain(|g| g.id != curve);
                st.growth.selected = None;
            }
            Dialog::DeleteSeries(curve, series) => {
                if let Some(curve) = lab.growth.iter_mut().find(|g| g.id == curve) {
                    curve.series.retain(|s| s.id != series);
                }
            }
        }
        *dirty = true;
    }
    st.growth.dialog = None;
}

#[cfg(test)]
mod tests {
    use crate::test_window::{click, exists, open, scratch};
    use crate::ui_state::View;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn a_pasted_table_gives_a_doubling_time() {
        let mut h = open(scratch("growth"));
        h.state_mut().state.view = View::Growth;
        h.run_steps(3);
        click(&mut h, "New experiment", 0);
        h.state_mut().state.growth.paste =
            "Hours\tControl\n0\t100000\n20\t200000\n40\t400000\n60\tx".to_owned();
        h.run_steps(3);
        h.get_by_role_and_label(Role::Button, "Add from table")
            .click_accesskit();
        h.run_steps(4);
        let curve = &h.state().session.lab.growth[0];
        assert_eq!(curve.series.len(), 1);
        assert_eq!(curve.series[0].points.len(), 3);
        assert!(exists(&h, "20.0 h"));
        assert!(exists(&h, "Line 5: 'x' is not a number"));
    }
}
