use ne_model::{Image, NodeId, NodeKind, ROOT};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct Analysis {
    /// Indexed by NodeId: total bytes of files beneath (files: own size).
    pub subtree_size: Vec<u64>,
    /// Indexed by NodeId: number of files beneath (files: 1).
    pub subtree_files: Vec<u64>,
    pub blobs: Vec<BlobUsage>,
    pub dedup: DedupStats,
    /// Largest regular files, descending by size.
    pub largest_files: Vec<NodeId>,
    /// Bytes of files in the prefetch table.
    pub prefetch_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct BlobUsage {
    pub blob_index: u32,
    pub files: u64,
    pub chunk_refs: u64,
    pub unique_chunks: u64,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct DedupStats {
    pub chunk_refs: u64,
    pub unique_chunks: u64,
    /// Sum of uncompressed sizes over all chunk refs.
    pub logical_bytes: u64,
    /// Sum of uncompressed sizes over unique digests.
    pub unique_bytes: u64,
    /// Chunks referenced more than once, sorted by bytes saved descending.
    pub shared: Vec<SharedChunk>,
}

#[derive(Debug, Clone)]
pub struct SharedChunk {
    pub digest: String,
    pub uncompressed_size: u32,
    pub refs: u32,
    pub nodes: Vec<NodeId>,
}

const MAX_SHARED: usize = 500;
const MAX_LARGEST: usize = 200;

struct Entry {
    size: u32,
    refs: u32,
    nodes: Vec<NodeId>,
}

pub fn analyze(image: &Image) -> Analysis {
    let n = image.nodes.len();
    let (subtree_size, subtree_files) = subtree_totals(image);

    let mut blobs: Vec<BlobUsage> = image
        .blobs
        .iter()
        .map(|b| BlobUsage {
            blob_index: b.index,
            ..Default::default()
        })
        .collect();
    let mut blob_seen: Vec<HashSet<&str>> = vec![HashSet::new(); blobs.len()];
    let mut entries: HashMap<&str, Entry> = HashMap::new();
    let mut files: Vec<NodeId> = Vec::new();
    let mut touched: Vec<usize> = Vec::new();
    let mut logical_bytes = 0u64;
    let mut chunk_refs = 0u64;

    for (id, node) in image.nodes.iter().enumerate().take(n) {
        if node.kind != NodeKind::File {
            continue;
        }
        files.push(id);
        touched.clear();
        for c in &node.chunks {
            chunk_refs += 1;
            logical_bytes = logical_bytes.saturating_add(u64::from(c.uncompressed_size));
            let e = entries.entry(c.digest.as_str()).or_insert(Entry {
                size: c.uncompressed_size,
                refs: 0,
                nodes: Vec::new(),
            });
            e.refs += 1;
            if e.nodes.last() != Some(&id) {
                e.nodes.push(id);
            }
            let bi = c.blob_index as usize;
            if let Some(b) = blobs.get_mut(bi) {
                if !touched.contains(&bi) {
                    touched.push(bi);
                    b.files += 1;
                }
                b.chunk_refs += 1;
                b.uncompressed_bytes = b
                    .uncompressed_bytes
                    .saturating_add(u64::from(c.uncompressed_size));
                if blob_seen[bi].insert(c.digest.as_str()) {
                    b.unique_chunks += 1;
                    b.compressed_bytes = b.compressed_bytes.saturating_add(u64::from(c.compressed_size));
                }
            }
        }
    }

    let unique_bytes = entries
        .values()
        .fold(0u64, |acc, e| acc.saturating_add(u64::from(e.size)));
    let mut shared: Vec<SharedChunk> = entries
        .iter()
        .filter(|(_, e)| e.refs > 1)
        .map(|(d, e)| SharedChunk {
            digest: (*d).to_string(),
            uncompressed_size: e.size,
            refs: e.refs,
            nodes: e.nodes.clone(),
        })
        .collect();
    let saved = |s: &SharedChunk| u64::from(s.refs - 1) * u64::from(s.uncompressed_size);
    shared.sort_by(|a, b| saved(b).cmp(&saved(a)).then_with(|| a.digest.cmp(&b.digest)));
    shared.truncate(MAX_SHARED);

    let by_size = |a: &NodeId, b: &NodeId| {
        image.nodes[*b]
            .size
            .cmp(&image.nodes[*a].size)
            .then_with(|| a.cmp(b))
    };
    if files.len() > MAX_LARGEST {
        files.select_nth_unstable_by(MAX_LARGEST, by_size);
        files.truncate(MAX_LARGEST);
    }
    files.sort_by(by_size);

    let mut seen = HashSet::new();
    let prefetch_bytes = image
        .prefetch
        .iter()
        .filter(|&&id| id < n && seen.insert(id))
        .fold(0u64, |acc, &id| acc.saturating_add(subtree_size[id]));

    Analysis {
        subtree_size,
        subtree_files,
        blobs,
        dedup: DedupStats {
            chunk_refs,
            unique_chunks: entries.len() as u64,
            logical_bytes,
            unique_bytes,
            shared,
        },
        largest_files: files,
        prefetch_bytes,
    }
}

fn subtree_totals(image: &Image) -> (Vec<u64>, Vec<u64>) {
    let n = image.nodes.len();
    let mut size = vec![0u64; n];
    let mut count = vec![0u64; n];
    for (i, node) in image.nodes.iter().enumerate() {
        if node.kind == NodeKind::File {
            size[i] = node.size;
            count[i] = 1;
        }
    }
    if n == 0 {
        return (size, count);
    }
    let mut order = Vec::with_capacity(n);
    order.push(ROOT);
    let mut head = 0;
    while head < order.len() {
        let id = order[head];
        head += 1;
        order.extend(image.nodes[id].children.iter().copied().filter(|&c| c < n));
    }
    for &id in order.iter().rev() {
        if let Some(p) = image.nodes[id].parent.filter(|&p| p < n) {
            if image.nodes[p].kind == NodeKind::Dir {
                size[p] = size[p].saturating_add(size[id]);
                count[p] = count[p].saturating_add(count[id]);
            }
        }
    }
    (size, count)
}

pub fn chunk_reuse(image: &Image) -> HashMap<String, u32> {
    let mut map: HashMap<String, u32> = HashMap::new();
    for node in &image.nodes {
        for c in &node.chunks {
            match map.get_mut(&c.digest) {
                Some(v) => *v += 1,
                None => {
                    map.insert(c.digest.clone(), 1);
                }
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use ne_model::{Blob, Chunk, Node, NodeKind, RafsVersion, Source, ROOT};
    use std::path::PathBuf;

    fn node(name: &str, parent: Option<NodeId>, kind: NodeKind, size: u64, ino: u64) -> Node {
        Node {
            name: name.into(),
            parent,
            children: vec![],
            kind,
            size,
            mode: 0o644,
            uid: 0,
            gid: 0,
            mtime: 0,
            ino,
            nlink: 1,
            symlink_target: None,
            chunks: vec![],
        }
    }

    fn chunk(spec: &str) -> Chunk {
        let (digest, blob) = match spec.split_once('@') {
            Some((d, b)) => (d, b.parse().unwrap()),
            None => (spec, 0),
        };
        Chunk {
            digest: digest.into(),
            blob_index: blob,
            compressed_offset: 0,
            compressed_size: 400,
            uncompressed_offset: 0,
            uncompressed_size: 1000,
            file_offset: 0,
            compressed: true,
        }
    }

    fn build(files: &[(&str, u64, &[&str])]) -> Image {
        let mut nodes = vec![node("", None, NodeKind::Dir, 0, 1)];
        for (path, size, chunks) in files {
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            let mut cur = ROOT;
            for (i, part) in parts.iter().enumerate() {
                let last = i == parts.len() - 1;
                let existing = nodes[cur]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| nodes[c].name == *part);
                cur = match existing {
                    Some(c) => c,
                    None => {
                        let id = nodes.len();
                        let ino = id as u64 + 1;
                        let mut n = if last && *size != u64::MAX {
                            node(part, Some(cur), NodeKind::File, *size, ino)
                        } else {
                            node(part, Some(cur), NodeKind::Dir, 0, ino)
                        };
                        if last {
                            n.chunks = chunks.iter().map(|c| chunk(c)).collect();
                        }
                        nodes.push(n);
                        nodes[cur].children.push(id);
                        id
                    }
                };
            }
        }
        let mut blobs = vec![];
        for i in 0..2 {
            blobs.push(Blob {
                index: i,
                id: format!("blob{i}"),
                compressed_size: 0,
                uncompressed_size: 0,
                chunk_count: 0,
                compressor: "zstd".into(),
            });
        }
        Image {
            source: Source::File(PathBuf::from("t")),
            rafs_version: RafsVersion::V6,
            features: vec![],
            compressor: "zstd".into(),
            digester: "blake3".into(),
            chunk_size: 1000,
            nodes,
            blobs,
            prefetch: vec![],
            manifest_layers: vec![],
            blob_history: Vec::new(),
            history_source: None,
        }
    }

    fn id(img: &Image, p: &str) -> NodeId {
        img.find_path(p).unwrap()
    }

    #[test]
    fn nested_dirs_and_empty_dirs() {
        let mut img = build(&[
            ("/a/b/f1", 100, &[]),
            ("/a/f2", 50, &[]),
            ("/c/f3", 7, &[]),
            ("/empty", u64::MAX, &[]),
        ]);
        let e = id(&img, "/empty");
        assert_eq!(img.nodes[e].kind, NodeKind::Dir);
        img.nodes[e].size = 0;
        let a = analyze(&img);
        assert_eq!(a.subtree_size.len(), img.nodes.len());
        assert_eq!(a.subtree_size[id(&img, "/a")], 150);
        assert_eq!(a.subtree_files[id(&img, "/a")], 2);
        assert_eq!(a.subtree_size[id(&img, "/a/b")], 100);
        assert_eq!(a.subtree_size[id(&img, "/empty")], 0);
        assert_eq!(a.subtree_files[id(&img, "/empty")], 0);
        assert_eq!(a.subtree_size[ROOT], 157);
        assert_eq!(a.subtree_files[ROOT], 3);
        assert_eq!(a.subtree_size[id(&img, "/a/f2")], 50);
        assert_eq!(a.subtree_files[id(&img, "/a/f2")], 1);
    }

    #[test]
    fn symlinks_count_zero() {
        let mut img = build(&[("/d/f", 10, &[]), ("/d/l", 99, &[])]);
        let l = id(&img, "/d/l");
        img.nodes[l].kind = NodeKind::Symlink;
        let a = analyze(&img);
        assert_eq!(a.subtree_size[l], 0);
        assert_eq!(a.subtree_files[l], 0);
        assert_eq!(a.subtree_size[id(&img, "/d")], 10);
        assert_eq!(a.subtree_files[id(&img, "/d")], 1);
        assert!(!a.largest_files.contains(&l));
    }

    #[test]
    fn hardlinks_count_each_node() {
        let mut img = build(&[("/a/f", 100, &[]), ("/b/g", 100, &[])]);
        let (f, g) = (id(&img, "/a/f"), id(&img, "/b/g"));
        img.nodes[f].ino = 500;
        img.nodes[g].ino = 500;
        let a = analyze(&img);
        assert_eq!(a.subtree_size[ROOT], 200);
        assert_eq!(a.subtree_files[ROOT], 2);
    }

    #[test]
    fn duplicated_file_dedup() {
        let img = build(&[
            ("/x/one", 2000, &["c1", "c2"]),
            ("/y/two", 2000, &["c1", "c2"]),
            ("/y/three", 1000, &["c3"]),
        ]);
        let a = analyze(&img);
        assert_eq!(a.dedup.chunk_refs, 5);
        assert_eq!(a.dedup.unique_chunks, 3);
        assert_eq!(a.dedup.logical_bytes, 5000);
        assert_eq!(a.dedup.unique_bytes, 3000);
        assert_eq!(a.dedup.shared.len(), 2);
        let s = &a.dedup.shared[0];
        assert_eq!(s.refs, 2);
        assert_eq!(s.uncompressed_size, 1000);
        let mut nodes = s.nodes.clone();
        nodes.sort();
        let mut want = vec![id(&img, "/x/one"), id(&img, "/y/two")];
        want.sort();
        assert_eq!(nodes, want);
        let reuse = chunk_reuse(&img);
        assert_eq!(reuse["c1"], 2);
        assert_eq!(reuse["c3"], 1);
        assert_eq!(reuse.len(), 3);
    }

    #[test]
    fn shared_sorted_by_savings_and_deduped_ids() {
        let mut img = build(&[
            ("/a", 3000, &["s", "s", "s"]),
            ("/b", 1000, &["s"]),
            ("/c", 1000, &["t"]),
            ("/d", 1000, &["t"]),
        ]);
        let c = id(&img, "/c");
        img.nodes[c].chunks[0].uncompressed_size = 2000;
        let d = id(&img, "/d");
        img.nodes[d].chunks[0].uncompressed_size = 2000;
        let a = analyze(&img);
        assert_eq!(a.dedup.shared[0].digest, "s");
        assert_eq!(a.dedup.shared[0].refs, 4);
        assert_eq!(a.dedup.shared[0].nodes.len(), 2);
        assert_eq!(a.dedup.shared[1].digest, "t");
    }

    #[test]
    fn shared_capped_at_500() {
        let digests: Vec<String> = (0..600).map(|i| format!("d{i}")).collect();
        let refs: Vec<&str> = digests.iter().map(|s| s.as_str()).collect();
        let img = build(&[("/a", 1, &refs), ("/b", 1, &refs)]);
        let a = analyze(&img);
        assert_eq!(a.dedup.unique_chunks, 600);
        assert_eq!(a.dedup.shared.len(), 500);
    }

    #[test]
    fn multiple_blobs() {
        let img = build(&[("/a", 2000, &["c1@0", "c2@1"]), ("/b", 2000, &["c1@0", "c3@0"])]);
        let a = analyze(&img);
        assert_eq!(a.blobs.len(), 2);
        let b0 = &a.blobs[0];
        assert_eq!(b0.blob_index, 0);
        assert_eq!(b0.files, 2);
        assert_eq!(b0.chunk_refs, 3);
        assert_eq!(b0.unique_chunks, 2);
        assert_eq!(b0.uncompressed_bytes, 3000);
        assert_eq!(b0.compressed_bytes, 800);
        let b1 = &a.blobs[1];
        assert_eq!(b1.files, 1);
        assert_eq!(b1.chunk_refs, 1);
        assert_eq!(b1.unique_chunks, 1);
        assert_eq!(b1.compressed_bytes, 400);
    }

    #[test]
    fn largest_files_sorted_and_capped() {
        let names: Vec<String> = (0..250).map(|i| format!("/f{i}")).collect();
        let spec: Vec<(&str, u64, &[&str])> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i as u64 + 1, &[][..]))
            .collect();
        let img = build(&spec);
        let a = analyze(&img);
        assert_eq!(a.largest_files.len(), 200);
        assert_eq!(img.nodes[a.largest_files[0]].size, 250);
        let sizes: Vec<u64> = a.largest_files.iter().map(|&i| img.nodes[i].size).collect();
        assert!(sizes.windows(2).all(|w| w[0] >= w[1]));
        assert_eq!(*sizes.last().unwrap(), 51);
    }

    #[test]
    fn prefetch_with_dir() {
        let mut img = build(&[("/d/a", 10, &[]), ("/d/e/b", 20, &[]), ("/c", 5, &[])]);
        img.prefetch = vec![id(&img, "/d"), id(&img, "/c")];
        assert_eq!(analyze(&img).prefetch_bytes, 35);
        img.prefetch = vec![id(&img, "/c")];
        assert_eq!(analyze(&img).prefetch_bytes, 5);
    }

    #[test]
    fn empty_image() {
        let img = build(&[]);
        let a = analyze(&img);
        assert_eq!(a.subtree_size, vec![0]);
        assert_eq!(a.dedup.chunk_refs, 0);
        assert!(a.largest_files.is_empty());
    }

    #[test]
    fn deep_tree_no_overflow() {
        let mut nodes = vec![node("", None, NodeKind::Dir, 0, 1)];
        let mut cur = ROOT;
        for i in 0..200_000 {
            let id = nodes.len();
            nodes.push(node(&format!("d{i}"), Some(cur), NodeKind::Dir, 0, id as u64));
            nodes[cur].children.push(id);
            cur = id;
        }
        let id = nodes.len();
        nodes.push(node("f", Some(cur), NodeKind::File, 9, id as u64));
        nodes[cur].children.push(id);
        let mut img = build(&[]);
        img.nodes = nodes;
        let a = analyze(&img);
        assert_eq!(a.subtree_size[ROOT], 9);
    }

    #[test]
    fn huge_sizes_saturate_instead_of_overflowing() {
        let mut img = build(&[("a", 1, &[]), ("b", 1, &[])]);
        for node in img.nodes.iter_mut().filter(|n| n.kind == NodeKind::File) {
            node.size = u64::MAX;
        }
        let a = analyze(&img);
        assert_eq!(a.subtree_size[ROOT], u64::MAX);
    }
}
