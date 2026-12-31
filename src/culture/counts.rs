//! Hemocytometer counts: list rows and detail.

use chrono::{Local, NaiveTime, Timelike};
use egui::{DragValue, Ui};
use severo_core::counts::{CellCount, SquareCount};

use super::Dialog;
use crate::calculators::CalcTab;
use crate::calculators::parts::{fmt, number, result_card};
use crate::format::short_date;
use crate::lab::{Id, Lab};
use crate::theme::{self, SP_MD, SP_SM};
use crate::ui_state::{UiState, View};
use crate::widgets::{self, Needle};

/// A new count, named after `culture` when it is of that line.
pub(super) fn create(lab: &mut Lab, st: &mut UiState, dirty: &mut bool, culture: Option<Id>) {
    let id = lab.new_id();
    let source = lab.cultures.iter().find(|c| Some(c.id) == culture);
    let count = CellCount {
        id,
        sample: source.map(|c| c.line.clone()).unwrap_or_default(),
        culture_id: source.map(|c| c.id),
        ..CellCount::default()
    };
    lab.counts.push(count);
    super::open_count(st, id);
    st.created(id);
    *dirty = true;
}

/// The counts, newest first. True when the empty state asks for a new one.
pub(super) fn rows(ui: &mut Ui, lab: &Lab, st: &mut UiState) -> bool {
    let needle = Needle::new(&st.search);
    let mut counts: Vec<&CellCount> = lab
        .counts
        .iter()
        .filter(|c| needle.matches(&[&c.sample]))
        .collect();
    counts.sort_by_key(|c| std::cmp::Reverse((c.at, c.id)));

    if counts.is_empty() {
        if lab.counts.is_empty() {
            return widgets::empty_state(
                ui,
                "No counts yet",
                "Enter what you see in the hemocytometer to get cells per mL and viability.",
                "New count",
            );
        }
        widgets::caption(ui, "No count matches this search.");
        return false;
    }
    for count in counts {
        let p = theme::palette(ui);
        let per_ml = count
            .result()
            .map_or_else(|| "—".to_owned(), |r| format!("{:.2e}", r.live_per_ml));
        if widgets::list_item(
            ui,
            ("count", count.id),
            count.display_name(),
            &short_date(count.at.date_naive()),
            Some((&per_ml, p.muted)),
            st.culture.selected_count == Some(count.id),
        )
        .clicked()
        {
            st.culture.selected_count = Some(count.id);
        }
    }
    false
}

pub(super) fn detail(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let Some(index) = st
        .culture
        .selected_count
        .and_then(|id| lab.counts.iter().position(|c| c.id == id))
    else {
        widgets::detail(ui, |ui| {
            if widgets::empty_state(
                ui,
                "No count selected",
                "Choose a count from the list, or start a new one.",
                "New count",
            ) {
                create(lab, st, dirty, None);
            }
        });
        return;
    };

    let cultures: Vec<(Option<Id>, String)> = lab
        .cultures
        .iter()
        .map(|c| (Some(c.id), c.display_name().to_owned()))
        .collect();

    widgets::detail(ui, |ui| {
        let count = &mut lab.counts[index];
        let id = count.id;
        let focus = st.take_focus(id);
        let per_ml = count.result().map(|r| r.live_per_ml).filter(|v| *v > 0.0);

        let (mut delete, mut seed, mut copy) = (false, false, false);
        *dirty |= widgets::record_header(ui, &mut count.sample, "Sample", focus, |ui| {
            delete = widgets::more_menu(ui, "Delete count");
            copy = ui.button("Copy as text").clicked();
            seed = ui
                .add_enabled(
                    per_ml.is_some(),
                    widgets::primary(ui, "Use in seeding calculator"),
                )
                .clicked();
        });
        if delete {
            st.culture.dialog = Some(Dialog::DeleteCount(id));
        }
        if copy {
            ui.ctx().copy_text(count.to_text());
            st.notify("Count copied");
        }
        if let Some(per_ml) = per_ml.filter(|_| seed) {
            st.calc.seeding.cells_per_ml = per_ml;
            st.calc.tab = CalcTab::Seeding;
            st.view = View::Calculators;
        }

        let options: Vec<(Option<Id>, &str)> = std::iter::once((None, "None"))
            .chain(cultures.iter().map(|(id, name)| (*id, name.as_str())))
            .collect();
        *dirty |= widgets::combo(
            ui,
            "Culture",
            ("count-culture", id),
            &mut count.culture_id,
            &options,
        );
        let mut date = count.at.date_naive();
        let mut time = count.at.time();
        let changed = widgets::pair(
            ui,
            |ui| widgets::date_required(ui, ("count-date", id), "Date", &mut date),
            |ui| time_input(ui, id, &mut time),
        );
        // A time skipped by a clock change has no local instant: keep the old one.
        if changed && let Some(at) = date.and_time(time).and_local_timezone(Local).earliest() {
            count.at = at;
            *dirty = true;
        }

        widgets::section(ui, "Squares");
        *dirty |= squares(ui, &mut count.squares);

        widgets::section(ui, "Dilution and volume");
        *dirty |= widgets::pair(
            ui,
            |ui| number(ui, "Dilution factor", &mut count.dilution, 0.1, "×"),
            |ui| number(ui, "Suspension volume", &mut count.volume_ml, 0.1, " mL"),
        );
        ui.add_space(SP_SM);
        card(ui, count);

        widgets::section(ui, "Notes");
        *dirty |= widgets::multiline(ui, "Count notes", &mut count.notes, 3);
    });
}

