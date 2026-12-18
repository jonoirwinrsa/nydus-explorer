use std::collections::HashSet;
use std::sync::Arc;

use ne_analysis::Analysis;
use ne_model::{Image, NodeId, NodeKind, ROOT};

pub struct Loaded {
    pub id: u64,
    pub image: Arc<Image>,
    pub analysis: Analysis,
    pub derived: Derived,
}

impl Loaded {
    pub fn new(id: u64, image: Image, analysis: Analysis) -> Self {
        let derived = Derived::build(&image, &analysis);
        Self {
            id,
            image: Arc::new(image),
            analysis,
            derived,
        }
    }

    pub fn size(&self, id: NodeId) -> u64 {
        self.analysis.subtree_size.get(id).copied().unwrap_or(0)
    }

    pub fn files(&self, id: NodeId) -> u64 {
        self.analysis.subtree_files.get(id).copied().unwrap_or(0)
    }
}

pub struct Derived {
    pub sorted_children: Vec<Vec<NodeId>>,
    pub subtree_chunks: Vec<u64>,
    pub dominant_blob: Vec<Option<u32>>,
    pub shared_frac: Vec<f32>,
    pub prefetched: Vec<bool>,
    pub compressed_total: u64,
}

impl Derived {
    pub fn build(image: &Image, analysis: &Analysis) -> Self {
        let n = image.nodes.len();
        let size_of = |i: NodeId| analysis.subtree_size.get(i).copied().unwrap_or(0);

        let sorted_children = image
            .nodes
            .iter()
            .map(|node| {
                let mut kids = node.children.clone();
                kids.sort_by(|&a, &b| {
                    size_of(b)
                        .cmp(&size_of(a))
                        .then_with(|| image.nodes[a].name.cmp(&image.nodes[b].name))
                });
                kids
            })
            .collect();

        let order = pre_order(image);
        let mut subtree_chunks: Vec<u64> = image.nodes.iter().map(|x| x.chunks.len() as u64).collect();
        for &id in order.iter().rev() {
            if let Some(p) = image.nodes[id].parent {
                if p != id {
                    let c = subtree_chunks[id];
                    subtree_chunks[p] += c;
                }
            }
        }

        let shared: HashSet<&str> = analysis.dedup.shared.iter().map(|s| s.digest.as_str()).collect();

        let mut dominant_blob = vec![None; n];
        let mut shared_frac = vec![0.0f32; n];
        let mut per_blob: Vec<(u32, u64)> = Vec::new();
        for (i, node) in image.nodes.iter().enumerate() {
            if node.kind != NodeKind::File || node.chunks.is_empty() {
                continue;
            }
            per_blob.clear();
            let mut shared_bytes = 0u64;
            let mut total = 0u64;
            for c in &node.chunks {
                let sz = c.uncompressed_size as u64;
                total += sz;
                if shared.contains(c.digest.as_str()) {
                    shared_bytes += sz;
                }
                match per_blob.iter_mut().find(|(b, _)| *b == c.blob_index) {
                    Some(e) => e.1 += sz,
                    None => per_blob.push((c.blob_index, sz)),
                }
            }
            dominant_blob[i] = per_blob.iter().max_by_key(|e| e.1).map(|e| e.0);
            if total > 0 {
                shared_frac[i] = shared_bytes as f32 / total as f32;
            }
        }

        let mut prefetched = vec![false; n];
        for &p in &image.prefetch {
            if let Some(slot) = prefetched.get_mut(p) {
                *slot = true;
            }
        }

        Self {
            sorted_children,
            subtree_chunks,
            dominant_blob,
            shared_frac,
            prefetched,
            compressed_total: image.blobs.iter().map(|b| b.compressed_size).sum(),
        }
    }
}

fn pre_order(image: &Image) -> Vec<NodeId> {
    let mut out = Vec::with_capacity(image.nodes.len());
    if image.nodes.is_empty() {
        return out;
    }
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend(image.nodes[id].children.iter().copied());
    }
    out
}
