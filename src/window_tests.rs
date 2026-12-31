use crate::lab::Lab;
use crate::test_window::{H, drop_file, keys, open, open_sized, scratch};
use crate::ui_state::View;
use crate::window::{MIN_HEIGHT, MIN_WIDTH};
use egui::Key;
use egui::vec2;
use egui_kittest::kittest::Queryable;

#[test]
fn dragging_the_window_corner_resizes_it() {
    let mut h = open(scratch("edge"));
    let before = h.ctx.content_rect().size();
    let start = egui::pos2(before.x - 2.0, before.y - 2.0);
    h.hover_at(start);
    h.run_steps(1);
    h.drag_at(start);
    h.run_steps(1);
    let to = start + vec2(140.0, 90.0);
    h.hover_at(to);
    h.run_steps(1);
    h.drop_at(to);
    h.run_steps(2);
    let after = h.ctx.content_rect().size();
    assert!(
        after.x > before.x + 100.0 && after.y > before.y + 60.0,
        "dragging the corner should grow the window: {before:?} -> {after:?}"
    );
}

#[test]
fn content_follows_the_window_width() {
    let path = scratch("width");
    let mut h = open(path.clone());
    keys(&mut h, Key::Num1);
    let wide = h.get_by_label("New entry").rect().right();
    h.set_size(vec2(900.0, 700.0));
    h.run_steps(3);
    let resized = h.get_by_label("New entry").rect().right();

    let mut small = open_sized(path, vec2(900.0, 700.0));
    keys(&mut small, Key::Num1);
    let narrow = small.get_by_label("New entry").rect().right();
    assert!(
        wide - resized > 300.0,
        "content should follow a resize: {wide} -> {resized}"
    );
    assert!(
        (resized - narrow).abs() < 2.0,
        "a resized window and a window opened at that size should match: {resized} vs {narrow}"
    );
}

#[test]
fn a_left_edge_press_explains_that_it_does_nothing() {
    let mut h = open(scratch("west-edge"));
    let before = h.ctx.content_rect().size();
    let start = egui::pos2(2.0, before.y / 2.0);
    h.hover_at(start);
    h.run_steps(1);
    h.drag_at(start);
    h.run_steps(1);
    let to = start - vec2(80.0, 0.0);
    h.hover_at(to);
    h.run_steps(2);
    h.drop_at(to);
    h.run_steps(1);

    let after = h.ctx.content_rect().size();
    assert!(
        (after.x - before.x).abs() < 1.0,
        "the left edge must not resize from the wrong side: {before:?} -> {after:?}"
    );
    assert!(
        h.query_all_by_label_contains("left edge").next().is_some(),
        "the app should explain the missing edge"
    );
}

#[test]
fn a_resize_stops_at_the_minimum_size() {
    let mut h = open(scratch("min-size"));
    let before = h.ctx.content_rect().size();
    let start = egui::pos2(before.x - 2.0, before.y - 2.0);
    h.hover_at(start);
    h.run_steps(1);
    h.drag_at(start);
    h.run_steps(1);
    let to = start - vec2(900.0, 700.0);
    h.hover_at(to);
    h.run_steps(1);
    h.drop_at(to);
    h.run_steps(2);

    let after = h.ctx.content_rect().size();
    assert!(
        after.x >= MIN_WIDTH - 1.0 && after.y >= MIN_HEIGHT - 1.0,
        "a corner drag must not shrink past the minimum: {after:?}"
    );
    assert!(
        after.x < before.x,
        "the drag should still have shrunk the window: {before:?} -> {after:?}"
    );
}

fn files(h: &H<'_>, id: u64) -> Vec<String> {
    let mut lab = h.state().session.lab.clone();
    let list = lab.attachments_mut(id).expect("the record");
    list.iter().map(|a| a.name.clone()).collect()
}

#[test]
fn a_dropped_file_is_attached_to_the_open_record() {
    let path = scratch("drop");
    let src = path.with_file_name("gel.png");
    std::fs::write(&src, b"png").unwrap();
    let mut h = open(path);
    h.state_mut().session.lab = Lab::default();
    let lab = &mut h.state_mut().session.lab;
    let ids: [u64; 5] = std::array::from_fn(|_| lab.new_id());
    lab.notebook.push(crate::notebook::model::Note {
        id: ids[0],
        ..Default::default()
    });
    lab.plates.push(crate::plates::model::Plate {
        id: ids[1],
        ..Default::default()
    });
    lab.blots.push(crate::blots::model::Blot {
        id: ids[2],
        ..Default::default()
    });
    lab.cultures.push(crate::culture::model::Culture {
        id: ids[3],
        ..Default::default()
    });
    lab.stocks.push(crate::stocks::model::Stock {
        id: ids[4],
        ..Default::default()
    });
    let views = [
        View::Notebook,
        View::Plates,
        View::Blots,
        View::Culture,
        View::Stocks,
    ];
    for (view, id) in views.into_iter().zip(ids) {
        h.state_mut().state.view = view;
        h.run_steps(3);
        drop_file(&mut h, &src);
        assert_eq!(files(&h, id), ["gel.png"], "{view:?}");
    }
}

#[test]
fn a_drop_on_timers_changes_nothing_and_on_today_files_an_entry() {
    let path = scratch("drop-today");
    let src = path.with_file_name("gel.png");
    std::fs::write(&src, b"png").unwrap();
    let mut h = open(path);
    keys(&mut h, Key::Num8);
    drop_file(&mut h, &src);
    assert!(h.state().session.lab.is_empty());
    assert!(h.state().state.dropped.is_empty());

    keys(&mut h, Key::Num1);
    drop_file(&mut h, &src);
    let notes = &h.state().session.lab.notebook;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].title, "gel.png");
    assert_eq!(notes[0].attachments.len(), 1);
}
