use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use ne_model::{hex, Blob, Chunk, Image, Node, NodeId, NodeKind, RafsVersion, Source, ROOT};
use nydus_api::ConfigV2;
use nydus_rafs::metadata::{RafsInodeExt, RafsSuper};

const MAX_NODES: usize = 5_000_000;
const MAX_CHUNKS: usize = 10_000_000;
const MAX_PREALLOC: usize = 1 << 16;

fn reserve_hint(n: u64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX).min(MAX_PREALLOC)
}

pub fn load_bootstrap(path: &Path) -> Result<Image> {
    match std::panic::catch_unwind(|| load(path)) {
        Ok(r) => r,
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".into());
            bail!("malformed bootstrap {}: {msg}", path.display())
        }
    }
}

fn load(path: &Path) -> Result<Image> {
    let config = Arc::new(ConfigV2::default());
    let (rs, mut reader) = RafsSuper::load_from_file(path, config, false)
        .with_context(|| format!("loading bootstrap {}", path.display()))?;

    let rafs_version = if rs.meta.is_v6() {
        RafsVersion::V6
    } else {
        RafsVersion::V5
    };

    let blobs = rs
        .superblock
        .get_blob_infos()
        .iter()
        .enumerate()
        .map(|(i, b)| Blob {
            index: i as u32,
            id: b.blob_id(),
            compressed_size: b.compressed_size(),
            uncompressed_size: b.uncompressed_size(),
            chunk_count: b.chunk_count(),
            compressor: b.compressor().to_string(),
        })
        .collect();

    let root = rs
        .superblock
        .get_extended_inode(rs.superblock.root_ino(), false)?;
    let mut nodes: Vec<Node> = Vec::with_capacity(reserve_hint(rs.meta.inodes_count));
    let mut first_by_ino: HashMap<u64, NodeId> = HashMap::new();
    let mut chunk_budget = MAX_CHUNKS;
    nodes.push(make_node(String::new(), None, root.as_ref(), &mut chunk_budget)?);
    first_by_ino.insert(nodes[ROOT].ino, ROOT);
    let mut visited_dirs: HashSet<u64> = HashSet::from([nodes[ROOT].ino]);

    let mut stack: Vec<(NodeId, Arc<dyn RafsInodeExt>)> = vec![(ROOT, root)];
    while let Some((id, inode)) = stack.pop() {
        if !inode.is_dir() {
            continue;
        }
        let count = inode.get_child_count();
        let mut children = Vec::with_capacity(reserve_hint(u64::from(count)));
        for idx in 0..count {
            if nodes.len() >= MAX_NODES {
                bail!("bootstrap has more than {MAX_NODES} entries; refusing to load it");
            }
            let child = inode.get_child_by_index(idx)?;
            let name = child.name().to_string_lossy().into_owned();
            let cid = nodes.len();
            nodes.push(make_node(name, Some(id), child.as_ref(), &mut chunk_budget)?);
            let ino = nodes[cid].ino;
            first_by_ino.entry(ino).or_insert(cid);
            children.push(cid);
            if !child.is_dir() || visited_dirs.insert(ino) {
                stack.push((cid, child));
            }
        }
        children.sort_by(|&a, &b| nodes[a].name.cmp(&nodes[b].name));
        nodes[id].children = children;
    }

    let prefetch = rs
        .get_prefetched_inos(&mut reader)
        .map(|inos| {
            inos.iter()
                .filter_map(|&i| first_by_ino.get(&(i as u64)).copied())
                .collect()
        })
        .unwrap_or_default();

    Ok(Image {
        source: Source::File(path.to_path_buf()),
        rafs_version,
        features: format!("{:?}", rs.meta.flags)
            .split(" | ")
            .map(str::to_string)
            .collect(),
        compressor: rs.meta.get_compressor().to_string(),
        digester: rs.meta.get_digester().to_string().to_lowercase(),
        chunk_size: rs.meta.chunk_size,
        nodes,
        blobs,
        prefetch,
        manifest_layers: Vec::new(),
        blob_history: Vec::new(),
        history_source: None,
    })
}

fn make_node(
    name: String,
    parent: Option<NodeId>,
    inode: &dyn RafsInodeExt,
    chunk_budget: &mut usize,
) -> Result<Node> {
    let attr = inode.get_attr();
    let kind = if inode.is_dir() {
        NodeKind::Dir
    } else if inode.is_symlink() {
        NodeKind::Symlink
    } else if inode.is_reg() {
        NodeKind::File
    } else {
        NodeKind::Other
    };
    let symlink_target = if kind == NodeKind::Symlink {
        Some(inode.get_symlink()?.to_string_lossy().into_owned())
    } else {
        None
    };
    let mut chunks = Vec::new();
    if kind == NodeKind::File {
        let count = inode.get_chunk_count();
        if (count as usize) > *chunk_budget {
            bail!("bootstrap has more than {MAX_CHUNKS} chunks; refusing to load it");
        }
        *chunk_budget -= count as usize;
        chunks.reserve(reserve_hint(u64::from(count)));
        for i in 0..count {
            let c = inode.get_chunk_info(i)?;
            let file_offset = chunks
                .last()
                .map(|p: &Chunk| p.file_offset.saturating_add(u64::from(p.uncompressed_size)))
                .unwrap_or(0);
            chunks.push(Chunk {
                digest: hex(c.chunk_id().as_ref()),
                blob_index: c.blob_index(),
                compressed_offset: c.compressed_offset(),
                compressed_size: c.compressed_size(),
                uncompressed_offset: c.uncompressed_offset(),
                uncompressed_size: c.uncompressed_size(),
                file_offset,
                compressed: c.is_compressed(),
            });
        }
    }
    Ok(Node {
        name,
        parent,
        children: Vec::new(),
        kind,
        size: if kind == NodeKind::Dir { 0 } else { inode.size() },
        mode: attr.mode,
        uid: attr.uid,
        gid: attr.gid,
        mtime: attr.mtime,
        ino: inode.ino(),
        nlink: attr.nlink,
        symlink_target,
        chunks,
    })
}
