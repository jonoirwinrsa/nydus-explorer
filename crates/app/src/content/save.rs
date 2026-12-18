use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::Context;
use ne_content::BlobSource;
use ne_model::{Image, NodeId};

const MAX_NAME_CHARS: usize = 200;

pub fn default_file_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '/' | '\\') && !c.is_control())
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    let capped: String = trimmed.chars().take(MAX_NAME_CHARS).collect();
    let name = capped.trim_end();
    if name.is_empty() {
        "file".into()
    } else {
        name.into()
    }
}

pub fn save_file(
    image: &Image,
    node: NodeId,
    src: &dyn BlobSource,
    path: &Path,
    progress: &mut dyn FnMut(usize, usize),
) -> anyhow::Result<u64> {
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("could not create a file in {}", dir.display()))?;
    let mut out = BufWriter::new(tmp.as_file_mut());
    let written = ne_content::copy_file(image, node, src, &mut out, progress)?;
    out.flush().context("writing output")?;
    drop(out);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o644))
            .context("setting file permissions")?;
    }
    tmp.persist(path)
        .map_err(|e| anyhow::anyhow!("could not write {}: {}", path.display(), e.error))?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use ne_model::{Blob, Chunk, Node, NodeKind, RafsVersion, Source};

    use super::*;

    #[test]
    fn file_names_lose_separators_controls_and_leading_dots() {
        assert_eq!(default_file_name("passwd"), "passwd");
        assert_eq!(default_file_name("../../etc/passwd"), "etcpasswd");
        assert_eq!(default_file_name("a\\b/c"), "abc");
        assert_eq!(default_file_name("na\nme\u{7}\t.txt"), "name.txt");
        assert_eq!(default_file_name(".bashrc"), "bashrc");
        assert_eq!(default_file_name("...hidden."), "hidden.");
        assert_eq!(default_file_name("  spaced name  "), "spaced name");
        assert_eq!(
            default_file_name("h\u{e9}llo \u{20ac}.txt"),
            "h\u{e9}llo \u{20ac}.txt"
        );
    }

    #[test]
    fn empty_file_names_fall_back() {
        for raw in ["", "/", "..", "\u{0}\n", " . ", "///.."] {
            assert_eq!(default_file_name(raw), "file", "{raw:?}");
        }
    }

    #[test]
    fn long_file_names_are_capped() {
        let name = default_file_name(&"a".repeat(500));
        assert_eq!(name.chars().count(), MAX_NAME_CHARS);
        let wide = default_file_name(&"\u{20ac}".repeat(500));
        assert_eq!(wide.chars().count(), MAX_NAME_CHARS);
    }

    struct Fake {
        blobs: Vec<(&'static str, Vec<u8>)>,
        fail: Option<&'static str>,
    }

    impl BlobSource for Fake {
        fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
            if self.fail == Some(blob_id) {
                anyhow::bail!("connection reset");
            }
            let (_, data) = self.blobs.iter().find(|(id, _)| *id == blob_id).unwrap();
            Ok(data[offset as usize..(offset + len) as usize].to_vec())
        }
    }

    fn node(kind: NodeKind, chunks: Vec<Chunk>, size: u64) -> Node {
        Node {
            name: String::new(),
            parent: None,
            children: vec![],
            kind,
            size,
            mode: 0,
            uid: 0,
            gid: 0,
            mtime: 0,
            ino: 0,
            nlink: 1,
            symlink_target: None,
            chunks,
        }
    }

    fn two_chunk_image(parts: [&[u8]; 2]) -> (Image, Fake) {
        let chunk = |p: &[u8], blob_index: u32, file_offset: u64| Chunk {
            digest: blake3::hash(p).to_hex().to_string(),
            blob_index,
            compressed_offset: 0,
            compressed_size: p.len() as u32,
            uncompressed_offset: 0,
            uncompressed_size: p.len() as u32,
            file_offset,
            compressed: false,
        };
        let chunks = vec![chunk(parts[0], 0, 0), chunk(parts[1], 1, parts[0].len() as u64)];
        let blob = |index: u32, id: &str, p: &[u8]| Blob {
            index,
            id: id.into(),
            compressed_size: p.len() as u64,
            uncompressed_size: p.len() as u64,
            chunk_count: 1,
            compressor: "none".into(),
        };
        let image = Image {
            source: Source::File("x".into()),
            rafs_version: RafsVersion::V6,
            features: vec![],
            compressor: "none".into(),
            digester: "blake3".into(),
            chunk_size: 0x100000,
            nodes: vec![
                node(NodeKind::Dir, vec![], 0),
                node(NodeKind::File, chunks, (parts[0].len() + parts[1].len()) as u64),
            ],
            blobs: vec![blob(0, "b0", parts[0]), blob(1, "b1", parts[1])],
            prefetch: vec![],
            manifest_layers: vec![],
            blob_history: vec![],
            history_source: None,
        };
        let fake = Fake {
            blobs: vec![("b0", parts[0].to_vec()), ("b1", parts[1].to_vec())],
            fail: None,
        };
        (image, fake)
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn save_streams_to_the_target_and_reports_progress() {
        let (image, fake) = two_chunk_image([b"hello ", b"world"]);
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        let seen = Mutex::new(Vec::new());
        let written = save_file(&image, 1, &fake, &target, &mut |d, t| {
            seen.lock().unwrap().push((d, t));
            assert!(!target.exists(), "target must not exist before success");
        })
        .unwrap();
        assert_eq!(written, 11);
        assert_eq!(std::fs::read(&target).unwrap(), b"hello world");
        assert_eq!(*seen.lock().unwrap(), vec![(0, 2), (1, 2), (2, 2)]);
        assert_eq!(entries(dir.path()), vec!["out.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn saved_files_get_normal_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let (image, fake) = two_chunk_image([b"hello ", b"world"]);
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        save_file(&image, 1, &fake, &target, &mut |_, _| {}).unwrap();
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
    }

    #[test]
    fn failed_save_creates_no_target_and_leaves_no_temp_file() {
        let (image, mut fake) = two_chunk_image([b"hello ", b"world"]);
        fake.fail = Some("b1");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        let err = save_file(&image, 1, &fake, &target, &mut |_, _| {}).unwrap_err();
        assert!(format!("{err:#}").contains("connection reset"), "{err:#}");
        assert!(entries(dir.path()).is_empty());
    }

    #[test]
    fn failed_save_keeps_an_existing_target_untouched() {
        let (image, mut fake) = two_chunk_image([b"hello ", b"world"]);
        fake.fail = Some("b1");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        std::fs::write(&target, b"previous").unwrap();
        assert!(save_file(&image, 1, &fake, &target, &mut |_, _| {}).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"previous");
        assert_eq!(entries(dir.path()), vec!["out.txt"]);
    }

    #[test]
    fn digest_failure_leaves_no_files_behind() {
        let (mut image, fake) = two_chunk_image([b"hello ", b"world"]);
        image.nodes[1].chunks[1].digest = "00".repeat(32);
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        assert!(save_file(&image, 1, &fake, &target, &mut |_, _| {}).is_err());
        assert!(entries(dir.path()).is_empty());
    }
}
