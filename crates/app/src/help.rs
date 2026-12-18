use crate::theme;
use egui::{Response, RichText, Sense, Ui};

pub fn info_sized(ui: &mut Ui, text: &str, width: f32) {
    let size = egui::vec2(15.0, 15.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let color = if resp.hovered() || open {
        theme::WHITE
    } else {
        theme::TEXT_FAINT
    };
    let painter = ui.painter();
    let c = rect.center();
    painter.circle_stroke(c, 6.5, egui::Stroke::new(1.2, color));
    painter.circle_filled(c + egui::vec2(0.0, -3.0), 0.9, color);
    painter.line_segment(
        [c + egui::vec2(0.0, -0.8), c + egui::vec2(0.0, 3.2)],
        egui::Stroke::new(1.4, color),
    );
    let resp = if open {
        resp
    } else {
        resp.on_hover_ui(|ui| {
            ui.set_max_width(width);
            ui.label(text);
        })
    };
    egui::Popup::from_toggle_button_response(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_max_width(width);
            ui.add(egui::Label::new(text).wrap());
        });
}

pub fn clickable(resp: Response) -> Response {
    if resp.enabled() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn explain(resp: Response, text: &str) -> Response {
    resp.on_hover_cursor(egui::CursorIcon::Help).on_hover_ui(|ui| {
        ui.set_max_width(360.0);
        ui.label(text);
    })
}

pub fn dotted_underline(ui: &Ui, rect: egui::Rect, hovered: bool) {
    let color = if hovered { theme::TEXT } else { theme::TEXT_FAINT };
    let y = rect.bottom() - 3.0;
    let mut x = rect.left();
    let painter = ui.painter();
    while x < rect.right() {
        painter.circle_filled(egui::pos2(x, y), 0.8, color);
        x += 3.0;
    }
}

pub fn explained_label(ui: &mut Ui, text: impl Into<RichText>, hint: &str) -> Response {
    let resp = ui.add(
        egui::Label::new(text.into())
            .wrap_mode(egui::TextWrapMode::Extend)
            .selectable(false)
            .sense(Sense::hover()),
    );
    dotted_underline(ui, resp.rect, resp.hovered());
    explain(resp, hint)
}

pub fn heading(ui: &mut Ui, title: &str, text: &str) {
    explained_label(ui, RichText::new(title).strong(), text);
}

pub fn intro_text(tab_name: &str) -> &'static str {
    match tab_name {
        "Treemap" => treemap::INTRO,
        "Files" => files::INTRO,
        "Blobs" => blobs::INTRO,
        "Dedup" => dedup::INTRO,
        _ => prefetch::INTRO,
    }
}

pub mod topbar {
    pub const REFERENCE: &str = "An image reference such as ghcr.io/org/app:tag. Only the image's small metadata layer (the bootstrap) is downloaded, never the file data, so even multi-GB images open in a second or two.";
    pub const PLATFORM: &str = "Which architecture to pick when the tag points at a multi-platform index. Ignored when the tag is a single-platform image.";
    pub const OPEN: &str = "Open a bootstrap file (image.boot) from disk, e.g. one extracted from a Nydus image or produced by nydus-image create. You can also drag one onto the window.";
}

