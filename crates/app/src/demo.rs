use ne_analysis::{Analysis, BlobUsage, DedupStats, SharedChunk};
use ne_model::{
    Blob, Chunk, Image, LayerHistory, LayerInfo, Node, NodeId, NodeKind, RafsVersion, Source, ROOT,
};
use std::collections::HashMap;

use crate::data::Loaded;

struct Builder {
    nodes: Vec<Node>,
    rng: u64,
    blob_offsets: [u64; 3],
    shared_pool: Vec<(String, u32, u32)>,
}

impl Builder {
    fn rand(&mut self) -> u64 {
        self.rng = self
            .rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.rng >> 33
    }

    fn node(&mut self, parent: NodeId, name: &str, kind: NodeKind, mode: u32) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            name: name.to_string(),
            parent: Some(parent),
            children: Vec::new(),
            kind,
            size: 0,
            mode,
            uid: 0,
            gid: 0,
            mtime: 1_700_000_000 + id as u64 * 3_600,
            ino: id as u64 + 100,
            nlink: 1,
            symlink_target: None,
            chunks: Vec::new(),
        });
        self.nodes[parent].children.push(id);
        id
    }

    fn dir(&mut self, parent: NodeId, name: &str) -> NodeId {
        let id = self.node(parent, name, NodeKind::Dir, 0o755);
        self.nodes[id].nlink = 2;
        id
    }

    fn file(&mut self, parent: NodeId, name: &str, size: u64, blob: u32) -> NodeId {
        self.file_with(parent, name, size, blob, &[])
    }

    fn file_with(&mut self, parent: NodeId, name: &str, size: u64, blob: u32, shared: &[usize]) -> NodeId {
        let mode = if name.ends_with(".so") || parent_is_bin(&self.nodes, parent) {
            0o755
        } else {
            0o644
        };
        let id = self.node(parent, name, NodeKind::File, mode);
        self.nodes[id].size = size;
        let chunk = 1u64 << 20;
        let n = size.div_ceil(chunk).max(1) as usize;
        let mut off = 0u64;
        for k in 0..n {
            let usz = (size - off).min(chunk) as u32;
            let c = if let Some(&s) = shared.get(k) {
                let (digest, b, usz) = self.shared_pool[s].clone();
                let co = self.blob_offsets[b as usize];
                self.blob_offsets[b as usize] += (usz as u64) / 2;
                Chunk {
                    digest,
                    blob_index: b,
                    compressed_offset: co,
                    compressed_size: usz / 2,
                    uncompressed_offset: co * 2,
                    uncompressed_size: usz,
                    file_offset: off,
                    compressed: true,
                }
            } else {
                let b = if k % 7 == 6 { (blob + 1) % 3 } else { blob };
                let co = self.blob_offsets[b as usize];
                let csz = (usz / 2).max(1);
                self.blob_offsets[b as usize] += csz as u64;
                let r = self.rand();
                Chunk {
                    digest: format!("{:016x}{:016x}{:032x}", r, id as u64, k),
                    blob_index: b,
                    compressed_offset: co,
                    compressed_size: csz,
                    uncompressed_offset: co * 2,
                    uncompressed_size: usz,
                    file_offset: off,
                    compressed: true,
                }
            };
            self.nodes[id].chunks.push(c);
            off += usz as u64;
        }
        id
    }
}

fn parent_is_bin(nodes: &[Node], parent: NodeId) -> bool {
    nodes[parent].name == "bin"
}

