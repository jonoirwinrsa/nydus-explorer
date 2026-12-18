use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use ne_content::BlobSource;
use ne_model::{Image, NodeId, Source};
use ne_registry::BlobReader;

use super::preview::VIEW_LIMIT;
use super::save;
use crate::help;
use crate::worker;

pub(super) enum Mode {
    View,
    Save(PathBuf),
}

pub(super) enum Output {
    View {
        bytes: Vec<u8>,
        truncated: bool,
        total: u64,
    },
    Saved {
        path: PathBuf,
        bytes: u64,
    },
}

enum Msg {
    Progress(usize, usize),
    Done(Result<Output, String>),
}

pub(super) enum Poll {
    Running,
    Finished(Result<Output, String>),
}

pub(super) type ReaderSlot = Arc<Mutex<Option<Arc<BlobReader>>>>;

pub(super) struct Job {
    rx: Receiver<Msg>,
    pub node: NodeId,
    pub progress: Option<(usize, usize)>,
}

impl Job {
    pub fn spawn(ctx: &egui::Context, image: Arc<Image>, node: NodeId, mode: Mode, slot: ReaderSlot) -> Self {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let progress = {
                let tx = tx.clone();
                let ctx = ctx.clone();
                move |done: usize, total: usize| {
                    let _ = tx.send(Msg::Progress(done, total));
                    ctx.request_repaint();
                }
            };
            let result = worker::catch("file reader", || {
                run(&image, node, &slot, mode, &progress).map_err(|e| format!("{e:#}"))
            });
            let _ = tx.send(Msg::Done(result));
            ctx.request_repaint();
        });
        Self {
            rx,
            node,
            progress: None,
        }
    }

    pub fn poll(&mut self) -> Poll {
        loop {
            match self.rx.try_recv() {
                Ok(Msg::Progress(d, t)) => self.progress = Some((d, t)),
                Ok(Msg::Done(r)) => return Poll::Finished(r),
                Err(TryRecvError::Empty) => return Poll::Running,
                Err(TryRecvError::Disconnected) => {
                    return Poll::Finished(Err("file reader exited unexpectedly".into()));
                }
            }
        }
    }
}

struct RegistrySource(Arc<BlobReader>);

impl BlobSource for RegistrySource {
    fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
        self.0.read_range(blob_id, offset, len)
    }
}

struct Counting<'a> {
    inner: &'a dyn BlobSource,
    done: AtomicUsize,
    on_read: &'a (dyn Fn(usize) + Send + Sync),
}

impl<'a> Counting<'a> {
    fn new(inner: &'a dyn BlobSource, on_read: &'a (dyn Fn(usize) + Send + Sync)) -> Self {
        Self {
            inner,
            done: AtomicUsize::new(0),
            on_read,
        }
    }
}

impl BlobSource for Counting<'_> {
    fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
        let data = self.inner.read(blob_id, offset, len)?;
        (self.on_read)(self.done.fetch_add(1, Ordering::SeqCst) + 1);
        Ok(data)
    }
}

fn reader(image: &Image, slot: &ReaderSlot) -> anyhow::Result<Arc<BlobReader>> {
    let mut guard = slot
        .lock()
        .map_err(|_| anyhow::anyhow!("registry connection state is poisoned"))?;
    if let Some(r) = &*guard {
        return Ok(r.clone());
    }
    let Source::Registry { reference, .. } = &image.source else {
        anyhow::bail!("{}", help::content::UNAVAILABLE);
    };
    let r = Arc::new(BlobReader::connect(reference)?);
    *guard = Some(r.clone());
    Ok(r)
}

fn run(
    image: &Image,
    node: NodeId,
    slot: &ReaderSlot,
    mode: Mode,
    progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> anyhow::Result<Output> {
    let source = RegistrySource(reader(image, slot)?);
    match mode {
        Mode::View => {
            let total = ne_content::chunks_needed(image, node, Some(VIEW_LIMIT));
            progress(0, total);
            let on_read = |n: usize| progress(n, total);
            let counting = Counting::new(&source, &on_read);
            let content = ne_content::read_file(image, node, &counting, Some(VIEW_LIMIT))?;
            Ok(Output::View {
                bytes: content.bytes,
                truncated: content.truncated,
                total: image.nodes[node].size,
            })
        }
        Mode::Save(path) => {
            let bytes = save::save_file(image, node, &source, &path, &mut |d, t| progress(d, t))?;
            Ok(Output::Saved { path, bytes })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Fake;

    impl BlobSource for Fake {
        fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
            if blob_id == "bad" {
                anyhow::bail!("blob not found");
            }
            Ok(vec![offset as u8; len as usize])
        }
    }

    #[test]
    fn counting_source_reports_each_read() {
        let seen = Mutex::new(Vec::new());
        let on_read = |n: usize| seen.lock().unwrap().push(n);
        let counting = Counting::new(&Fake, &on_read);
        assert_eq!(counting.read("a", 7, 3).unwrap(), vec![7, 7, 7]);
        counting.read("a", 0, 1).unwrap();
        assert!(counting.read("bad", 0, 1).is_err());
        assert_eq!(*seen.lock().unwrap(), vec![1, 2]);
    }
}