fn squares(ui: &mut Ui, squares: &mut Vec<SquareCount>) -> bool {
    let mut changed = false;
    let mut remove = None;
    egui::Grid::new("count-squares")
        .spacing(egui::vec2(SP_MD, SP_SM))
        .show(ui, |ui| {
            let muted = theme::palette(ui).muted;
            widgets::small(ui, "Square", muted);
            let live = widgets::small(ui, "Live", muted).id;
            let dead = widgets::small(ui, "Dead", muted).id;
            ui.end_row();
            for (i, square) in squares.iter_mut().enumerate() {
                ui.label((i + 1).to_string());
                for (value, header) in [(&mut square.live, live), (&mut square.dead, dead)] {
                    changed |= ui
                        .add_sized(
                            [theme::NUMBER_WIDTH, 24.0],
                            DragValue::new(value).speed(0.2),
                        )
                        .labelled_by(header)
                        .changed();
                }
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove {
        squares.remove(i);
        changed = true;
    }
    if ui.button("Add square").clicked() {
        squares.push(SquareCount::default());
        changed = true;
    }
    changed
}

fn card(ui: &mut Ui, count: &CellCount) {
    let result = count.result();
    let r = result.as_ref();
    let cells = |v: Option<f64>| fmt(v.unwrap_or(f64::NAN), 0);
    let percent = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| format!("{v:.1} %"));
    let warning = match r {
        Some(r) => r.warnings.join(" "),
        None => "Add a square, and set a dilution and volume above zero.".to_owned(),
    };
    result_card(
        ui,
        "Live cells",
        cells(r.map(|r| r.live_per_ml)),
        "cells/mL",
        &[
            (
                "Total cells/mL".to_owned(),
                cells(r.map(|r| r.total_per_ml)),
            ),
            (
                "Total live cells".to_owned(),
                cells(r.map(|r| r.total_live)),
            ),
            ("Viability".to_owned(), percent(r.and_then(|r| r.viability))),
            (
                "Counting error".to_owned(),
                percent(r.and_then(|r| r.error_percent)),
            ),
        ],
        "Mix the suspension again before you take cells from it.",
        (!warning.is_empty()).then_some(warning.as_str()),
    );
}

/// `HH:MM`; the text is kept while it is being typed.
fn time_input(ui: &mut Ui, salt: Id, value: &mut NaiveTime) -> bool {
    let id = ui.make_persistent_id(("time-input", salt));
    let shown = format!("{:02}:{:02}", value.hour(), value.minute());
    let mut buf = ui
        .data_mut(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| shown.clone());
    let mut changed = false;
    widgets::field(ui, "Time", |ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut buf)
                .hint_text("HH:MM")
                .desired_width(theme::NUMBER_WIDTH),
        );
        let parsed = NaiveTime::parse_from_str(buf.trim(), "%H:%M").ok();
        if response.changed()
            && let Some(time) = parsed
        {
            *value = time;
            changed = true;
        }
        if parsed.is_none() {
            widgets::small(ui, "Use the format HH:MM.", theme::palette(ui).bad);
        } else if !response.has_focus() && !changed {
            buf = shown;
        }
    });
    ui.data_mut(|d| d.insert_temp(id, buf));
    changed
}

#[cfg(test)]
mod tests {
    use egui::Key;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;

    use crate::test_window::{click, exists, keys, open, scratch};

    #[test]
    fn typed_counts_give_a_concentration_and_viability() {
        let mut h = open(scratch("count"));
        keys(&mut h, Key::Num5);
        click(&mut h, "Cell counts", 0);
        click(&mut h, "New count", 0);
        for (column, nth, text) in [
            ("Live", 0, "50"),
            ("Live", 1, "52"),
            ("Live", 2, "48"),
            ("Live", 3, "50"),
            ("Dead", 0, "10"),
        ] {
            h.get_all_by_role_and_label(Role::SpinButton, column)
                .nth(nth)
                .expect("a square")
                .focus();
            h.run_steps(2);
            // The focused value is all selected, so typing replaces it.
            h.event(egui::Event::Text(text.to_owned()));
            h.run_steps(2);
        }
        let count = &h.state().session.lab.counts[0];
        assert_eq!(count.result().unwrap().live_per_ml, 1.0e6);
        assert!(exists(&h, "1000000"));
        assert!(exists(&h, "95.2 %"));

        click(&mut h, "Use in seeding calculator", 0);
        assert_eq!(h.state().state.calc.seeding.cells_per_ml, 1.0e6);
        assert!(exists(&h, "Cell suspension per well"));
    }

    #[test]
    fn typing_nan_or_inf_keeps_a_file_that_loads() {
        let mut h = open(scratch("count-nan"));
        keys(&mut h, Key::Num5);
        click(&mut h, "Cell counts", 0);
        click(&mut h, "New count", 0);
        // After the live and dead fields of the four squares.
        for (nth, text) in [(8, "nan"), (9, "inf")] {
            h.get_all_by_role(Role::SpinButton)
                .nth(nth)
                .expect("a field")
                .focus();
            h.run_steps(2);
            h.event(egui::Event::Text(text.to_owned()));
            h.run_steps(2);
        }
        let lab = &h.state().session.lab;
        let json = serde_json::to_string(lab).unwrap();
        serde_json::from_str::<crate::lab::Lab>(&json).unwrap();
        assert_eq!(
            (lab.counts[0].dilution, lab.counts[0].volume_ml),
            (2.0, 1.0)
        );
    }
}