pub fn image() -> Image {
    let mut b = Builder {
        nodes: vec![Node {
            name: String::new(),
            parent: None,
            children: Vec::new(),
            kind: NodeKind::Dir,
            size: 0,
            mode: 0o755,
            uid: 0,
            gid: 0,
            mtime: 1_700_000_000,
            ino: 1,
            nlink: 2,
            symlink_target: None,
            chunks: Vec::new(),
        }],
        rng: 42,
        blob_offsets: [0; 3],
        shared_pool: Vec::new(),
    };
    for i in 0..6 {
        let d = format!("{:064x}", 0xfeed_0000u64 + i as u64 * 7919);
        b.shared_pool.push((d, (i % 3) as u32, 1 << 20));
    }

    let usr = b.dir(ROOT, "usr");
    let lib = b.dir(usr, "lib");
    for (name, mb) in [
        ("libc.so", 2u64),
        ("libstdc++.so", 3),
        ("libcuda.so", 28),
        ("libcudnn.so", 140),
        ("libcublas.so", 96),
        ("libm.so", 1),
        ("libssl.so", 1),
        ("libz.so", 1),
    ] {
        b.file(lib, name, mb * 1_048_576 + 4_321, 0);
    }
    let bin = b.dir(usr, "bin");
    for (i, name) in [
        "python3", "bash", "ls", "cat", "grep", "curl", "git", "ssh", "tar", "sed",
    ]
    .iter()
    .enumerate()
    {
        b.file(bin, name, 150_000 + i as u64 * 310_000, 0);
    }
    let share = b.dir(usr, "share");
    for i in 0..14 {
        b.file(share, &format!("doc-{i}.txt"), 8_000 + i * 21_000, 1);
    }
    let lnk = b.node(bin, "python", NodeKind::Symlink, 0o777);
    b.nodes[lnk].symlink_target = Some("python3".into());

    let etc = b.dir(ROOT, "etc");
    for (n, s) in [
        ("hostname", 14u64),
        ("passwd", 1_201),
        ("resolv.conf", 120),
        ("os-release", 380),
        ("fstab", 220),
    ] {
        b.file(etc, n, s, 1);
    }
    let conf = b.dir(etc, "ssl");
    b.file(conf, "ca-bundle.crt", 210_000, 1);

    let app = b.dir(ROOT, "app");
    b.file(app, "main.py", 4_200, 1);
    b.file(app, "util.py", 2_100, 1);
    b.file(app, "requirements.txt", 900, 1);
    let sp = b.dir(app, "site-packages");
    for pkg in [
        "numpy",
        "torch",
        "transformers",
        "fastapi",
        "pydantic",
        "requests",
        "tokenizers",
    ] {
        let pd = b.dir(sp, pkg);
        let count = if pkg == "torch" { 18 } else { 9 };
        for i in 0..count {
            let size = if pkg == "torch" && i < 3 {
                (60 + i * 40) * 1_048_576
            } else {
                3_000 + (b.rand() % 400_000)
            };
            let name = if i % 4 == 0 {
                format!("mod{i}.so")
            } else {
                format!("mod{i}.py")
            };
            b.file(pd, &name, size, if pkg == "torch" { 2 } else { 1 });
        }
    }

    let opt = b.dir(ROOT, "opt");
    let models = b.dir(opt, "models");
    b.file_with(models, "a.safetensors", 5 * 1_048_576, 2, &[0, 1, 2]);
    b.file_with(models, "b.safetensors", 5 * 1_048_576, 2, &[0, 1, 3]);
    b.file_with(models, "c.safetensors", 4 * 1_048_576, 2, &[0, 4]);
    b.file(models, "unique.bin", 90 * 1_048_576, 2);
    b.file(models, "tokenizer.json", 2_400_000, 1);
    b.file(models, "config.json", 1_200, 1);

    let var = b.dir(ROOT, "var");
    let log = b.dir(var, "log");
    for i in 0..6 {
        b.file(log, &format!("syslog.{i}.gz"), 150_000 + i * 80_000, 1);
    }
    b.file(log, "dpkg.log", 410_000, 1);

    let name_to_pre = [
        "/app/main.py",
        "/app/util.py",
        "/usr/lib/libc.so",
        "/usr/bin/python3",
        "/etc/passwd",
        "/opt/models/config.json",
    ];
    let mut img = Image {
        source: Source::Registry {
            reference: "registry.example.com/demo/ml-inference:latest".into(),
            manifest_digest: format!("sha256:{:064x}", 0xabcdefu64),
            platform: "linux/arm64".into(),
        },
        rafs_version: RafsVersion::V6,
        features: vec!["blob-meta".into()],
        compressor: "zstd".into(),
        digester: "blake3".into(),
        chunk_size: 1 << 20,
        nodes: b.nodes,
        blobs: Vec::new(),
        prefetch: Vec::new(),
        manifest_layers: Vec::new(),
        blob_history: Vec::new(),
        history_source: None,
    };
    img.prefetch = name_to_pre.iter().filter_map(|p| img.find_path(p)).collect();

    let mut counts = [0u32; 3];
    let mut comp = [0u64; 3];
    let mut uncomp = [0u64; 3];
    for n in &img.nodes {
        for c in &n.chunks {
            let i = c.blob_index as usize;
            counts[i] += 1;
            comp[i] += c.compressed_size as u64;
            uncomp[i] += c.uncompressed_size as u64;
        }
    }
    for i in 0..3 {
        img.blobs.push(Blob {
            index: i as u32,
            id: format!("{:064x}", 0xb10b_0000u64 + i as u64 * 131),
            compressed_size: comp[i],
            uncompressed_size: uncomp[i],
            chunk_count: counts[i],
            compressor: "zstd".into(),
        });
    }
    img.blob_history = [
        "/bin/sh -c #(nop) ADD file:5d68d27b5ba1f2c in /",
        "/bin/sh -c apt-get update && apt-get install -y --no-install-recommends python3 python3-pip && rm -rf /var/lib/apt/lists/*",
        "COPY . /app # buildkit",
    ]
    .into_iter()
    .map(|c| LayerHistory { created_by: c.into(), created: None, comment: None })
    .collect();
    img.history_source = Some("the image config".into());
    img.manifest_layers = img
        .blobs
        .iter()
        .map(|b| LayerInfo {
            digest: format!("sha256:{}", b.id),
            media_type: "application/vnd.oci.image.layer.nydus.blob.v1".into(),
            size: b.compressed_size,
            is_bootstrap: false,
        })
        .chain(std::iter::once(LayerInfo {
            digest: format!("sha256:{:064x}", 0xb007u64),
            media_type: "application/vnd.oci.image.layer.v1.tar+gzip".into(),
            size: 3_400_000,
            is_bootstrap: true,
        }))
        .collect();
    img
}

