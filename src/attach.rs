//! Attachments on a record: picked in an async file dialog (so the window
//! never freezes) or dropped on the window, copied beside the lab, shown as
//! thumbnails or opened with the system.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use egui::{TextureHandle, Ui};
use severo_core::attachments;

use crate::lab::{Id, Lab};
use crate::notebook::model::Attachment;
use crate::theme::{self, SP_SM};
use crate::ui_state::UiState;
use crate::widgets;

const THUMB: u32 = 160;

/// Never saved.
#[derive(Default)]
pub struct State {
    /// The dialog in flight and the record it will attach to.
    pending: Option<(Id, Receiver<Vec<PathBuf>>)>,
    thumbs: HashMap<PathBuf, Option<TextureHandle>>,
    error: Option<String>,
}

impl State {
    pub fn modal_open(&self) -> bool {
        self.pending.is_some()
    }
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs a future to completion on this thread; enough for the file dialog.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => thread::park(),
        }
    }
}

pub(crate) fn pick(ctx: &egui::Context) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let files = block_on(rfd::AsyncFileDialog::new().pick_files()).unwrap_or_default();
        let _ = tx.send(files.iter().map(|f| f.path().to_path_buf()).collect());
        ctx.request_repaint();
    });
    rx
}

/// Hands picked files to the record they were asked for.
pub fn collect(lab: &mut Lab, st: &mut UiState, dirty: &mut bool) {
    let Some((id, rx)) = &st.attach.pending else {
        return;
    };
    let id = *id;
    let Ok(files) = rx.try_recv() else { return };
    st.attach.pending = None;
    let (Some(store), Some(list)) = (st.store.as_deref(), lab.attachments_mut(id)) else {
        return;
    };
    let before = list.len();
    st.attach.error = import(store, list, &files);
    *dirty |= list.len() > before;
}

/// Copies `files` into `store` and lists them; returns what went wrong, if anything.
pub fn import(store: &Path, list: &mut Vec<Attachment>, files: &[PathBuf]) -> Option<String> {
    let mut error = None;
    for file in files {
        match attachments::import(store, file) {
            Ok(a) => list.push(a),
            Err(e) => error = Some(e),
        }
    }
    error
}

/// Attaches bytes the app made to the notebook entry `note`, as `name`.
pub fn attach_made(
    lab: &mut Lab,
    note: Id,
    store: &Path,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let list = lab
        .attachments_mut(note)
        .ok_or("That notebook entry no longer exists.")?;
    // Imported from a file, so that no existing attachment is overwritten.
    let dir = std::env::temp_dir().join(format!("severo-figure-{}", std::process::id()));
    let file = dir.join(name);
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&file, bytes))
        .map_err(|e| format!("Could not write {name}: {e}"))?;
    let imported = attachments::import(store, &file);
    let _ = std::fs::remove_dir_all(&dir);
    list.push(imported?);
    Ok(())
}

pub(crate) fn open_with_system(ctx: &egui::Context, path: &Path) {
    let mut url = String::from("file://");
    for c in path.to_string_lossy().chars() {
        match c {
            ' ' | '%' | '#' | '?' => url.push_str(&format!("%{:02X}", c as u32)),
            _ => url.push(c),
        }
    }
    ctx.open_url(egui::OpenUrl::new_tab(url));
}

fn thumbnail(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let img = image::open(path).ok()?.thumbnail(THUMB, THUMB).to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(path.to_string_lossy(), color, egui::TextureOptions::LINEAR))
}

/// The attachments list with its "Attach files" button. Takes the files dropped
/// on the window. Returns whether the record changed.
pub fn section(ui: &mut Ui, owner: Id, list: &mut Vec<Attachment>, st: &mut UiState) -> bool {
    let mut changed = false;
    let dropped = std::mem::take(&mut st.dropped);
    if !dropped.is_empty() {
        if let Some(store) = &st.store {
            let before = list.len();
            st.attach.error = import(store, list, &dropped);
            changed = list.len() > before;
        } else {
            st.notify("Attachments are off in the example lab.");
        }
    }
    widgets::section(ui, "Attachments");
    let store = st.store.as_deref();
    let a = &mut st.attach;
    let busy = a.pending.is_some();
    ui.horizontal(|ui| {
        let button = ui.add_enabled(
            store.is_some() && !busy,
            egui::Button::new("Attach files…").min_size(egui::vec2(0.0, 28.0)),
        );
        if button.clicked() {
            a.pending = Some((owner, pick(ui.ctx())));
            a.error = None;
        }
        if store.is_none() {
            widgets::caption(ui, "Attachments are off in the example lab.");
        }
    });
    if let Some(error) = &a.error {
        widgets::small(ui, error.clone(), theme::palette(ui).bad);
    }
    let mut remove = None;
    for (i, attachment) in list.iter().enumerate() {
        let path = store.and_then(|dir| attachments::path(dir, attachment));
        ui.horizontal(|ui| {
            let texture = path
                .as_ref()
                .filter(|_| attachments::is_image(attachment))
                .and_then(|p| {
                    a.thumbs
                        .entry(p.clone())
                        .or_insert_with(|| thumbnail(ui.ctx(), p))
                        .clone()
                });
            if let Some(t) = texture {
                ui.add(egui::Image::new(&t).max_size(egui::vec2(64.0, 64.0)));
            }
            if ui
                .add_enabled(path.is_some(), egui::Link::new(&attachment.name))
                .clicked()
                && let Some(p) = &path
            {
                open_with_system(ui.ctx(), p);
            }
            if let Some(p) = &path {
                crate::salas::attachment_button(ui, p, &mut st.salas);
            }
            if ui
                .add(egui::Button::new("Remove").min_size(egui::vec2(0.0, 28.0)))
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if !list.is_empty() {
        ui.add_space(SP_SM);
        widgets::caption(
            ui,
            "Removing an attachment keeps its file in the attachments folder. Backups hold the lab data only, not these files.",
        );
    }
    changed
}