pub mod summary {
    pub const RAFS: &str = "The Nydus image format version. V5 is read by the nydusd FUSE daemon. V6 is compatible with the Linux EROFS filesystem, so it can also be mounted by the kernel directly (fscache/EROFS mode). EROFS mode fetches only the chunks that are actually read, but one at a time as reads happen, so it relies more on low registry latency.";
    pub const COMPRESSOR: &str = "How each chunk of file data is compressed inside the blobs (e.g. lz4_block, zstd). Chunks are compressed one by one so any single chunk can be fetched and decompressed on its own.";
    pub const DIGESTER: &str = "The hash used to identify chunks (blake3 or sha256). Chunks with the same hash have identical content, which is what makes deduplication possible.";
    pub const CHUNK_SIZE: &str = "Files are split into chunks of at most this size. A chunk is the smallest unit Nydus downloads: reading one byte of a file fetches the whole chunk that contains it. In FUSE mode nydusd also merges neighbouring chunks into bigger range requests, so it can fetch noticeably more than it reads.";
    pub const FILES: &str = "Number of regular files in the image (directories and symlinks not counted).";
    pub const TOTAL: &str =
        "Total size of all files once unpacked, i.e. what you would see with du inside the container.";
    pub const BLOBS: &str = "Number of data blobs. A blob holds the compressed chunks of file data and is stored in the registry as a layer. Usually there is one blob per layer of the original image.";
    pub const COMPRESSED: &str = "Total size of all blobs in the registry. This is the most a container could ever download; with lazy loading it usually downloads only the chunks it actually reads.";
    pub const DEDUP: &str = "Bytes saved because identical chunks are stored only once (see the Dedup tab). The percentage is relative to the total unpacked size.";
    pub const PREFETCH: &str = "Entries in the prefetch table and how many bytes they cover. nydusd starts downloading these in the background as soon as the container starts, before they are read. An entry of / means the whole image.";
}

pub mod treemap {
    pub const INTRO: &str = "Every rectangle is a file or directory, and its area is proportional to its unpacked size, so the biggest things in the image jump out. Directories contain their children. Click a directory to zoom in; right-click, Backspace or the breadcrumb goes back up. Click a file to see its details and chunks on the right.";
    pub const COLOR: &str = "File type: colour by file extension (directories are grey).\nBlob: colour by the blob that holds most of the file's data. Useful to see which layer a file came from.\nDedup: highlights files whose chunks also appear in other files, i.e. content stored once and shared.\nPrefetch: bright files are in the prefetch table and are downloaded eagerly at startup; dim ones are fetched only when read.";
}

pub mod files {
    pub const INTRO: &str = "The image's filesystem as a tree, biggest first. Expand directories with the arrow or a double-click, or type in Search to find paths. Select a row to see its details and chunks on the right.";
    pub const SIZE: &str = "Unpacked size. For a directory, the total of every file beneath it.";
    pub const FILES: &str = "Number of regular files beneath this directory.";
    pub const CHUNKS: &str = "How many chunks the file is split into (for a directory, the total beneath it). Each chunk is downloaded as a unit.";
    pub const MODE: &str = "Unix file type and permissions, as ls -l shows them.";
    pub const OWNER: &str = "Owner user id and group id.";
}

pub mod blobs {
    pub const INTRO: &str = "A Nydus image keeps metadata and data apart. The bootstrap (the small metadata layer this app downloads) describes every file and says where its chunks live. The blobs hold the actual file data: each file is cut into chunks, each chunk is compressed, and the chunks are packed into a blob. Each blob is stored in the registry as one layer, normally one blob per layer of the original Dockerfile build. When a container reads a file, nydusd fetches just the chunks it needs from the blob with HTTP range requests, which is why containers can start before the image is downloaded. Each range request costs a round trip to the registry, so the number of requests a startup needs often matters more than the blob sizes.";
    pub const CREATED_BY: &str = "The Dockerfile/build step that produced this layer, from the image's build history (or, for images converted with nydusify, from the original image it was converted from). Steps like ENV, CMD or EXPOSE don't create layers, so they don't appear here.";
    pub const SHARE: &str = "How the image's compressed bytes are split across blobs. A big blob is usually the base OS layer or a big dependency install. Tiny slivers are layers that added a few small files (config, entrypoint scripts). Hover a segment for exact numbers.";
    pub const TABLE: &str = "One row per data blob, in layer order.";
    pub const ID: &str = "Short form of the blob's sha256 digest. It is the same as the layer digest in the registry manifest below.";
    pub const COMPRESSED: &str =
        "Size of the blob in the registry, i.e. what you would download to fetch all of it.";
    pub const UNCOMPRESSED: &str = "Size of the blob's chunks once decompressed.";
    pub const RATIO: &str = "Uncompressed ÷ compressed. Higher means the data compresses better (text and binaries usually 2–3×; already-compressed files like .gz or .jpg close to 1×).";
    pub const CHUNKS: &str = "Number of chunks stored in this blob.";
    pub const FILES: &str = "Number of files with at least one chunk in this blob.";
    pub const LAYERS: &str = "The layers listed in the image's registry manifest. Each Nydus data blob appears as a layer, plus one ordinary tar.gz layer that contains the bootstrap. Only the bootstrap layer is downloaded when a container starts; the blob layers are read lazily, a few chunks at a time.";
    pub const MEDIA_TYPE: &str = "The layer's type in the registry. nydus.blob.v1 marks a Nydus data blob; the bootstrap is a normal gzipped tar layer.";
    pub const BOOTSTRAP: &str = "Marks the layer holding the bootstrap (the metadata this app reads).";
}

