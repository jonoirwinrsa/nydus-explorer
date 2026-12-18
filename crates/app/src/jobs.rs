use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use ne_model::Source;

use crate::data::Loaded;
use crate::worker;

pub enum JobKind {
    Fetch { reference: String, platform: String },
    Open(PathBuf),
}

pub enum Msg {
    Status(String),
    Done(Result<Box<Loaded>, String>),
}

pub fn spawn(kind: JobKind, id: u64, ctx: egui::Context) -> Receiver<Msg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let progress = |s: String| {
            let _ = tx.send(Msg::Status(s));
            ctx.request_repaint();
        };
        let result = worker::catch("loader", || run(kind, id, &progress));
        let _ = tx.send(Msg::Done(result));
        ctx.request_repaint();
    });
    rx
}

fn run(kind: JobKind, id: u64, progress: &dyn Fn(String)) -> Result<Box<Loaded>, String> {
    let image = match kind {
        JobKind::Fetch { reference, platform } => {
            progress(format!("Fetching {reference} ({platform})…"));
            let dir = tempfile::TempDir::new().map_err(|e| format!("{e:#}"))?;
            let f = ne_registry::fetch_bootstrap(&reference, &platform, dir.path())
                .map_err(|e| format!("{e:#}"))?;
            progress("Parsing bootstrap…".into());
            let loaded = ne_loader::load_bootstrap(&f.bootstrap_path);
            drop(dir);
            let mut image = loaded.map_err(|e| format!("{e:#}"))?;
            image.source = Source::Registry {
                reference: f.reference,
                manifest_digest: f.manifest_digest,
                platform: f.platform,
            };
            image.manifest_layers = f.layers;
            image.blob_history = f.blob_history;
            image.history_source = f.history_source;
            image
        }
        JobKind::Open(path) => {
            progress(format!("Parsing {}…", path.display()));
            ne_loader::load_bootstrap(&path).map_err(|e| format!("{e:#}"))?
        }
    };
    progress("Analyzing…".into());
    let analysis = ne_analysis::analyze(&image);
    Ok(Box::new(Loaded::new(id, image, analysis)))
}