pub fn analysis(image: &Image) -> Analysis {
    let n = image.nodes.len();
    let mut size = vec![0u64; n];
    let mut files = vec![0u64; n];
    let mut stack = vec![ROOT];
    let mut order = Vec::new();
    while let Some(id) = stack.pop() {
        order.push(id);
        stack.extend(image.nodes[id].children.iter().copied());
    }
    for &id in order.iter().rev() {
        let node = &image.nodes[id];
        if node.kind == NodeKind::File {
            size[id] += node.size;
            files[id] += 1;
        }
        if let Some(p) = node.parent {
            let (s, f) = (size[id], files[id]);
            size[p] += s;
            files[p] += f;
        }
    }

    let mut by_digest: HashMap<&str, SharedChunk> = HashMap::new();
    let mut logical = 0u64;
    let mut refs = 0u64;
    let mut usage: Vec<BlobUsage> = (0..image.blobs.len())
        .map(|i| BlobUsage {
            blob_index: i as u32,
            ..Default::default()
        })
        .collect();
    let mut blob_files: Vec<std::collections::HashSet<NodeId>> = vec![Default::default(); image.blobs.len()];
    for (id, node) in image.nodes.iter().enumerate() {
        for c in &node.chunks {
            logical += c.uncompressed_size as u64;
            refs += 1;
            let u = &mut usage[c.blob_index as usize];
            u.chunk_refs += 1;
            u.uncompressed_bytes += c.uncompressed_size as u64;
            u.compressed_bytes += c.compressed_size as u64;
            blob_files[c.blob_index as usize].insert(id);
            let e = by_digest.entry(c.digest.as_str()).or_insert_with(|| SharedChunk {
                digest: c.digest.clone(),
                uncompressed_size: c.uncompressed_size,
                refs: 0,
                nodes: Vec::new(),
            });
            e.refs += 1;
            e.nodes.push(id);
        }
    }
    for (i, f) in blob_files.iter().enumerate() {
        usage[i].files = f.len() as u64;
    }
    let unique_bytes: u64 = by_digest.values().map(|c| c.uncompressed_size as u64).sum();
    let unique_chunks = by_digest.len() as u64;
    let mut shared: Vec<SharedChunk> = by_digest.into_values().filter(|c| c.refs > 1).collect();
    shared.sort_by_key(|c| std::cmp::Reverse(c.uncompressed_size as u64 * (c.refs as u64 - 1)));

    let mut largest: Vec<NodeId> = (0..n)
        .filter(|&i| image.nodes[i].kind == NodeKind::File)
        .collect();
    largest.sort_by_key(|&i| std::cmp::Reverse(image.nodes[i].size));
    largest.truncate(100);

    Analysis {
        subtree_size: size,
        subtree_files: files,
        blobs: usage,
        dedup: DedupStats {
            chunk_refs: refs,
            unique_chunks,
            logical_bytes: logical,
            unique_bytes,
            shared,
        },
        largest_files: largest,
        prefetch_bytes: image.prefetch.iter().map(|&p| image.nodes[p].size).sum(),
    }
}

pub fn loaded() -> Loaded {
    let img = image();
    let a = analysis(&img);
    Loaded::new(0, img, a)
}
