//! Salas, the sequence editor: importing its sessions, the inbox it writes to,
//! a stock's "Sequence" section and launching the program.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use egui::{RichText, Ui};
use severo_core::salas::{self, NewDoc, SalasDoc, SalasLink};
use severo_core::{attachments, format::or_unnamed};

use crate::attach;
use crate::lab::{Id, Lab};
use crate::notebook::model::Attachment;
use crate::stocks::model::{Stock, StockKind};
use crate::theme::{self, SP_SM, T_LABEL};
use crate::ui_state::{UiState, View};
use crate::widgets;

const HINT: &str = "If Salas opens empty, update it or drag the file onto its window.";

#[derive(Clone, Copy, PartialEq)]
enum Action {
    New,
    Update,
    Skip,
}

struct Choice {
    action: Action,
    kind: StockKind,
    primers: bool,
}

struct Import {
    path: PathBuf,
    docs: Vec<SalasDoc>,
    choices: Vec<Choice>,
}

struct Create {
    stock: Id,
    sequence: String,
    circular: bool,
    primers: String,
    error: Option<String>,
}

enum Picking {
    Import,
    Program,
}

type Cached = (PathBuf, Option<SystemTime>, Result<Vec<SalasDoc>, String>);

/// Never saved.
#[derive(Default)]
pub struct State {
    /// Sessions waiting for the import dialog.
    queue: VecDeque<PathBuf>,
    /// Where Salas leaves sessions for us; `None` when the lab takes none.
    pub inbox: Option<PathBuf>,
    /// Look into the inbox at the next chance.
    pub scan: bool,
    import: Option<Import>,
    create: Option<Create>,
    /// A file to open in Salas.
    pub launch: Option<PathBuf>,
    /// The file that waits for the program to be found.
    missing: Option<PathBuf>,
    picking: Option<(Picking, Receiver<Vec<PathBuf>>)>,
    cache: Option<Cached>,
}

impl State {
    pub fn modal_open(&self) -> bool {
        self.import.is_some()
            || self.create.is_some()
            || self.missing.is_some()
            || self.picking.is_some()
    }

    pub fn clear_selection(&mut self) {
        self.import = None;
        self.create = None;
        self.queue.clear();
    }

    pub fn queue(&mut self, path: PathBuf) {
        if !self.queue.contains(&path) {
            self.queue.push_back(path);
        }
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

pub fn is_session(path: &Path) -> bool {
    extension(path) == "grsx"
}

/// Whether Salas can open this attachment.
pub fn opens(path: &Path) -> bool {
    ["gb", "gbk", "fa", "fasta", "dna", "grsx"].contains(&extension(path).as_str())
}

/// Asks for a session to import.
pub fn pick_import(ctx: &egui::Context, st: &mut UiState) {
    st.salas.picking = Some((Picking::Import, attach::pick(ctx)));
}

pub fn pick_program(ctx: &egui::Context, st: &mut UiState) {
    st.salas.picking = Some((Picking::Program, attach::pick(ctx)));
}

fn stored(store: Option<&Path>, file: &str) -> Option<PathBuf> {
    let attachment = Attachment {
        file: file.to_owned(),
        name: String::new(),
    };
    attachments::path(store?, &attachment)
}

/// The Salas program: the one chosen in Settings, or where it is usually found.
fn program(chosen: &str) -> Option<PathBuf> {
    if !chosen.trim().is_empty() {
        return Some(PathBuf::from(chosen)).filter(|p| p.is_file());
    }
    let name = format!("salas{}", std::env::consts::EXE_SUFFIX);
    let mut places: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path)
                .map(|d| d.join(&name))
                .collect()
        })
        .unwrap_or_default();
    if cfg!(windows) {
        for (var, sub) in [
            ("LOCALAPPDATA", "Programs\\Salas"),
            ("ProgramFiles", "Salas"),
        ] {
            places.extend(std::env::var_os(var).map(|d| PathBuf::from(d).join(sub).join(&name)));
        }
    }
    if cfg!(target_os = "macos") {
        places.push("/Applications/Salas.app/Contents/MacOS/salas".into());
    }
    places.into_iter().find(|p| p.is_file())
}