pub mod dedup {
    pub const INTRO: &str = "When the image was built, every chunk was hashed, and identical chunks were stored once in the blob, with every file that contains them pointing at the same copy. This view shows how much that saved and which content is shared. Typical sources: hard links, the same licence file shipped by many packages, and binaries installed under two names.";
    pub const LOGICAL: &str = "Total bytes of all files, counting shared content every time it appears.";
    pub const UNIQUE: &str = "Bytes actually stored once identical chunks are counted only once.";
    pub const SAVED: &str = "Logical minus unique: data that did not need to be stored or downloaded again.";
    pub const REFS: &str = "Total number of chunk references across all files.";
    pub const UNIQUE_CHUNKS: &str = "Number of distinct chunks after deduplication.";
    pub const TABLE: &str = "Chunks that appear in more than one place, ordered by how many bytes sharing them saves. Click a row to select the first file that uses it.";
    pub const CHUNK: &str = "Short form of the chunk's content hash.";
    pub const SIZE: &str = "Unpacked size of the chunk.";
    pub const CHUNK_REFS: &str = "How many times the chunk appears across files.";
    pub const CHUNK_SAVED: &str = "Size × (refs − 1): bytes saved by storing it once.";
}

pub mod prefetch {
    pub const INTRO: &str = "The prefetch table lists files that nydusd downloads in the background as soon as the container starts, before anything reads them. Putting the files an app reads at startup here (built with nydusify --prefetch-patterns) can cut cold-start time a lot, because the chunks arrive in a few large requests instead of many small ones on demand. A single entry of / means \"prefetch the whole image\".";
    pub const EMPTY: &str = "This image has no prefetch table, so every chunk is fetched only when a file is read. Build it with nydusify convert --prefetch-patterns to add one.";
}

pub mod content {
    pub const VIEW: &str = "Downloads just this file's chunks from the registry (range requests), decompresses them and checks each chunk's hash. Shows up to the first 1 MiB.";
    pub const SAVE: &str = "Downloads the whole file from the registry and saves it to disk.";
    pub const UNAVAILABLE: &str = "File contents live in the image's blobs in the registry. Open the image by reference (Fetch) to view or save files.";
}

pub mod details {
    pub const CHUNKS: &str = "Where this file's data lives. Each row is one chunk.\nBlob: which blob holds it.\nOffset: byte position of the compressed chunk inside the blob; nydusd fetches it with an HTTP range request starting here.\nCompressed / Size: stored and unpacked sizes.\nDigest: the chunk's content hash, shared by identical chunks.";
    pub const INO: &str =
        "Inode number and link count. Files with the same inode are hard links to the same data.";
}

pub const GLOSSARY: &[(&str, &str)] = &[
    ("Nydus", "A container image format and runtime (from the Dragonfly project) that lets containers start before the image is downloaded, by fetching file data lazily as it is read."),
    ("RAFS", "Registry Acceleration File System, Nydus's on-disk format. It splits an image into a bootstrap (metadata) and blobs (data)."),
    ("Bootstrap", "The metadata file (image.boot): the directory tree, permissions, sizes and, for every file, the list of chunks and where they live. It is small (KBs to a few MB) and is the only thing needed to start a container. This app reads only the bootstrap."),
    ("Blob", "A file of compressed chunks, stored in the registry as a layer. Usually one per layer of the original image."),
    ("Chunk", "A piece of a file, up to the chunk size (usually 1 MiB), compressed on its own. The smallest unit Nydus downloads."),
    ("Lazy loading", "Instead of pulling every layer before starting, nydusd mounts the bootstrap and fetches chunks from the blobs on demand with HTTP range requests."),
    ("Prefetch", "A list of files fetched in the background at startup so they are ready before they are read."),
    ("Deduplication", "Identical chunks (same hash) are stored once and shared by every file that contains them."),
    ("nydusd", "The daemon that serves a Nydus image as a filesystem, via FUSE (RAFS v5/v6) or the kernel's EROFS + fscache (v6 only)."),
];

