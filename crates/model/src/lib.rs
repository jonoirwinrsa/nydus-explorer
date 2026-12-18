use std::path::PathBuf;

pub type NodeId = usize;

pub const ROOT: NodeId = 0;

const MAX_LINK_HOPS: u32 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymlinkError {
    NotFound(String),
    Outside(String),
    TooManyLinks,
    Broken,
}

impl std::fmt::Display for SymlinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SymlinkError::NotFound(t) => write!(
                f,
                "This symlink points to {t}, which does not exist in this image."
            ),
            SymlinkError::Outside(t) => {
                write!(f, "This symlink points to {t}, which is outside this image.")
            }
            SymlinkError::TooManyLinks => {
                write!(f, "This symlink chain is too long or loops back on itself.")
            }
            SymlinkError::Broken => write!(f, "This symlink has no target."),
        }
    }
}

impl std::error::Error for SymlinkError {}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

#[derive(Debug, Clone)]
pub struct Image {
    pub source: Source,
    pub rafs_version: RafsVersion,
    pub features: Vec<String>,
    pub compressor: String,
    pub digester: String,
    pub chunk_size: u32,
    /// Arena of filesystem entries; `nodes[ROOT]` is `/`.
    pub nodes: Vec<Node>,
    pub blobs: Vec<Blob>,
    /// Files named in the bootstrap's prefetch table, in table order.
    pub prefetch: Vec<NodeId>,
    /// Layers from the registry manifest; empty when loaded from a local file.
    pub manifest_layers: Vec<LayerInfo>,
    /// Build step that produced each blob, indexed like `blobs`; empty when unknown.
    pub blob_history: Vec<LayerHistory>,
    /// Where `blob_history` came from, e.g. the image's own config or the image it was converted from.
    pub history_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerHistory {
    pub created_by: String,
    pub created: Option<String>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    Registry {
        reference: String,
        manifest_digest: String,
        platform: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RafsVersion {
    V5,
    V6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Dir,
    File,
    Symlink,
    Other,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub kind: NodeKind,
    /// File size in bytes (0 for directories).
    pub size: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: u64,
    pub ino: u64,
    pub nlink: u32,
    pub symlink_target: Option<String>,
    pub chunks: Vec<Chunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Hex digest of the uncompressed chunk data.
    pub digest: String,
    /// Index into `Image::blobs`.
    pub blob_index: u32,
    pub compressed_offset: u64,
    pub compressed_size: u32,
    pub uncompressed_offset: u64,
    pub uncompressed_size: u32,
    pub file_offset: u64,
    /// False when the chunk is stored raw in the blob.
    pub compressed: bool,
}

#[derive(Debug, Clone)]
pub struct Blob {
    pub index: u32,
    pub id: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub chunk_count: u32,
    pub compressor: String,
}

#[derive(Debug, Clone)]
pub struct LayerInfo {
    pub digest: String,
    pub media_type: String,
    pub size: u64,
    pub is_bootstrap: bool,
}

impl Image {
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn path_of(&self, id: NodeId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(id);
        while let Some(i) = cur {
            if i != ROOT {
                parts.push(self.nodes[i].name.as_str());
            }
            cur = self.nodes[i].parent;
        }
        parts.reverse();
        format!("/{}", parts.join("/"))
    }

    pub fn find_path(&self, path: &str) -> Option<NodeId> {
        let mut cur = ROOT;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            cur = *self.nodes[cur]
                .children
                .iter()
                .find(|&&c| self.nodes[c].name == part)?;
        }
        Some(cur)
    }

    pub fn resolve_symlink(&self, id: NodeId) -> Result<NodeId, SymlinkError> {
        let mut hops = 0;
        self.follow(id, &mut hops)
    }

    fn follow(&self, id: NodeId, hops: &mut u32) -> Result<NodeId, SymlinkError> {
        let node = &self.nodes[id];
        if node.kind != NodeKind::Symlink {
            return Ok(id);
        }
        *hops += 1;
        if *hops > MAX_LINK_HOPS {
            return Err(SymlinkError::TooManyLinks);
        }
        let target = node
            .symlink_target
            .as_deref()
            .filter(|t| !t.is_empty())
            .ok_or(SymlinkError::Broken)?;
        let mut dir = if target.starts_with('/') {
            ROOT
        } else {
            node.parent.unwrap_or(ROOT)
        };
        for part in target.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    dir = match self.nodes[dir].parent {
                        Some(p) if dir != ROOT => p,
                        _ => return Err(SymlinkError::Outside(target.to_string())),
                    };
                }
                name => {
                    if self.nodes[dir].kind != NodeKind::Dir {
                        return Err(SymlinkError::NotFound(target.to_string()));
                    }
                    let child = self.nodes[dir]
                        .children
                        .iter()
                        .copied()
                        .find(|&c| self.nodes[c].name == name)
                        .ok_or_else(|| SymlinkError::NotFound(target.to_string()))?;
                    dir = self.follow(child, hops)?;
                }
            }
        }
        Ok(dir)
    }

    pub fn title(&self) -> String {
        match &self.source {
            Source::File(p) => p.display().to_string(),
            Source::Registry { reference, .. } => reference.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(name: &str, parent: Option<NodeId>, kind: NodeKind, target: Option<&str>) -> Node {
        Node {
            name: name.into(),
            parent,
            children: vec![],
            kind,
            size: 0,
            mode: 0,
            uid: 0,
            gid: 0,
            mtime: 0,
            ino: 0,
            nlink: 1,
            symlink_target: target.map(String::from),
            chunks: vec![],
        }
    }

    fn tree(entries: &[(&str, NodeKind, Option<&str>)]) -> Image {
        let mut img = Image {
            source: Source::File("x".into()),
            rafs_version: RafsVersion::V6,
            features: vec![],
            compressor: String::new(),
            digester: String::new(),
            chunk_size: 0,
            nodes: vec![blank("", None, NodeKind::Dir, None)],
            blobs: vec![],
            prefetch: vec![],
            manifest_layers: vec![],
            blob_history: vec![],
            history_source: None,
        };
        for (path, kind, target) in entries {
            let mut parent = ROOT;
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            for (i, part) in parts.iter().enumerate() {
                let last = i == parts.len() - 1;
                let existing = img.nodes[parent]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| img.nodes[c].name == *part);
                parent = match existing {
                    Some(c) => c,
                    None => {
                        let n = blank(
                            part,
                            Some(parent),
                            if last { *kind } else { NodeKind::Dir },
                            if last { *target } else { None },
                        );
                        let id = img.nodes.len();
                        img.nodes.push(n);
                        img.nodes[parent].children.push(id);
                        id
                    }
                };
            }
        }
        img
    }

    fn resolve(img: &Image, path: &str) -> Result<String, SymlinkError> {
        img.resolve_symlink(img.find_path(path).unwrap())
            .map(|id| img.path_of(id))
    }

    #[test]
    fn resolves_relative_and_absolute_links() {
        let img = tree(&[
            ("etc/os-release", NodeKind::Symlink, Some("../usr/lib/os-release")),
            ("usr/lib/os-release", NodeKind::File, None),
            ("etc/abs", NodeKind::Symlink, Some("/usr/lib/os-release")),
            ("etc/same", NodeKind::Symlink, Some("./sibling")),
            ("etc/sibling", NodeKind::File, None),
        ]);
        assert_eq!(resolve(&img, "etc/os-release").unwrap(), "/usr/lib/os-release");
        assert_eq!(resolve(&img, "etc/abs").unwrap(), "/usr/lib/os-release");
        assert_eq!(resolve(&img, "etc/same").unwrap(), "/etc/sibling");
    }

    #[test]
    fn follows_chains_and_directory_links() {
        let img = tree(&[
            ("a", NodeKind::Symlink, Some("b")),
            ("b", NodeKind::Symlink, Some("lib/real")),
            ("lib", NodeKind::Symlink, Some("usr/lib")),
            ("usr/lib/real", NodeKind::File, None),
        ]);
        assert_eq!(resolve(&img, "a").unwrap(), "/usr/lib/real");
    }

    #[test]
    fn dangling_outside_and_looping_links_are_reported() {
        let img = tree(&[
            ("gone", NodeKind::Symlink, Some("nowhere")),
            ("out", NodeKind::Symlink, Some("../../etc/passwd")),
            ("x", NodeKind::Symlink, Some("y")),
            ("y", NodeKind::Symlink, Some("x")),
            ("empty", NodeKind::Symlink, None),
        ]);
        assert_eq!(
            resolve(&img, "gone"),
            Err(SymlinkError::NotFound("nowhere".into()))
        );
        assert_eq!(
            resolve(&img, "out"),
            Err(SymlinkError::Outside("../../etc/passwd".into()))
        );
        assert_eq!(resolve(&img, "x"), Err(SymlinkError::TooManyLinks));
        assert_eq!(resolve(&img, "empty"), Err(SymlinkError::Broken));
    }

    #[test]
    fn non_symlinks_resolve_to_themselves() {
        let img = tree(&[("f", NodeKind::File, None)]);
        assert_eq!(resolve(&img, "f").unwrap(), "/f");
    }

    #[test]
    fn hex_encodes_lowercase() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
        assert_eq!(hex(&[]), "");
    }
}