fn launch(chosen: &str, file: PathBuf, st: &mut UiState) {
    // Every time: the file may have been copied or moved since it was written.
    if is_session(&file)
        && let Err(err) = salas::adopt(&file)
    {
        st.notify(err);
        return;
    }
    let Some(program) = program(chosen) else {
        st.salas.missing = Some(file);
        return;
    };
    let child = Command::new(&program)
        .arg(&file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        // Reaped, so that a closed Salas leaves no zombie behind.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(err) => st.notify(format!("Could not start Salas: {err}")),
    }
}

/// Lists the sessions in the inbox that are not queued yet.
fn scan(st: &mut State) {
    let Some(inbox) = &st.inbox else { return };
    let mut found: Vec<PathBuf> = std::fs::read_dir(inbox)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|e| e == "grsx") && p.is_file())
        .collect();
    found.sort();
    for path in found {
        st.queue(path);
    }
}

fn from_inbox(st: &State, path: &Path) -> bool {
    st.inbox.is_some() && path.parent() == st.inbox.as_deref()
}

/// Opens the dialog for the next queued session that can be read.
fn next_import(st: &mut UiState) {
    while let Some(path) = st.salas.queue.pop_front() {
        match salas::read(&path) {
            Ok(docs) => {
                let choices = docs
                    .iter()
                    .map(|doc| Choice {
                        action: Action::New,
                        kind: StockKind::Plasmid,
                        primers: !doc.primers.is_empty(),
                    })
                    .collect();
                st.salas.import = Some(Import {
                    path,
                    docs,
                    choices,
                });
                return;
            }
            Err(err) => {
                if from_inbox(&st.salas, &path) {
                    let _ = std::fs::rename(&path, path.with_extension("grsx.bad"));
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                st.notify(format!("{name}: {err}"));
            }
        }
    }
}

/// Runs what the dialog chose. An inbox file is gone afterwards, unless it
/// could not be copied.
fn import(lab: &mut Lab, st: &mut UiState, dirty: &mut bool, job: Import) {
    let Some(store) = st.store.clone() else {
        return;
    };
    let selected = st.stocks.selected;
    let file = if job.choices.iter().any(|c| c.action != Action::Skip) {
        match attachments::import(&store, &job.path) {
            Ok(a) => a.file,
            Err(err) => return st.notify(err),
        }
    } else {
        String::new()
    };
    if let Some(path) = stored(Some(&store), &file).filter(|_| !file.is_empty())
        && let Err(err) = salas::adopt(&path)
    {
        st.notify(err);
    }
    let mut shown = None;
    for (i, (doc, choice)) in job.docs.iter().zip(&job.choices).enumerate() {
        if choice.primers {
            *dirty |= salas::add_primers(lab, doc) > 0;
        }
        if choice.action == Action::Skip {
            continue;
        }
        let link = SalasLink {
            file: file.clone(),
            document: i as u32,
            uid: doc.uid.clone(),
            summary: salas::summary(doc),
        };
        let kind = if salas::is_plasmid(doc) {
            StockKind::Plasmid
        } else {
            choice.kind
        };
        let update = selected.filter(|_| choice.action == Action::Update);
        shown = Some(salas::into_stock(lab, update, kind, doc, link));
        *dirty = true;
    }
    if from_inbox(&st.salas, &job.path) {
        let _ = std::fs::remove_file(&job.path);
    }
    if let Some(id) = shown {
        crate::stocks::open(st, id);
    }
    st.salas.scan = true;
}

fn import_dialog(ctx: &egui::Context, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let selected = st
        .stocks
        .selected
        .and_then(|id| lab.stocks.iter().find(|s| s.id == id))
        .map(|s| s.display_name().to_owned());
    let writable = st.store.is_some();
    let Some(job) = &mut st.salas.import else {
        return;
    };
    let (mut accept, mut cancel) = (false, false);
    let modal = egui::Modal::new(egui::Id::unique("salas-import")).show(ctx, |ui| {
        let p = theme::palette(ui);
        ui.set_width(420.0);
        ui.label(
            RichText::new("Import from Salas")
                .size(theme::T_TITLE)
                .color(p.text),
        );
        let height = ui.ctx().content_rect().height() * 0.6;
        egui::ScrollArea::vertical()
            .max_height(height)
            .show(ui, |ui| {
                for (i, (doc, choice)) in job.docs.iter().zip(&mut job.choices).enumerate() {
                    widgets::section(ui, or_unnamed(&doc.sequence.name, "Unnamed sequence"));
                    widgets::caption(ui, &salas::summary(doc));
                    ui.horizontal_wrapped(|ui| {
                        ui.radio_value(&mut choice.action, Action::New, "New stock");
                        if let Some(name) = &selected {
                            let label = format!("Update «{name}»");
                            ui.radio_value(&mut choice.action, Action::Update, label);
                        }
                        ui.radio_value(&mut choice.action, Action::Skip, "Skip");
                    });
                    if choice.action == Action::New && !salas::is_plasmid(doc) {
                        widgets::combo(
                            ui,
                            "Type",
                            ("salas-kind", i),
                            &mut choice.kind,
                            &StockKind::ALL.map(|k| (k, k.label())),
                        );
                    }
                    if !doc.primers.is_empty() {
                        ui.checkbox(&mut choice.primers, "Add its primers to the inventory");
                    }
                }
            });
        ui.add_space(SP_SM);
        if !writable {
            widgets::caption(ui, "Importing is off in the example lab.");
        }
        ui.horizontal(|ui| {
            accept = ui
                .add_enabled(writable, widgets::primary(ui, "Import"))
                .clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    if accept {
        if let Some(job) = st.salas.import.take() {
            import(lab, st, dirty, job);
        }
    } else if cancel || modal.should_close() {
        // An inbox file stays there and is offered again later.
        st.salas.import = None;
    }
}

/// Writes a session from the dialog and the stock's own fields.
fn create(store: &Path, stock: &Stock, form: &Create) -> Result<(SalasLink, PathBuf), String> {
    let doc = NewDoc {
        name: stock.display_name().to_owned(),
        description: match stock.resistance.as_str() {
            "" => String::new(),
            r => format!("Resistance: {r}"),
        },
        residues: salas::parse_sequence(&form.sequence)?,
        circular: form.circular,
        host: stock.host.clone(),
        comment: stock.notes.clone(),
        primers: salas::parse_primers(&form.primers)?,
    };
    let name: String = stock
        .display_name()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    // Written aside and imported, so that no existing attachment is overwritten.
    let dir = std::env::temp_dir().join(format!("severo-salas-{}", std::process::id()));
    let file = dir.join(format!("{name}.grsx"));
    let imported = std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not write the Salas file: {e}"))
        .and_then(|()| salas::write(&file, &[doc]))
        .and_then(|()| attachments::import(store, &file));
    let _ = std::fs::remove_dir_all(&dir);
    let file = imported?.file;
    let path = stored(Some(store), &file).ok_or("That file has no usable name.")?;
    let docs = salas::read(&path)?;
    let link = SalasLink {
        file,
        document: 0,
        uid: None,
        summary: docs.first().map(salas::summary).unwrap_or_default(),
    };
    Ok((link, path))
}

fn create_dialog(ctx: &egui::Context, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let Some(form) = &mut st.salas.create else {
        return;
    };
    let (mut accept, mut cancel) = (false, false);
    let modal = egui::Modal::new(egui::Id::unique("salas-create")).show(ctx, |ui| {
        let p = theme::palette(ui);
        ui.set_width(420.0);
        ui.label(
            RichText::new("Create Salas file")
                .size(theme::T_TITLE)
                .color(p.text),
        );
        egui::ScrollArea::vertical()
            .id_salt("salas-sequence")
            .max_height(180.0)
            .show(ui, |ui| {
                widgets::multiline(ui, "Sequence, FASTA or raw", &mut form.sequence, 6);
            });
        ui.checkbox(&mut form.circular, "Circular");
        widgets::multiline(
            ui,
            "Primers (optional): name, tab, sequence",
            &mut form.primers,
            3,
        );
        if let Some(error) = &form.error {
            widgets::small(ui, error.clone(), p.bad);
        }
        ui.add_space(SP_SM);
        ui.horizontal(|ui| {
            accept = widgets::primary_button(ui, "Create and open").clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    if accept {
        let stock = lab.stocks.iter_mut().find(|s| s.id == form.stock);
        let (Some(stock), Some(store)) = (stock, st.store.as_deref()) else {
            st.salas.create = None;
            return;
        };
        match create(store, stock, form) {
            Ok((link, path)) => {
                stock.salas = Some(link);
                st.salas.create = None;
                st.salas.launch = Some(path);
                *dirty = true;
            }
            Err(err) => form.error = Some(err),
        }
    } else if cancel || modal.should_close() {
        st.salas.create = None;
    }
}

fn missing_dialog(ctx: &egui::Context, st: &mut UiState) {
    let Some(file) = st.salas.missing.clone() else {
        return;
    };
    let (mut choose, mut close) = (false, false);
    let modal = egui::Modal::new(egui::Id::unique("salas-missing")).show(ctx, |ui| {
        let p = theme::palette(ui);
        ui.set_max_width(380.0);
        ui.label(
            RichText::new("Salas was not found")
                .size(theme::T_TITLE)
                .color(p.text),
        );
        widgets::small(
            ui,
            "Choose the program, or open the file from its folder.",
            p.muted,
        );
        ui.add_space(SP_SM);
        ui.horizontal(|ui| {
            choose = ui.button("Choose the Salas program…").clicked();
            if ui.button("Show in folder").clicked()
                && let Some(dir) = file.parent()
            {
                attach::open_with_system(ui.ctx(), dir);
                close = true;
            }
            close |= ui.button("Cancel").clicked();
        });
    });
    if choose {
        pick_program(ctx, st);
        // Kept: the file opens once the program is chosen.
        st.salas.missing = None;
        st.salas.launch = Some(file);
    } else if close || modal.should_close() {
        st.salas.missing = None;
    }
}

/// Once a frame, after the screen: the inbox, picked files, dialogs, launching.
pub fn show(ctx: &egui::Context, lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    if let Some((what, rx)) = &st.salas.picking
        && let Ok(files) = rx.try_recv()
    {
        let program = matches!(what, Picking::Program);
        st.salas.picking = None;
        match files.into_iter().next() {
            Some(file) if program => {
                lab.settings.salas_path = file.to_string_lossy().into_owned();
                *dirty = true;
            }
            Some(file) => st.salas.queue(file),
            None if program => st.salas.launch = None,
            None => {}
        }
    }
    if !st.modal_open() {
        if std::mem::take(&mut st.salas.scan) {
            scan(&mut st.salas);
        }
        next_import(st);
    }
    import_dialog(ctx, lab, st, dirty);
    create_dialog(ctx, lab, st, dirty);
    missing_dialog(ctx, st);
    // Held back while the program is being chosen.
    if st.salas.picking.is_none()
        && let Some(file) = st.salas.launch.take()
    {
        launch(&lab.settings.salas_path, file, st);
    }
}

fn open_button(ui: &mut Ui) -> bool {
    ui.button("Open in Salas").on_hover_text(HINT).clicked()
}

/// The "Sequence" section of a stock.
pub fn section(ui: &mut Ui, stock: &mut Stock, st: &mut UiState) -> bool {
    widgets::section(ui, "Sequence");
    let Some(link) = &mut stock.salas else {
        let store = st.store.is_some();
        if ui
            .add_enabled(store, egui::Button::new("Create Salas file…"))
            .clicked()
        {
            st.salas.create = Some(Create {
                stock: stock.id,
                sequence: String::new(),
                circular: true,
                primers: String::new(),
                error: None,
            });
        }
        return false;
    };
    let path = stored(st.store.as_deref(), &link.file);
    let modified = path
        .as_ref()
        .and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
    let (Some(path), Some(_)) = (path, modified) else {
        widgets::caption(ui, &link.summary);
        widgets::caption(ui, "The Salas file is not available.");
        return false;
    };
    let cache = &mut st.salas.cache;
    if !matches!(cache, Some((p, at, _)) if *p == path && *at == modified) {
        *cache = Some((path.clone(), modified, salas::read(&path)));
    }
    let Some((_, _, docs)) = cache else {
        return false;
    };
    let mut changed = false;
    match docs.as_ref().map(|docs| salas::find(docs, link)) {
        Ok(Some(doc)) => {
            let summary = salas::summary(doc);
            if link.summary != summary || (link.uid.is_none() && doc.uid.is_some()) {
                link.summary = summary;
                link.uid = link.uid.take().or_else(|| doc.uid.clone());
                changed = true;
            }
            ui.label(&link.summary);
            details(ui, stock.id, doc);
        }
        Ok(None) => widgets::caption(ui, "That sequence is no longer in the file."),
        Err(err) => {
            widgets::small(ui, err.clone(), theme::palette(ui).bad);
        }
    }
    if open_button(ui) {
        st.salas.launch = Some(path);
    }
    changed
}

fn details(ui: &mut Ui, stock: Id, doc: &SalasDoc) {
    if !doc.sequence.features.is_empty() {
        egui::Grid::new(("salas-features", stock))
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for head in ["Feature", "Type", "Position", "Strand"] {
                    ui.label(RichText::new(head).size(T_LABEL).strong());
                }
                ui.end_row();
                for f in &doc.sequence.features {
                    ui.label(&f.name);
                    ui.label(&f.kind);
                    ui.label(f.position());
                    ui.label(if f.strand == "Reverse" { "−" } else { "+" });
                    ui.end_row();
                }
            });
    }
    for primer in &doc.primers {
        ui.horizontal_wrapped(|ui| {
            ui.label(&primer.name);
            ui.label(RichText::new(&primer.sequence).size(T_LABEL).monospace());
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(primer.sequence.clone());
            }
        });
    }
}

/// "Open in Salas" beside an attachment it can read.
pub fn attachment_button(ui: &mut Ui, path: &Path, st: &mut State) {
    if opens(path) && open_button(ui) {
        st.launch = Some(path.to_path_buf());
    }
}

/// What the Stocks screen takes from the files dropped on it.
pub fn take_drops(st: &mut UiState) {
    if st.view != View::Stocks {
        return;
    }
    let (sessions, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut st.dropped)
        .into_iter()
        .partition(|p| is_session(p));
    st.dropped = rest;
    for path in sessions {
        st.salas.queue(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_window::{H, click, drop_file, exists, keys, open, scratch};

    fn session(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let doc = NewDoc {
            name: "pInbox".into(),
            residues: "ACGT".into(),
            circular: true,
            primers: salas::parse_primers("fwd ACG").unwrap(),
            ..NewDoc::default()
        };
        salas::write(path, &[doc]).unwrap();
    }

    fn focus(h: &mut H<'_>) {
        h.input_mut().events.push(egui::Event::WindowFocused(true));
        h.run_steps(3);
    }

    #[test]
    fn a_session_in_the_inbox_is_offered_and_imported() {
        let data = scratch("salas-inbox");
        let inbox = data.with_file_name("inbox");
        let file = inbox.join("1.grsx");
        session(&file);
        std::fs::write(inbox.join("2.grsx"), b"broken").unwrap();
        std::fs::write(inbox.join("3.tmp"), b"half written").unwrap();
        let mut h = open(data.clone());
        h.state_mut().state.salas.inbox = Some(inbox.clone());
        focus(&mut h);
        assert!(exists(&h, "Import from Salas"));
        click(&mut h, "Import", 0);

        let lab = &h.state().session.lab;
        assert_eq!(lab.stocks[0].name, "pInbox");
        assert_eq!(lab.reagents[0].name, "fwd");
        let link = lab.stocks[0].salas.clone().unwrap();
        assert!(data.with_file_name("attachments").join(link.file).is_file());
        assert!(!file.exists());
        assert!(inbox.join("2.grsx.bad").exists());
        assert!(inbox.join("3.tmp").exists());
        assert_eq!(h.state().state.view, View::Stocks);
        assert!(exists(&h, "4 bp circular DNA, 0 features, 1 primer"));
    }

    #[test]
    fn a_session_dropped_on_stocks_is_offered() {
        let data = scratch("salas-drop");
        let file = data.with_file_name("in.grsx");
        session(&file);
        let mut h = open(data);
        keys(&mut h, egui::Key::Num6);
        drop_file(&mut h, &file);
        assert!(exists(&h, "Import from Salas"));
        click(&mut h, "Cancel", 0);
        assert!(h.state().session.lab.stocks.is_empty());
        assert!(file.exists());
    }
}