pub fn glossary_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("What am I looking at?")
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .show(ctx, |ui| {
            ui.label("Nydus Explorer reads a Nydus image's metadata and shows how the image is laid out: which files are big, how the data is split into blobs and chunks, what is shared, and what is prefetched.");
            ui.add_space(8.0);
            egui::Grid::new("glossary").num_columns(2).spacing([12.0, 8.0]).striped(true).show(ui, |ui| {
                for (term, def) in GLOSSARY {
                    ui.strong(*term);
                    ui.add(egui::Label::new(*def).wrap());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Hover any label with a dotted underline, or click the (i) next to the tabs, for an explanation of that item.").color(theme::TEXT_DIM));
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    const TEXT: &str = "Popup body text";

    fn harness() -> Harness<'static> {
        Harness::new_ui(|ui| {
            ui.horizontal(|ui| {
                ui.label("Title");
                info_sized(ui, TEXT, 380.0);
            });
        })
    }

    fn icon_pos() -> egui::Pos2 {
        egui::pos2(48.0, 17.0)
    }

    #[test]
    fn click_opens_popup_and_escape_closes() {
        let mut h = harness();
        h.run();
        assert!(h.query_by_label_contains(TEXT).is_none());
        h.hover_at(icon_pos());
        h.run();
        h.event(egui::Event::PointerButton {
            pos: icon_pos(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        h.event(egui::Event::PointerButton {
            pos: icon_pos(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        h.run();
        assert!(h.query_by_label_contains(TEXT).is_some());
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(h.query_by_label_contains(TEXT).is_none());
    }

    #[test]
    fn click_outside_closes() {
        let mut h = harness();
        h.run();
        h.hover_at(icon_pos());
        h.run();
        h.event(egui::Event::PointerButton {
            pos: icon_pos(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        h.event(egui::Event::PointerButton {
            pos: icon_pos(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        h.run();
        assert!(h.query_by_label_contains(TEXT).is_some());
        let away = egui::pos2(250.0, 60.0);
        h.hover_at(away);
        h.run();
        h.event(egui::Event::PointerButton {
            pos: away,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        h.event(egui::Event::PointerButton {
            pos: away,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        h.run();
        assert!(h.query_by_label_contains(TEXT).is_none());
    }

    #[test]
    fn hover_shows_tooltip() {
        let mut h = harness();
        h.run();
        h.hover_at(icon_pos());
        for _ in 0..30 {
            h.step();
        }
        assert!(h.query_by_label_contains(TEXT).is_some());
    }

    #[test]
    fn hovering_an_explained_label_shows_tooltip_and_help_cursor() {
        let mut h = Harness::new_ui(|ui| {
            explained_label(ui, "Column", TEXT);
        });
        h.run();
        assert!(h.query_by_label_contains(TEXT).is_none());
        h.hover_at(egui::pos2(15.0, 10.0));
        for _ in 0..30 {
            h.step();
        }
        assert!(h.query_by_label_contains(TEXT).is_some());
        assert_eq!(h.output().platform_output.cursor_icon, egui::CursorIcon::Help);
    }

    #[test]
    fn hovering_a_button_shows_pointing_hand() {
        let mut h = Harness::new_ui(|ui| {
            crate::style::apply(ui.ctx());
            let _ = ui.button("Go");
        });
        h.run();
        h.hover_at(egui::pos2(20.0, 12.0));
        h.run();
        h.run();
        assert_eq!(
            h.output().platform_output.cursor_icon,
            egui::CursorIcon::PointingHand
        );
    }
}
