//! Microscope and plate images: overlay, and counts of nuclei, colonies and
//! chamber cells.

mod analysis;
mod canvas;
mod channels;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{TextureHandle, Ui};
use severo_core::attachments;
use severo_core::counts::CellCount;
use severo_core::images::{
    Channel, DAB_POSITIVE, DetectSettings, ImageRecord, Mark, Purpose, Roi, Stain, guess_colour,
};
use severo_image::{colour, filter, load};

use crate::attach::{self, block_on};
use crate::format::short_date;
use crate::growth::export::{file_name, pixmap};
use crate::lab::{Id, Lab};
use crate::theme::{self, SP_MD, SP_SM};
use crate::ui_state::{UiState, View};
use crate::widgets::{self, Needle, RowAction};
use crate::{culture, notebook};
use analysis::{Pixels, Stats};
use canvas::{Camera, Show, Tool};

/// The longer side of the picture on screen.
const PREVIEW: usize = 2048;
const UNDO: usize = 100;

#[derive(Clone, Copy)]
enum Dialog {
    Delete(Id),
    Recount(Id),
}

/// The files a record shows: a change means loading again.
#[derive(Clone, PartialEq)]
struct Source {
    id: Id,
    files: Vec<(String, u16)>,
    fluorescence: bool,
}

impl Source {
    fn of(record: &ImageRecord) -> Self {
        Self {
            id: record.id,
            files: record
                .channels
                .iter()
                .map(|c| (c.file.file.clone(), c.page))
                .collect(),
            fluorescence: record.purpose == Purpose::Fluorescence,
        }
    }
}

#[derive(Default)]
struct Loaded {
    /// One per channel; `None` when its file cannot be read.
    full: Vec<Option<Pixels>>,
    /// Reduced by `factor`, for the screen.
    small: Vec<Option<Pixels>>,
    factor: usize,
    errors: Vec<String>,
}

/// What the intensities depend on: channels, regions and the two compared.
type StatsKey = (Vec<Channel>, Vec<Roi>, usize, Option<usize>);

/// The pixels of the selected record.
struct Open {
    source: Source,
    pixels: Arc<Loaded>,
    texture: Option<TextureHandle>,
    /// What the texture was drawn from.
    drawn: Option<(Vec<Channel>, Show, Stain)>,
    stats: Option<(StatsKey, Stats)>,
}

/// A count running on its thread, and what it was asked about.
struct Counting {
    asked: (Source, Vec<Channel>, Vec<Roi>, DetectSettings),
    rx: Receiver<Result<Vec<Mark>, String>>,
}

/// New channels, and why some files were refused.
type Imported = (Vec<Channel>, Vec<String>);

/// Never saved.
#[derive(Default)]
pub struct State {
    selected: Option<Id>,
    dialog: Option<Dialog>,
    open: Option<Open>,
    loading: Option<(Source, Receiver<Loaded>)>,
    importing: Option<(Id, Receiver<Imported>)>,
    /// The file dialog in flight, and the record the files are for.
    picking: Option<(Id, Receiver<Vec<PathBuf>>)>,
    counting: Option<Counting>,
    exporting: Option<Receiver<Result<Option<String>, String>>>,
    errors: Vec<String>,
    camera: Camera,
    tool: Tool,
    show: Show,
    undo: Vec<Vec<Mark>>,
}

impl State {
    pub fn modal_open(&self) -> bool {
        self.dialog.is_some() || self.picking.is_some() || self.exporting.is_some()
    }

    /// Work on a thread that will change what is shown.
    pub fn busy(&self) -> bool {
        self.loading.is_some() || self.importing.is_some() || self.counting.is_some()
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.dialog = None;
        self.forget();
    }

    /// Frees the planes and drafts of the record that was shown.
    fn forget(&mut self) {
        self.open = None;
        self.loading = None;
        self.counting = None;
        self.errors.clear();
        self.camera = Camera::default();
        self.tool = Tool::default();
        self.show = Show::default();
        self.undo.clear();
    }

    fn select(&mut self, id: Id) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.forget();
        }
    }
}

pub fn open(st: &mut UiState, id: Id) {
    st.view = View::Images;
    st.images.select(id);
}

fn create(lab: &mut Lab, st: &mut UiState, dirty: &mut bool) -> Id {
    let id = lab.new_id();
    lab.images.push(ImageRecord {
        id,
        ..ImageRecord::default()
    });
    open(st, id);
    st.created(id);
    *dirty = true;
    id
}

/// The value of a finished thread; `None` while it runs.
fn finished<T>(rx: &Receiver<T>) -> Option<Option<T>> {
    match rx.try_recv() {
        Ok(value) => Some(Some(value)),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(None),
    }
}

