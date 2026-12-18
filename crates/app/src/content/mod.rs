mod job;
mod preview;
mod save;
mod ui;

use std::sync::Arc;

use ne_content::stored_size;
use ne_model::{Image, NodeId};

use crate::data::Loaded;
use job::{Job, Mode, Output, Poll, ReaderSlot};
use preview::{preview, view_note, Preview};

pub use ui::{actions_ui, is_actionable};

const CONFIRM_BYTES: u64 = 200 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    View(NodeId),
    Save { node: NodeId, confirmed: bool },
}

enum Status {
    Info(String),
    Error(String),
}

struct Viewer {
    title: String,
    body: Preview,
    note: Option<String>,
}

#[derive(Default)]
pub struct State {
    request: Option<Request>,
    confirm: Option<NodeId>,
    job: Option<Job>,
    status: Option<(NodeId, Status)>,
    viewer: Option<Viewer>,
    reader: ReaderSlot,
}

impl State {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn spawn(&mut self, ctx: &egui::Context, image: Arc<Image>, node: NodeId, mode: Mode) {
        self.status = None;
        self.job = Some(Job::spawn(ctx, image, node, mode, self.reader.clone()));
    }

    pub fn process(&mut self, ctx: &egui::Context, loaded: &Loaded) {
        self.poll(loaded);
        if let Some(req) = self.request.take() {
            if !self.busy() {
                self.start(ctx, loaded, req);
            }
        }
        ui::show_viewer(ctx, &mut self.viewer);
    }

    fn start(&mut self, ctx: &egui::Context, loaded: &Loaded, req: Request) {
        match req {
            Request::View(node) => self.spawn(ctx, loaded.image.clone(), node, Mode::View),
            Request::Save { node, confirmed } => {
                if stored_size(&loaded.image, node) > CONFIRM_BYTES && !confirmed {
                    self.confirm = Some(node);
                    return;
                }
                self.confirm = None;
                let name = save::default_file_name(&loaded.image.nodes[node].name);
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Save file")
                    .set_file_name(name)
                    .save_file()
                {
                    self.spawn(ctx, loaded.image.clone(), node, Mode::Save(path));
                }
            }
        }
    }

    fn poll(&mut self, loaded: &Loaded) {
        let Some(job) = &mut self.job else { return };
        let node = job.node;
        let Poll::Finished(result) = job.poll() else {
            return;
        };
        self.job = None;
        match result {
            Ok(Output::View {
                bytes,
                truncated,
                total,
            }) => {
                let body = preview(&bytes);
                self.viewer = Some(Viewer {
                    title: loaded.image.path_of(node),
                    note: view_note(&body, bytes.len(), truncated, total),
                    body,
                });
                self.status = None;
            }
            Ok(Output::Saved { path, bytes }) => {
                self.status = Some((node, Status::Info(saved_message(&path, bytes))));
            }
            Err(e) => self.status = Some((node, Status::Error(e))),
        }
    }
}

fn saved_message(path: &std::path::Path, bytes: u64) -> String {
    format!(
        "Saved to {} ({})",
        path.display(),
        crate::logic::format_bytes(bytes)
    )
}
