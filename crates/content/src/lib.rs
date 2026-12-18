use anyhow::{bail, Context};
use ne_model::{hex, Chunk, Image, NodeId, NodeKind};
use sha2::{Digest, Sha256};

pub trait BlobSource: Send + Sync {
    /// Reads `len` bytes at `offset` from the blob whose sha256 hex digest is `blob_id`.
    fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>>;
}

#[derive(Debug, Clone)]
pub struct FileContent {
    pub bytes: Vec<u8>,
    /// True when `limit` stopped the read before the end of the file.
    pub truncated: bool,
}

const MAX_COALESCED: u64 = 4 * 1024 * 1024;
const MAX_CHUNK_BYTES: u64 = 16 * 1024 * 1024;

pub fn chunks_needed(image: &Image, node: NodeId, limit: Option<u64>) -> usize {
    let chunks = &image.node(node).chunks;
    let Some(limit) = limit else {
        return chunks.len();
    };
    let mut covered = 0u64;
    for (i, c) in chunks.iter().enumerate() {
        if covered >= limit {
            return i;
        }
        covered = covered.saturating_add(u64::from(c.uncompressed_size));
    }
    chunks.len()
}

pub fn stored_size(image: &Image, node: NodeId) -> u64 {
    image
        .node(node)
        .chunks
        .iter()
        .fold(0u64, |acc, c| acc.saturating_add(u64::from(c.uncompressed_size)))
}

fn chunk_cap(image: &Image) -> u64 {
    match u64::from(image.chunk_size) {
        0 => MAX_CHUNK_BYTES,
        n => n.min(MAX_CHUNK_BYTES),
    }
}

fn check_chunk_sizes(cap: u64, idx: usize, c: &Chunk) -> anyhow::Result<()> {
    if u64::from(c.uncompressed_size) > cap || u64::from(c.compressed_size) > cap {
        bail!(
            "chunk {idx}: size ({} stored, {} uncompressed) exceeds the {cap}-byte chunk limit",
            c.compressed_size,
            c.uncompressed_size
        );
    }
    Ok(())
}

fn for_each_chunk(
    image: &Image,
    chunks: &[Chunk],
    src: &dyn BlobSource,
    sink: &mut dyn FnMut(usize, &[u8]) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let cap = chunk_cap(image);
    for (idx, c) in chunks.iter().enumerate() {
        check_chunk_sizes(cap, idx, c)?;
    }
    let mut i = 0;
    while i < chunks.len() {
        let first = &chunks[i];
        let mut end = i + 1;
        let mut span = u64::from(first.compressed_size);
        while end < chunks.len() {
            let prev = &chunks[end - 1];
            let next = &chunks[end];
            let contiguous = next.blob_index == first.blob_index
                && prev
                    .compressed_offset
                    .checked_add(u64::from(prev.compressed_size))
                    == Some(next.compressed_offset);
            if !contiguous || span + u64::from(next.compressed_size) > MAX_COALESCED {
                break;
            }
            span += u64::from(next.compressed_size);
            end += 1;
        }
        let blob = image
            .blobs
            .get(first.blob_index as usize)
            .with_context(|| format!("chunk {i} references missing blob {}", first.blob_index))?;
        if first.compressed_offset.checked_add(span).is_none() {
            bail!("chunks {i}..{end}: blob offset overflows");
        }
        let data = src
            .read(&blob.id, first.compressed_offset, span)
            .with_context(|| format!("reading chunks {i}..{end} from blob {}", blob.id))?;
        if data.len() as u64 != span {
            bail!(
                "short read for chunks {i}..{end}: wanted {span} bytes, got {}",
                data.len()
            );
        }
        let mut pos = 0usize;
        for (k, c) in chunks[i..end].iter().enumerate() {
            let idx = i + k;
            let raw = &data[pos..pos + c.compressed_size as usize];
            pos += c.compressed_size as usize;
            let plain = if c.compressed {
                decompress_chunk(&blob.compressor, raw, c.uncompressed_size)
                    .with_context(|| format!("chunk {idx}"))?
            } else {
                raw.to_vec()
            };
            if plain.len() != c.uncompressed_size as usize {
                bail!(
                    "chunk {idx}: expected {} bytes, got {}",
                    c.uncompressed_size,
                    plain.len()
                );
            }
            if !digest_matches(&image.digester, &plain, &c.digest) {
                bail!("chunk {idx}: {} digest mismatch", image.digester);
            }
            sink(idx, &plain)?;
        }
        i = end;
    }
    Ok(())
}