fn spawn<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// The plane or planes that channel `page` of a file holds. Fluorescence takes
/// a colour file as one channel: microscopes export pseudo-coloured ones.
fn pixels_of(file: &load::Loaded, fluorescence: bool, page: u16) -> Option<Pixels> {
    if !file.rgb {
        return file
            .planes
            .get(usize::from(page))
            .cloned()
            .map(Pixels::Grey);
    }
    let [r, g, b] = file.planes.as_slice() else {
        return None;
    };
    (page == 0).then(|| {
        if fluorescence {
            Pixels::Grey(colour::brightest(r, g, b))
        } else {
            Pixels::Rgb([r.clone(), g.clone(), b.clone()])
        }
    })
}

/// Reads the files of the record and reduces them for the screen.
fn read(store: &Path, source: &Source, channels: &[Channel]) -> Loaded {
    let mut out = Loaded::default();
    let mut file: Option<(&str, Result<load::Loaded, String>)> = None;
    for channel in channels {
        let name = channel.file.file.as_str();
        if file.as_ref().is_none_or(|(n, _)| *n != name) {
            let read = attachments::path(store, &channel.file)
                .ok_or_else(|| "Not a file name".to_owned())
                .and_then(|path| load::load(&path));
            if let Err(e) = &read {
                out.errors.push(format!("{}: {e}", channel.file.name));
            }
            file = Some((name, read));
        }
        out.full.push(
            file.as_ref()
                .and_then(|(_, f)| f.as_ref().ok())
                .and_then(|f| pixels_of(f, source.fluorescence, channel.page)),
        );
    }
    let longest = out
        .full
        .iter()
        .flatten()
        .map(|p| p.size().0.max(p.size().1))
        .max()
        .unwrap_or(0);
    out.factor = longest.div_ceil(PREVIEW).max(1);
    out.small = out
        .full
        .iter()
        .map(|p| {
            Some(
                p.as_ref()?
                    .map(|plane| filter::downscale(plane, out.factor)),
            )
        })
        .collect();
    out
}

/// Copies the files into `store` and describes their channels.
fn import(store: &Path, files: &[PathBuf], fluorescence: bool, existing: &[Channel]) -> Imported {
    let mut channels = Vec::new();
    let mut errors = Vec::new();
    let mut used: Vec<[u8; 3]> = existing.iter().map(|c| c.colour).collect();
    let mut size = existing.first().and_then(|c| {
        let file = load::load(&attachments::path(store, &c.file)?).ok()?;
        file.planes.first().map(|p| (p.w, p.h))
    });
    for path in files {
        let shown = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let file = match load::load(path) {
            Ok(file) => file,
            Err(e) => {
                errors.push(format!("{shown}: {e}"));
                continue;
            }
        };
        let Some((w, h)) = file.planes.first().map(|p| (p.w, p.h)) else {
            continue;
        };
        let (rw, rh) = *size.get_or_insert((w, h));
        if (w, h) != (rw, rh) {
            errors.push(format!(
                "{shown} is {w} × {h} pixels, but this record is {rw} × {rh}"
            ));
            continue;
        }
        let attachment = match attachments::import(store, path) {
            Ok(a) => a,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        let pages = if file.rgb { 1 } else { file.planes.len() };
        let stem = path
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        for page in 0..pages {
            let page = page as u16;
            let Some(pixels) = pixels_of(&file, fluorescence, page) else {
                continue;
            };
            let name = if pages > 1 {
                format!("{stem} {}", page + 1)
            } else {
                stem.clone()
            };
            let colour = guess_colour(&name, &used);
            used.push(colour);
            let (lo, hi) = channels::levels(&pixels);
            channels.push(Channel {
                file: attachment.clone(),
                page,
                name,
                colour,
                lo,
                hi,
                ..Channel::default()
            });
        }
    }
    (channels, errors)
}

/// Takes `files` as channels of the selected record, or of a new one.
fn add_files(
    ctx: &egui::Context,
    lab: &mut Lab,
    st: &mut UiState,
    dirty: &mut bool,
    files: Vec<PathBuf>,
) {
    let Some(store) = st.store.clone() else {
        st.notify("Attachments are off in the example lab.");
        return;
    };
    if st.images.importing.is_some() {
        st.notify("Wait for the last files to open");
        return;
    }
    let selected = st
        .images
        .selected
        .filter(|id| lab.images.iter().any(|i| i.id == *id));
    let id = selected.unwrap_or_else(|| create(lab, st, dirty));
    let Some(record) = lab.images.iter_mut().find(|i| i.id == id) else {
        return;
    };
    if record.name.is_empty()
        && let Some(stem) = files.first().and_then(|f| f.file_stem())
    {
        record.name = stem.to_string_lossy().into_owned();
        st.focus_title = None;
    }
    let fluorescence = record.purpose == Purpose::Fluorescence;
    let existing = record.channels.clone();
    st.images.errors.clear();
    let rx = spawn(ctx, move || import(&store, &files, fluorescence, &existing));
    st.images.importing = Some((id, rx));
}

/// Takes what the threads have finished.
fn collect(ctx: &egui::Context, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    if let Some((id, rx)) = &st.images.picking
        && let Some(files) = finished(rx)
    {
        let id = *id;
        st.images.picking = None;
        if let Some(files) = files.filter(|f| !f.is_empty()) {
            st.images.select(id);
            add_files(ctx, lab, st, dirty, files);
        }
    }
    let images = &mut st.images;
    if let Some((id, rx)) = &images.importing
        && let Some(result) = finished(rx)
    {
        let id = *id;
        images.importing = None;
        let (channels, errors) = result.unwrap_or_default();
        if let Some(record) = lab.images.iter_mut().find(|i| i.id == id)
            && !channels.is_empty()
        {
            record.channels.extend(channels);
            *dirty = true;
        }
        if images.selected == Some(id) {
            images.errors = errors;
        }
    }
    if let Some((source, rx)) = &images.loading
        && let Some(loaded) = finished(rx)
    {
        let source = source.clone();
        images.loading = None;
        images.open = Some(Open {
            source,
            pixels: Arc::new(loaded.unwrap_or_default()),
            texture: None,
            drawn: None,
            stats: None,
        });
    }
    if let Some(counting) = &images.counting
        && let Some(result) = finished(&counting.rx)
    {
        let asked = counting.asked.clone();
        images.counting = None;
        let record = lab.images.iter_mut().find(|i| {
            // Stale if anything it was computed from has changed since.
            (Source::of(i), i.channels.clone(), i.rois.clone(), i.detect) == asked
        });
        match (record, result) {
            (Some(record), Some(Ok(marks))) => {
                images
                    .undo
                    .push(std::mem::replace(&mut record.marks, marks));
                *dirty = true;
            }
            (Some(_), Some(Err(e))) => st.notify(e),
            _ => {}
        }
    }
    if let Some(rx) = &st.images.exporting
        && let Some(outcome) = finished(rx)
    {
        st.images.exporting = None;
        match outcome.unwrap_or_else(|| Err("The export stopped.".to_owned())) {
            Ok(Some(message)) | Err(message) => st.notify(message),
            Ok(None) => {}
        }
    }
}

pub fn show(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    widgets::ensure_selected(
        &mut st.images.selected,
        |id| lab.images.iter().any(|i| i.id == id),
        || {
            lab.images
                .iter()
                .max_by_key(|i| (i.date, i.id))
                .map(|i| i.id)
        },
    );
    let dropped = std::mem::take(&mut st.dropped);
    if !dropped.is_empty() {
        add_files(ui.ctx(), lab, st, dirty, dropped);
    }
    collect(ui.ctx(), lab, st, dirty);
    if st
        .images
        .open
        .as_ref()
        .is_some_and(|o| Some(o.source.id) != st.images.selected)
    {
        st.images.forget();
    }
    list(ui, lab, st, dirty);

    let Some(index) = st
        .images
        .selected
        .and_then(|id| lab.images.iter().position(|i| i.id == id))
    else {
        widgets::detail(ui, |ui| {
            if widgets::empty_state(
                ui,
                "No image selected",
                "Drop microscope or plate images here to overlay and count them.",
                "New image",
            ) {
                create(lab, st, dirty);
            }
        });
        return;
    };
    detail(ui, lab, index, st, dirty);
    dialogs(ui, lab, st, dirty);
}

fn list(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let mut new_clicked = false;
    widgets::list_panel(ui, "image-list").show(ui, |ui| {
        new_clicked = widgets::list_header(ui, "Images", false);
        widgets::search(ui, &mut st.search, "Search images");
        ui.add_space(SP_SM);
        let needle = Needle::new(&st.search);
        let mut records: Vec<&ImageRecord> = lab
            .images
            .iter()
            .filter(|i| needle.matches(&[&i.name, &i.notes]))
            .collect();
        records.sort_by_key(|i| std::cmp::Reverse((i.date, i.id)));
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if records.is_empty() {
                    widgets::caption(
                        ui,
                        if lab.images.is_empty() {
                            "No images yet."
                        } else {
                            "No image matches this search."
                        },
                    );
                    return;
                }
                for record in records {
                    let response = widgets::list_item(
                        ui,
                        ("image", record.id),
                        record.display_name(),
                        &format!("{} · {}", short_date(record.date), record.purpose.label()),
                        None,
                        st.images.selected == Some(record.id),
                    );
                    let mut action = response.clicked().then_some(RowAction::Open);
                    response.context_menu(|ui| {
                        ui.set_min_width(180.0);
                        action = widgets::record_menu(
                            ui,
                            "Open image",
                            "Copy name",
                            record.display_name(),
                            "Remove image",
                        )
                        .or(action);
                    });
                    match action {
                        Some(RowAction::Open) => st.images.select(record.id),
                        Some(RowAction::Delete) => {
                            st.images.dialog = Some(Dialog::Delete(record.id));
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

/// Starts loading when the record's files are not the ones in memory.
fn load_if_needed(ctx: &egui::Context, record: &ImageRecord, st: &mut UiState) {
    let Some(store) = st.store.clone() else {
        return;
    };
    let images = &mut st.images;
    let source = Source::of(record);
    let have = images.open.as_ref().is_some_and(|o| o.source == source)
        || images.loading.as_ref().is_some_and(|(s, _)| *s == source);
    if have {
        return;
    }
    images.open = None;
    images.loading = None;
    if record.channels.is_empty() {
        return;
    }
    let channels = record.channels.clone();
    let wanted = source.clone();
    let rx = spawn(ctx, move || read(&store, &wanted, &channels));
    images.loading = Some((source, rx));
}

fn detail(ui: &mut Ui, lab: &mut Lab, index: usize, st: &mut UiState, dirty: &mut bool) {
    load_if_needed(ui.ctx(), &lab.images[index], st);
    let before = lab.images[index].clone();
    side(ui, lab, index, st, dirty);
    let Some(record) = lab.images.get_mut(index) else {
        return;
    };
    let attach = egui::Frame::NONE
        .inner_margin(egui::Margin::same(SP_MD as i8))
        .show(ui, |ui| centre(ui, record, st))
        .inner;
    record.sanitize();
    *dirty |= *record != before;
    if attach {
        attach_picture(lab, index, st, dirty);
    }
}

// shortcut: encoded on the UI thread; move it to one if large fields make it stutter.
fn attach_picture(lab: &mut Lab, index: usize, st: &mut UiState, dirty: &mut bool) {
    let record = &lab.images[index];
    let (Some(store), Some(note), Some(open)) = (st.store.clone(), record.note_id, &st.images.open)
    else {
        return;
    };
    let name = file_name(record.display_name(), "png");
    let made = picture(record, &open.pixels)
        .and_then(|bytes| attach::attach_made(lab, note, &store, &name, &bytes));
    match made {
        Ok(()) => {
            *dirty = true;
            st.notify("Picture attached to the entry");
        }
        Err(e) => st.notify(e),
    }
}

/// The channel and analysis panels.
fn side(ui: &mut Ui, lab: &mut Lab, index: usize, st: &mut UiState, dirty: &mut bool) {
    let narrow = ui.ctx().content_rect().width() < theme::COMPACT_BELOW;
    let frame = widgets::list_frame(ui);
    let mut save_count = false;
    egui::Panel::right("image-side")
        .resizable(false)
        .exact_size(if narrow { 240.0 } else { 290.0 })
        .frame(frame)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let notes: Vec<(Option<Id>, String)> = std::iter::once((None, "None".into()))
                        .chain(
                            lab.notes_newest_first()
                                .into_iter()
                                .map(|n| (Some(n.id), n.display_title().to_owned())),
                        )
                        .collect();
                    let record = &mut lab.images[index];
                    let images = &mut st.images;
                    let loaded = images.open.as_ref().map(|o| o.pixels.clone());
                    let full = loaded.as_deref().map_or(&[][..], |l| &l.full);
                    channels::panel(ui, record, full, &mut images.show);

                    let key = (
                        record.channels.clone(),
                        record.rois.clone(),
                        record.detect.channel,
                        record.detect.positive_channel,
                    );
                    let fallback = Stats::default();
                    let stats = match &mut images.open {
                        Some(o) if record.purpose == Purpose::Fluorescence => {
                            if o.stats.as_ref().is_none_or(|(k, _)| *k != key) {
                                o.stats = Some((key, analysis::stats(record, full)));
                            }
                            o.stats.as_ref().map_or(&fallback, |(_, s)| s)
                        }
                        _ => &fallback,
                    };
                    let counting = images.counting.is_some();
                    let asked = analysis::panel(ui, record, full, stats, counting);
                    if asked.measure {
                        images.tool = Tool::Measure;
                    }
                    save_count = asked.save_count;
                    if asked.count {
                        if record.marks.iter().any(|m| m.manual) {
                            images.dialog = Some(Dialog::Recount(record.id));
                        } else {
                            start_count(ui.ctx(), record, images);
                        }
                    }

                    widgets::section(ui, "Scale and notes");
                    let mut um = record.um_per_px.unwrap_or(0.0);
                    if crate::calculators::parts::number(
                        ui,
                        "Micrometres per pixel (0: unknown)",
                        &mut um,
                        0.001,
                        "",
                    ) {
                        record.um_per_px = (um > 0.0).then_some(um);
                    }
                    if record.um_per_px.is_some() {
                        crate::calculators::parts::number(
                            ui,
                            "Scale bar on exports (0: none)",
                            &mut record.scale_bar_um,
                            1.0,
                            " µm",
                        );
                    }
                    let options: Vec<(Option<Id>, &str)> =
                        notes.iter().map(|(id, n)| (*id, n.as_str())).collect();
                    widgets::combo(
                        ui,
                        "Notebook entry",
                        ("image-note", record.id),
                        &mut record.note_id,
                        &options,
                    );
                    if let Some(note) = record.note_id
                        && ui.link("Open entry").clicked()
                    {
                        notebook::open_unfiltered(st, note);
                    }
                    widgets::multiline(ui, "Image notes", &mut record.notes, 3);
                });
        });
    if save_count {
        save_as_count(lab, index, st, dirty);
    }
}

fn save_as_count(lab: &mut Lab, index: usize, st: &mut UiState, dirty: &mut bool) {
    let id = lab.new_id();
    let record = &lab.images[index];
    lab.counts.push(CellCount {
        id,
        sample: record.display_name().to_owned(),
        squares: analysis::squares(record),
        image_id: Some(record.id),
        ..CellCount::default()
    });
    culture::open_count(st, id);
    st.search.clear();
    *dirty = true;
}

fn start_count(ctx: &egui::Context, record: &ImageRecord, images: &mut State) {
    let Some(open) = &images.open else { return };
    let pixels = open.pixels.clone();
    let asked = (
        open.source.clone(),
        record.channels.clone(),
        record.rois.clone(),
        record.detect,
    );
    let record = record.clone();
    let rx = spawn(ctx, move || analysis::count(&record, &pixels.full));
    images.counting = Some(Counting { asked, rx });
}

/// Header, purpose, tools and the canvas. True when the picture is to be
/// attached to the record's notebook entry.
fn centre(ui: &mut Ui, record: &mut ImageRecord, st: &mut UiState) -> bool {
    let id = record.id;
    let focus = st.take_focus(id);
    let ready = st.images.open.is_some();
    let attachable = ready && record.note_id.is_some();
    let can_add = st.store.is_some() && st.images.importing.is_none();
    let (mut delete, mut add, mut attach, mut png, mut csv) = (false, false, false, false, false);
    widgets::record_header(ui, &mut record.name, "Image", focus, |ui| {
        delete = widgets::more_menu(ui, "Delete image");
    });
    // Under the title, where they can wrap: the canvas column gets narrow.
    ui.horizontal_wrapped(|ui| {
        add = ui
            .add_enabled(can_add, widgets::primary(ui, "Add images…"))
            .clicked();
        attach = ui
            .add_enabled(attachable, egui::Button::new("Attach to entry"))
            .on_disabled_hover_text("Choose a notebook entry in the side panel")
            .clicked();
        ui.add_enabled_ui(ready, |ui| {
            ui.menu_button("Export", |ui| {
                ui.set_min_width(160.0);
                png = ui.button("Composite PNG").clicked();
                csv = ui.button("Marks CSV").clicked();
                if png || csv {
                    ui.close();
                }
            });
        });
    });
    ui.add_space(SP_SM);
    if delete {
        st.images.dialog = Some(Dialog::Delete(id));
    }
    if add {
        let rx = spawn(ui.ctx(), || {
            let files = block_on(rfd::AsyncFileDialog::new().pick_files()).unwrap_or_default();
            files.iter().map(|f| f.path().to_path_buf()).collect()
        });
        st.images.picking = Some((id, rx));
    }
    if (png || csv)
        && let Some(open) = &st.images.open
    {
        st.images.exporting = Some(export(ui.ctx(), record, open.pixels.clone(), png));
    }
    if widgets::tabs(
        ui,
        &mut record.purpose,
        &Purpose::ALL.map(|p| (p, p.label())),
    ) {
        record.detect.positive_channel = None;
        record.detect.positive_above = DAB_POSITIVE;
        st.images.show = Show::All;
    }
    if st.store.is_none() {
        widgets::caption(ui, "Attachments are off in the example lab.");
    }
    for error in &st.images.errors {
        widgets::small(ui, error.clone(), theme::palette(ui).bad);
    }
    if st.images.importing.is_some() || st.images.loading.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            widgets::caption(ui, "Opening…");
        });
    }

    let images = &mut st.images;
    let Some(open) = &mut images.open else {
        if record.channels.is_empty() {
            widgets::caption(ui, "Drop TIFF, PNG or JPEG files here, one per channel.");
        }
        return false;
    };
    for error in &open.pixels.errors {
        widgets::small(ui, error.clone(), theme::palette(ui).bad);
    }
    let Some((w, h)) = open.pixels.full.iter().flatten().next().map(Pixels::size) else {
        return false;
    };
    // A colony count starts with a plate to drag into place.
    if record.purpose == Purpose::Colonies && record.rois.iter().all(|r| r.background) {
        let d = 0.92 * w.min(h) as f32;
        record.rois.push(Roi {
            ellipse: true,
            x: (w as f32 - d) / 2.0,
            y: (h as f32 - d) / 2.0,
            w: d,
            h: d,
            background: false,
        });
    }

    ui.horizontal_wrapped(|ui| {
        for (tool, label) in [
            (Tool::Pan, "Pan"),
            (Tool::Mark, "Mark"),
            (Tool::Rectangle, "Rectangle"),
            (Tool::Ellipse, "Ellipse"),
        ] {
            ui.selectable_value(&mut images.tool, tool, label);
        }
        if ui.button("Fit").clicked() {
            images.camera.zoom = 0.0;
        }
    });
    widgets::caption(
        ui,
        match images.tool {
            Tool::Pan => "Drag to move, wheel to zoom.",
            Tool::Mark => "Click adds or removes a mark, right-click changes its class.",
            Tool::Rectangle | Tool::Ellipse => "Drag to draw a region.",
            Tool::Measure => "Drag across one object.",
        },
    );

    let factor = open.pixels.factor;
    let (sw, sh) = (w.div_ceil(factor), h.div_ceil(factor));
    let key = (record.channels.clone(), images.show, record.detect.stain);
    if open.drawn.as_ref() != Some(&key) {
        let rgba = canvas::render(record, &open.pixels.small, images.show, factor, sw, sh);
        let image = egui::ColorImage::from_rgba_unmultiplied([sw, sh], &rgba);
        match &mut open.texture {
            Some(t) => t.set(image, egui::TextureOptions::LINEAR),
            None => {
                open.texture = Some(ui.ctx().load_texture(
                    "image-composite",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        open.drawn = Some(key);
    }
    let Some(texture) = &open.texture else {
        return false;
    };

    // Not while a text field has the keyboard: it undoes its own typing.
    if st.dialog.is_none()
        && ui.memory(|m| m.focused().is_none())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z))
        && let Some(marks) = images.undo.pop()
    {
        record.marks = marks;
    }
    let edited = canvas::show(
        ui,
        record,
        texture.id(),
        egui::vec2(w as f32, h as f32),
        egui::vec2((sw * factor) as f32, (sh * factor) as f32),
        &mut images.camera,
        &mut images.tool,
    );
    if let Some(marks) = edited.marks_were {
        images.undo.push(marks);
        if images.undo.len() > UNDO {
            images.undo.remove(0);
        }
    }
    attach
}

/// The composite at full size with its scale bar, as a PNG.
fn picture(record: &ImageRecord, loaded: &Loaded) -> Result<Vec<u8>, String> {
    let (w, h) = loaded
        .full
        .iter()
        .flatten()
        .next()
        .map(Pixels::size)
        .ok_or("There is no image to save.")?;
    let mut rgba = canvas::render(record, &loaded.full, Show::All, 1, w, h);
    let bar = record
        .um_per_px
        .filter(|_| record.scale_bar_um > 0.0)
        .map(|um| (record.scale_bar_um / um) as f32);
    if let Some(length) = bar {
        let (width, height) = (w as f32, h as f32);
        let thick = (height / 150.0).max(3.0);
        let text = (height / 30.0).max(12.0);
        let margin = 2.0 * thick;
        let (x, y) = (width - margin - length, height - margin - thick);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect x="{x}" y="{y}" width="{length}" height="{thick}" fill="#fff" stroke="#000" stroke-width="1"/><text x="{tx}" y="{ty}" text-anchor="middle" font-family="Inter" font-size="{text}" fill="#fff" stroke="#000" stroke-width="{halo}" paint-order="stroke">{um} µm</text></svg>"##,
            tx = x + length / 2.0,
            ty = y - thick,
            halo = text / 8.0,
            um = record.scale_bar_um,
        );
        let over = pixmap(&svg, 1.0)?;
        // Premultiplied on top of opaque pixels.
        for (under, over) in rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(over.data().as_chunks::<4>().0)
        {
            let keep = 255 - u16::from(over[3]);
            for c in 0..3 {
                under[c] = over[c] + (u16::from(under[c]) * keep / 255) as u8;
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(w as u32, h as u32, rgba)
        .ok_or("There is no image to save.")?
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("Could not encode the picture: {e}"))?;
    Ok(out.into_inner())
}

/// The marks with the mean of every channel under each.
fn marks_csv(record: &ImageRecord, loaded: &Loaded) -> String {
    let planes: Vec<_> = (0..record.channels.len())
        .filter_map(|i| {
            let plane = analysis::aligned(record, &loaded.full, i)?.grey();
            Some((record.channels[i].name.replace('"', "\"\""), plane))
        })
        .collect();
    let mut out = "x,y,radius,class,manual".to_owned();
    for (name, _) in &planes {
        out.push_str(&format!(",\"{name} mean\""));
    }
    out.push('\n');
    for m in &record.marks {
        out.push_str(&format!(
            "{:.1},{:.1},{:.1},{},{}",
            m.x,
            m.y,
            m.r,
            m.class,
            u8::from(m.manual)
        ));
        for (_, plane) in &planes {
            let mean = severo_image::measure::disc_mean(plane, m.x, m.y, m.r);
            out.push_str(&mean.map_or_else(|| ",".to_owned(), |v| format!(",{v:.2}")));
        }
        out.push('\n');
    }
    out
}

/// Asks where to save and writes there, off the UI thread.
fn export(
    ctx: &egui::Context,
    record: &ImageRecord,
    loaded: Arc<Loaded>,
    png: bool,
) -> Receiver<Result<Option<String>, String>> {
    let record = record.clone();
    let extension = if png { "png" } else { "csv" };
    spawn(ctx, move || {
        let dialog = rfd::AsyncFileDialog::new()
            .set_file_name(file_name(record.display_name(), extension))
            .add_filter(extension, &[extension]);
        block_on(dialog.save_file()).map_or(Ok(None), |file| {
            let bytes = if png {
                picture(&record, &loaded)?
            } else {
                marks_csv(&record, &loaded).into_bytes()
            };
            std::fs::write(file.path(), bytes)
                .map(|()| Some(format!("Saved {}", file.file_name())))
                .map_err(|e| format!("Could not write {}: {e}", file.file_name()))
        })
    })
}

fn dialogs(ui: &mut Ui, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    match st.images.dialog {
        Some(Dialog::Delete(id)) => {
            if let Some(confirmed) = widgets::confirm(
                ui.ctx(),
                "delete-image",
                "Delete this image record?",
                "The marks and regions will be removed. The image files stay in the attachments folder.",
                "Delete image",
            ) {
                if confirmed {
                    lab.delete_image(id);
                    st.images.clear_selection();
                    *dirty = true;
                }
                st.images.dialog = None;
            }
        }
        Some(Dialog::Recount(id)) => {
            if let Some(confirmed) = widgets::confirm(
                ui.ctx(),
                "recount-image",
                "Replace your marks?",
                "Counting again replaces every mark, including those you added or changed. Undo brings them back until you leave this image.",
                "Count again",
            ) {
                if confirmed && let Some(record) = lab.images.iter().find(|i| i.id == id) {
                    start_count(ui.ctx(), record, &mut st.images);
                }
                st.images.dialog = None;
            }
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use egui_kittest::kittest::Queryable;
    use severo_core::images::cfu_per_ml;

    use super::*;
    use crate::test_window::{Dropped, H, click, drop_file, open as open_window, scratch};

    /// Runs frames until the threads are done and `done` holds.
    #[track_caller]
    fn wait(h: &mut H<'_>, done: impl Fn(&H<'_>) -> bool) {
        let start = Instant::now();
        loop {
            h.run_steps(2);
            if !h.state().state.images.busy() && done(h) {
                // One more, so that what arrived is drawn.
                h.run_steps(3);
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A grey PNG with bright discs of radius 15.
    fn discs(path: &Path, w: u32, h: u32, centres: &[(u32, u32)]) {
        image::GrayImage::from_fn(w, h, |x, y| {
            let inside = centres
                .iter()
                .any(|&(cx, cy)| x.abs_diff(cx).pow(2) + y.abs_diff(cy).pow(2) <= 225);
            image::Luma([if inside { 200 } else { 0 }])
        })
        .save(path)
        .unwrap();
    }

    fn record<'a>(h: &'a H<'_>) -> &'a ImageRecord {
        &h.state().session.lab.images[0]
    }

    /// Where an image pixel is on screen.
    fn on_screen(h: &H<'_>, x: f32, y: f32) -> egui::Pos2 {
        let rect = h.get_by_label("Image canvas").rect();
        let camera = &h.state().state.images.camera;
        rect.center() + (egui::pos2(x, y) - camera.centre) * camera.zoom
    }

    fn press(h: &mut H<'_>, at: egui::Pos2) {
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(2);
    }

    #[test]
    fn two_dropped_channels_overlay_and_a_count_can_be_corrected() {
        let path = scratch("images");
        let dapi = path.with_file_name("cells_dapi.png");
        let gfp = path.with_file_name("cells_gfp.png");
        let small = path.with_file_name("small.png");
        let places = [(40, 40), (100, 40), (160, 40), (40, 110), (100, 110)];
        discs(&dapi, 220, 160, &places);
        discs(&gfp, 220, 160, &places[..2]);
        discs(&small, 100, 100, &places[..1]);
        let mut h = open_window(path);
        h.state_mut().state.view = View::Images;
        h.run_steps(3);
        for file in [&dapi, &gfp] {
            h.input_mut()
                .dropped_files
                .push(std::sync::Arc::new(Dropped(file.clone())));
        }
        wait(&mut h, |h| h.state().state.images.open.is_some());
        assert_eq!(h.state().session.lab.images.len(), 1);
        let names: Vec<&str> = record(&h)
            .channels
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, ["cells_dapi", "cells_gfp"]);

        let open = h.state().state.images.open.as_ref().unwrap();
        let rgba = canvas::render(record(&h), &open.pixels.full, Show::All, 1, 220, 160);
        let at = |x: usize, y: usize| rgba[(y * 220 + x) * 4..][..3].to_vec();
        assert_eq!(at(40, 40), [0, 255, 255]);
        assert_eq!(at(160, 40), [0, 0, 255]);
        assert_eq!(at(0, 0), [0, 0, 0]);

        drop_file(&mut h, &small);
        wait(&mut h, |_| true);
        assert_eq!(record(&h).channels.len(), 2);
        let errors = &h.state().state.images.errors;
        assert!(
            errors[0].contains("100 × 100") && errors[0].contains("220 × 160"),
            "{errors:?}"
        );

        h.state_mut().session.lab.images[0].detect.positive_channel = Some(1);
        h.state_mut().session.lab.images[0].detect.positive_above = 100.0;
        h.run_steps(3);
        click(&mut h, "Count", 0);
        wait(&mut h, |h| !record(h).marks.is_empty());
        assert_eq!(record(&h).marks.len(), 5);
        assert_eq!(record(&h).marks.iter().filter(|m| m.class == 1).count(), 2);

        click(&mut h, "Mark", 0);
        let empty = on_screen(&h, 190.0, 130.0);
        press(&mut h, empty);
        assert_eq!(record(&h).marks.len(), 6);
        let counted = on_screen(&h, 160.0, 40.0);
        press(&mut h, counted);
        assert_eq!(record(&h).marks.len(), 5);
        crate::test_window::keys(&mut h, egui::Key::Z);
        assert_eq!(record(&h).marks.len(), 6);

        // Manual marks are not replaced without asking.
        click(&mut h, "Count", 0);
        click(&mut h, "Count again", 0);
        wait(&mut h, |h| record(h).marks.len() == 5);
    }

    #[test]
    fn rectangles_become_the_squares_of_a_cell_count() {
        let mut h = open_window(scratch("images-chamber"));
        let square = |x| Roi {
            x,
            w: 100.0,
            h: 100.0,
            ..Roi::default()
        };
        let mark = |x, class| Mark {
            x,
            y: 50.0,
            r: 10.0,
            class,
            manual: false,
        };
        let lab = &mut h.state_mut().session.lab;
        let id = lab.new_id();
        lab.images.push(ImageRecord {
            id,
            purpose: Purpose::Hemocytometer,
            rois: vec![square(0.0), square(100.0)],
            marks: vec![mark(10.0, 0), mark(40.0, 0), mark(70.0, 1), mark(150.0, 0)],
            ..ImageRecord::default()
        });
        h.state_mut().state.view = View::Images;
        h.run_steps(3);
        click(&mut h, "Save as cell count", 0);
        let lab = &h.state().session.lab;
        let count = &lab.counts[0];
        let squares: Vec<(u32, u32)> = count.squares.iter().map(|s| (s.live, s.dead)).collect();
        assert_eq!(squares, [(2, 1), (1, 0)]);
        assert_eq!(count.image_id, Some(id));
        assert_eq!(h.state().state.view, View::Culture);
        h.state_mut().session.lab.delete_image(id);
        assert_eq!(h.state().session.lab.counts[0].image_id, None);
    }

    #[test]
    fn a_picture_with_a_scale_bar_is_attached_and_marks_are_listed() {
        let path = scratch("images-export");
        let source = path.with_file_name("plate.png");
        discs(&source, 300, 200, &[(100, 100)]);
        let mut h = open_window(path);
        h.state_mut().state.view = View::Images;
        h.run_steps(3);
        drop_file(&mut h, &source);
        wait(&mut h, |h| h.state().state.images.open.is_some());
        let lab = &mut h.state_mut().session.lab;
        let note = lab.new_id();
        lab.notebook.push(crate::notebook::model::Note {
            id: note,
            ..Default::default()
        });
        let image = &mut lab.images[0];
        image.note_id = Some(note);
        image.um_per_px = Some(0.5);
        image.marks.push(Mark {
            x: 100.0,
            y: 100.0,
            r: 10.0,
            class: 1,
            manual: true,
        });
        h.run_steps(3);
        click(&mut h, "Attach to entry", 0);
        assert_eq!(h.state().session.lab.notebook[0].attachments.len(), 1);

        let open = h.state().state.images.open.as_ref().unwrap();
        let png = picture(record(&h), &open.pixels).unwrap();
        let picture = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(picture.dimensions(), (300, 200));
        // 100 px of white bar in the bottom right corner.
        assert_eq!(picture.get_pixel(240, 192).0, [255, 255, 255, 255]);
        assert_eq!(picture.get_pixel(150, 192).0, [0, 0, 0, 255]);
        assert_eq!(
            marks_csv(record(&h), &open.pixels),
            "x,y,radius,class,manual,\"plate mean\"\n100.0,100.0,10.0,1,1,200.00\n"
        );
        assert!((cfu_per_ml(150, 0.1, 1e-6).unwrap() / 1.5e9 - 1.0).abs() < 1e-12);
    }
}