fn regular_file(image: &Image, node: NodeId) -> anyhow::Result<&ne_model::Node> {
    let n = image.node(node);
    if n.kind != NodeKind::File {
        bail!("{} is not a regular file", image.path_of(node));
    }
    Ok(n)
}

/// Reassembles a regular file from its chunks, reading at most `limit` bytes of file data
/// (whole chunks, trimmed to `limit`). Each chunk is decompressed and its digest verified.
pub fn read_file(
    image: &Image,
    node: NodeId,
    src: &dyn BlobSource,
    limit: Option<u64>,
) -> anyhow::Result<FileContent> {
    let n = regular_file(image, node)?;
    let limit = limit.unwrap_or(u64::MAX);
    let needed = chunks_needed(image, node, Some(limit));
    let mut bytes: Vec<u8> = Vec::new();
    for_each_chunk(image, &n.chunks[..needed], src, &mut |_, plain| {
        bytes.extend_from_slice(plain);
        Ok(())
    })?;
    let truncated = needed < n.chunks.len() || bytes.len() as u64 > limit;
    if bytes.len() as u64 > limit {
        bytes.truncate(limit as usize);
    }
    Ok(FileContent { bytes, truncated })
}

/// Streams a regular file to `out` chunk by chunk with the same verification as `read_file`.
/// `progress` is called with `(chunks_done, chunks_total)`. Returns the bytes written.
pub fn copy_file(
    image: &Image,
    node: NodeId,
    src: &dyn BlobSource,
    out: &mut dyn std::io::Write,
    progress: &mut dyn FnMut(usize, usize),
) -> anyhow::Result<u64> {
    let n = regular_file(image, node)?;
    let total = n.chunks.len();
    let mut written = 0u64;
    progress(0, total);
    for_each_chunk(image, &n.chunks, src, &mut |idx, plain| {
        out.write_all(plain).context("writing output")?;
        written += plain.len() as u64;
        progress(idx + 1, total);
        Ok(())
    })?;
    out.flush().context("writing output")?;
    Ok(written)
}

pub fn decompress_chunk(compressor: &str, data: &[u8], uncompressed_size: u32) -> anyhow::Result<Vec<u8>> {
    if u64::from(uncompressed_size) > MAX_CHUNK_BYTES {
        bail!("uncompressed size {uncompressed_size} exceeds the {MAX_CHUNK_BYTES}-byte chunk limit");
    }
    let size = uncompressed_size as usize;
    match compressor.to_ascii_lowercase().as_str() {
        "none" => Ok(data.to_vec()),
        "lz4_block" => lz4_flex::block::decompress(data, size).context("lz4 decompression failed"),
        "zstd" => zstd::bulk::decompress(data, size).context("zstd decompression failed"),
        other => bail!("unsupported compressor: {other}"),
    }
}

pub fn digest_matches(digester: &str, data: &[u8], expected_hex: &str) -> bool {
    let actual = match digester.to_ascii_lowercase().as_str() {
        "blake3" => blake3::hash(data).to_hex().to_string(),
        "sha256" => hex(&Sha256::digest(data)),
        _ => return false,
    };
    actual.eq_ignore_ascii_case(expected_hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ne_model::{Blob, Chunk, Node, NodeKind, RafsVersion, Source, ROOT};
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct Fake {
        blobs: HashMap<String, Vec<u8>>,
        reads: Mutex<Vec<(u64, u64)>>,
    }

    impl BlobSource for Fake {
        fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
            self.reads.lock().unwrap().push((offset, len));
            let b = self
                .blobs
                .get(blob_id)
                .ok_or_else(|| anyhow::anyhow!("no blob"))?;
            Ok(b[offset as usize..(offset + len) as usize].to_vec())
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

    fn build(compressor: &str, parts: &[Vec<u8>], raw: &[bool], corrupt: bool) -> (Image, Fake) {
        let mut blob = Vec::new();
        let mut chunks = Vec::new();
        let mut file_offset = 0u64;
        for (i, p) in parts.iter().enumerate() {
            let stored = if raw[i] {
                p.clone()
            } else if compressor == "zstd" {
                zstd::bulk::compress(p, 3).unwrap()
            } else {
                lz4_flex::block::compress(p)
            };
            let mut digest = blake3::hash(p).to_hex().to_string();
            if corrupt {
                digest = "00".repeat(32);
            }
            chunks.push(Chunk {
                digest,
                blob_index: 0,
                compressed_offset: blob.len() as u64,
                compressed_size: stored.len() as u32,
                uncompressed_offset: 0,
                uncompressed_size: p.len() as u32,
                file_offset,
                compressed: !raw[i],
            });
            file_offset += p.len() as u64;
            blob.extend_from_slice(&stored);
        }
        let image = Image {
            source: Source::File("x".into()),
            rafs_version: RafsVersion::V6,
            features: vec![],
            compressor: compressor.into(),
            digester: "blake3".into(),
            chunk_size: 0x100000,
            nodes: vec![
                node(NodeKind::Dir, vec![], 0),
                node(NodeKind::File, chunks, file_offset),
                node(NodeKind::File, vec![], 0),
            ],
            blobs: vec![Blob {
                index: 0,
                id: "b0".into(),
                compressed_size: blob.len() as u64,
                uncompressed_size: file_offset,
                chunk_count: parts.len() as u32,
                compressor: compressor.into(),
            }],
            prefetch: vec![],
            manifest_layers: vec![],
            blob_history: vec![],
            history_source: None,
        };
        let fake = Fake {
            blobs: HashMap::from([("b0".to_string(), blob)]),
            reads: Mutex::new(vec![]),
        };
        (image, fake)
    }

    fn parts() -> Vec<Vec<u8>> {
        vec![
            vec![b'a'; 1000],
            (0..=255u8).cycle().take(777).collect(),
            vec![b'z'; 50],
        ]
    }

    #[test]
    fn reassembles_lz4_and_zstd() {
        for c in ["lz4_block", "zstd"] {
            let (img, fake) = build(c, &parts(), &[false; 3], false);
            let out = read_file(&img, 1, &fake, None).unwrap();
            assert_eq!(out.bytes, parts().concat(), "{c}");
            assert!(!out.truncated);
        }
    }

    #[test]
    fn raw_chunks_are_taken_as_is() {
        let (img, fake) = build("lz4_block", &parts(), &[true, false, true], false);
        let out = read_file(&img, 1, &fake, None).unwrap();
        assert_eq!(out.bytes, parts().concat());
    }

    #[test]
    fn limit_trims_and_flags_truncated() {
        let (img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        let out = read_file(&img, 1, &fake, Some(1200)).unwrap();
        assert_eq!(out.bytes, parts().concat()[..1200]);
        assert!(out.truncated);
        let out = read_file(&img, 1, &fake, Some(5000)).unwrap();
        assert!(!out.truncated);
        assert_eq!(out.bytes.len(), 1827);
    }

    #[test]
    fn limit_exactly_file_size_is_not_truncated() {
        let (img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        let out = read_file(&img, 1, &fake, Some(1827)).unwrap();
        assert!(!out.truncated);
    }

    #[test]
    fn digest_mismatch_names_chunk() {
        let (img, fake) = build("lz4_block", &parts(), &[false; 3], true);
        let err = read_file(&img, 1, &fake, None).unwrap_err().to_string();
        assert!(err.contains("chunk 0"), "{err}");
    }

    #[test]
    fn empty_file_and_non_file() {
        let (img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        let out = read_file(&img, 2, &fake, None).unwrap();
        assert!(out.bytes.is_empty() && !out.truncated);
        assert!(read_file(&img, ROOT, &fake, None).is_err());
    }

    #[test]
    fn contiguous_chunks_coalesce_into_one_read() {
        let (img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        read_file(&img, 1, &fake, None).unwrap();
        assert_eq!(fake.reads.lock().unwrap().len(), 1);
    }

    #[test]
    fn non_contiguous_chunks_split_reads() {
        let (mut img, mut fake) = build("lz4_block", &parts(), &[false; 3], false);
        let blob = fake.blobs.get_mut("b0").unwrap();
        let at = img.nodes[1].chunks[2].compressed_offset as usize;
        blob.splice(at..at, [0u8; 7]);
        img.nodes[1].chunks[2].compressed_offset += 7;
        let out = read_file(&img, 1, &fake, None).unwrap();
        assert_eq!(out.bytes, parts().concat());
        assert_eq!(fake.reads.lock().unwrap().len(), 2);
    }

    #[test]
    fn decompress_variants() {
        let data = b"hello hello hello hello".to_vec();
        let l = lz4_flex::block::compress(&data);
        assert_eq!(
            decompress_chunk("lz4_block", &l, data.len() as u32).unwrap(),
            data
        );
        let z = zstd::bulk::compress(&data, 1).unwrap();
        assert_eq!(decompress_chunk("zstd", &z, data.len() as u32).unwrap(), data);
        assert_eq!(decompress_chunk("none", &data, data.len() as u32).unwrap(), data);
        let err = decompress_chunk("brotli", &data, 1).unwrap_err().to_string();
        assert!(err.contains("brotli"));
    }

    #[test]
    fn digests() {
        let d = b"abc";
        assert!(digest_matches("blake3", d, &blake3::hash(d).to_hex()));
        assert!(digest_matches(
            "sha256",
            d,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        ));
        assert!(!digest_matches("sha256", d, "00"));
        assert!(!digest_matches("md5", d, "00"));
    }

    #[test]
    fn copy_file_matches_read_file_and_reports_progress() {
        let (img, fake) = build("lz4_block", &parts(), &[false, true, false], false);
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let n = copy_file(&img, 1, &fake, &mut out, &mut |d, t| seen.push((d, t))).unwrap();
        assert_eq!(out, parts().concat());
        assert_eq!(n, out.len() as u64);
        assert_eq!(seen.first(), Some(&(0, 3)));
        assert_eq!(seen.last(), Some(&(3, 3)));
        assert_eq!(fake.reads.lock().unwrap().len(), 1);
    }

    #[test]
    fn copy_file_verifies_digests_and_kind() {
        let (img, fake) = build("zstd", &parts(), &[false; 3], true);
        let err = copy_file(&img, 1, &fake, &mut Vec::new(), &mut |_, _| {})
            .unwrap_err()
            .to_string();
        assert!(err.contains("chunk 0"), "{err}");
        assert!(copy_file(&img, ROOT, &fake, &mut Vec::new(), &mut |_, _| {}).is_err());
    }

    #[test]
    fn copy_file_propagates_write_errors() {
        struct Broken;
        impl std::io::Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk full"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        let err = copy_file(&img, 1, &fake, &mut Broken, &mut |_, _| {}).unwrap_err();
        assert!(format!("{err:#}").contains("disk full"));
    }

    #[test]
    fn stored_size_sums_chunks_not_metadata() {
        let (mut img, _) = build("lz4_block", &parts(), &[false; 3], false);
        img.nodes[1].size = 1;
        assert_eq!(stored_size(&img, 1), 1827);
        assert_eq!(stored_size(&img, 2), 0);
    }

    #[test]
    fn chunks_needed_respects_limit() {
        let (img, _) = build("lz4_block", &parts(), &[false; 3], false);
        assert_eq!(chunks_needed(&img, 1, None), 3);
        assert_eq!(chunks_needed(&img, 1, Some(0)), 0);
        assert_eq!(chunks_needed(&img, 1, Some(1)), 1);
        assert_eq!(chunks_needed(&img, 1, Some(1000)), 1);
        assert_eq!(chunks_needed(&img, 1, Some(1001)), 2);
        assert_eq!(chunks_needed(&img, 1, Some(u64::MAX)), 3);
        assert_eq!(chunks_needed(&img, 2, Some(10)), 0);
    }

    #[test]
    fn oversized_chunks_are_rejected_before_reading() {
        let (mut img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        img.nodes[1].chunks[0].uncompressed_size = u32::MAX;
        let err = read_file(&img, 1, &fake, None).unwrap_err().to_string();
        assert!(err.contains("chunk 0") && err.contains("exceeds"), "{err}");
        assert!(fake.reads.lock().unwrap().is_empty());

        let (mut img, fake) = build("lz4_block", &parts(), &[true; 3], false);
        img.nodes[1].chunks[1].compressed_size = u32::MAX;
        let err = read_file(&img, 1, &fake, None).unwrap_err().to_string();
        assert!(err.contains("chunk 1") && err.contains("exceeds"), "{err}");
        assert!(fake.reads.lock().unwrap().is_empty());
    }

    #[test]
    fn zero_chunk_size_falls_back_to_absolute_cap() {
        let (mut img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        img.chunk_size = 0;
        assert_eq!(read_file(&img, 1, &fake, None).unwrap().bytes, parts().concat());
        img.nodes[1].chunks[0].uncompressed_size = 17 * 1024 * 1024;
        assert!(read_file(&img, 1, &fake, None).is_err());
    }

    #[test]
    fn offset_overflow_is_an_error_not_a_panic() {
        let (mut img, fake) = build("lz4_block", &parts(), &[false; 3], false);
        img.nodes[1].chunks[0].compressed_offset = u64::MAX - 1;
        assert!(read_file(&img, 1, &fake, None).is_err());
    }
}
