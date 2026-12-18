use std::collections::HashSet;

use egui::Color32;

use crate::theme;
use ne_model::{Image, NodeId, NodeKind, ROOT};

use crate::data::{Derived, Loaded};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Type,
    Blob,
    Dedup,
    Prefetch,
}

impl ColorMode {
    pub const ALL: [ColorMode; 4] = [
        ColorMode::Type,
        ColorMode::Blob,
        ColorMode::Dedup,
        ColorMode::Prefetch,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Type => "File type",
            ColorMode::Blob => "Blob",
            ColorMode::Dedup => "Dedup",
            ColorMode::Prefetch => "Prefetch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: NodeId,
    pub depth: usize,
}

pub fn mode_string(mode: u32, kind: NodeKind) -> String {
    let t = match kind {
        NodeKind::Dir => 'd',
        NodeKind::File => '-',
        NodeKind::Symlink => 'l',
        NodeKind::Other => '?',
    };
    let bit = |m: u32, c: char| if mode & m != 0 { c } else { '-' };
    let exec = |x: u32, special: u32, lower: char, upper: char| match (mode & x != 0, mode & special != 0) {
        (true, true) => lower,
        (false, true) => upper,
        (true, false) => 'x',
        (false, false) => '-',
    };
    let mut s = String::with_capacity(10);
    s.push(t);
    s.push(bit(0o400, 'r'));
    s.push(bit(0o200, 'w'));
    s.push(exec(0o100, 0o4000, 's', 'S'));
    s.push(bit(0o040, 'r'));
    s.push(bit(0o020, 'w'));
    s.push(exec(0o010, 0o2000, 's', 'S'));
    s.push(bit(0o004, 'r'));
    s.push(bit(0o002, 'w'));
    s.push(exec(0o001, 0o1000, 't', 'T'));
    s
}

pub fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    format!("{v:.1} {}", UNITS[u])
}

pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn short_digest(d: &str) -> String {
    let d = d.strip_prefix("sha256:").unwrap_or(d);
    d.chars().take(12).collect()
}

pub fn format_mtime(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

pub fn breadcrumb(image: &Image, dir: NodeId) -> Vec<(NodeId, String)> {
    let mut chain = Vec::new();
    let mut cur = Some(dir);
    while let Some(i) = cur {
        chain.push(i);
        cur = image.nodes[i].parent;
    }
    chain.reverse();
    chain
        .into_iter()
        .map(|i| {
            let name = if i == ROOT {
                "/".to_string()
            } else {
                image.nodes[i].name.clone()
            };
            (i, name)
        })
        .collect()
}

pub fn parent_dir(image: &Image, dir: NodeId) -> Option<NodeId> {
    image.nodes[dir].parent
}

pub fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i + 1..],
        _ => "",
    }
}

fn hash_str(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h ^ (h >> 15)
}

pub fn ext_index(ext: &str) -> usize {
    hash_str(ext) as usize % (theme::ACCENTS.len() * 3)
}

pub fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

pub fn text_on(fill: Color32) -> Color32 {
    if luminance(fill) > 0.4 {
        theme::BG
    } else {
        theme::WHITE
    }
}

pub fn node_color(mode: ColorMode, image: &Image, d: &Derived, id: NodeId) -> Color32 {
    let node = &image.nodes[id];
    if node.kind == NodeKind::Dir {
        return theme::DIR;
    }
    match mode {
        ColorMode::Type => {
            let ext = extension(&node.name);
            match node.kind {
                NodeKind::Symlink => theme::faint(theme::CYAN),
                _ if ext.is_empty() => {
                    theme::mix(theme::TILE_UNIQUE, theme::accent(ext_index(&node.name)), 0.35)
                }
                _ => theme::accent(ext_index(&ext.to_ascii_lowercase())),
            }
        }
        ColorMode::Blob => match d.dominant_blob[id] {
            Some(b) => theme::accent(b as usize),
            None => theme::TILE_DIM,
        },
        ColorMode::Dedup => {
            let f = d.shared_frac[id];
            if f > 0.0 {
                theme::mix(theme::faint(theme::BRIGHT_YELLOW), theme::BRIGHT_YELLOW, f)
            } else {
                theme::TILE_UNIQUE
            }
        }
        ColorMode::Prefetch => {
            if d.prefetched[id] {
                theme::OK
            } else {
                theme::TILE_DIM
            }
        }
    }
}

pub fn flatten_tree(sorted_children: &[Vec<NodeId>], expanded: &HashSet<NodeId>, root: NodeId) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut stack: Vec<(NodeId, usize)> = sorted_children[root].iter().rev().map(|&c| (c, 0)).collect();
    while let Some((id, depth)) = stack.pop() {
        rows.push(Row { id, depth });
        if expanded.contains(&id) {
            stack.extend(sorted_children[id].iter().rev().map(|&c| (c, depth + 1)));
        }
    }
    rows
}

pub fn search_paths(loaded: &Loaded, query: &str, limit: usize) -> Vec<NodeId> {
    let q = query.to_lowercase();
    let mut out = Vec::new();
    if q.is_empty() {
        return out;
    }
    let image = &loaded.image;
    let mut stack: Vec<(NodeId, String)> = vec![(ROOT, String::new())];
    while let Some((id, path)) = stack.pop() {
        if id != ROOT && path.to_lowercase().contains(&q) {
            out.push(id);
            if out.len() >= limit {
                break;
            }
        }
        for &c in loaded.derived.sorted_children[id].iter().rev() {
            stack.push((c, format!("{path}/{}", image.nodes[c].name)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn mode_strings() {
        assert_eq!(mode_string(0o755, NodeKind::Dir), "drwxr-xr-x");
        assert_eq!(mode_string(0o644, NodeKind::File), "-rw-r--r--");
        assert_eq!(mode_string(0o4755, NodeKind::File), "-rwsr-xr-x");
        assert_eq!(mode_string(0o1777, NodeKind::Dir), "drwxrwxrwt");
        assert_eq!(mode_string(0o777, NodeKind::Symlink), "lrwxrwxrwx");
        assert_eq!(mode_string(0o2644, NodeKind::File), "-rw-r-Sr--");
    }

    #[test]
    fn bytes_and_counts() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_count(1234567), "1,234,567");
        assert_eq!(format_count(12), "12");
    }

    #[test]
    fn digests() {
        assert_eq!(short_digest("sha256:abcdef0123456789ffff"), "abcdef012345");
        assert_eq!(short_digest("abc"), "abc");
    }

    #[test]
    fn mtime() {
        assert_eq!(format_mtime(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_mtime(1_700_000_000), "2023-11-14 22:13:20 UTC");
        assert_eq!(format_mtime(951_782_400), "2000-02-29 00:00:00 UTC");
    }

    #[test]
    fn breadcrumbs_and_navigation() {
        let l = demo::loaded();
        let id = l.image.find_path("/usr/lib").unwrap();
        let crumbs = breadcrumb(&l.image, id);
        let names: Vec<_> = crumbs.iter().map(|c| c.1.as_str()).collect();
        assert_eq!(names, ["/", "usr", "lib"]);
        assert_eq!(crumbs[0].0, ROOT);
        assert_eq!(parent_dir(&l.image, id), l.image.find_path("/usr"));
        assert_eq!(parent_dir(&l.image, ROOT), None);
    }

    #[test]
    fn extensions() {
        assert_eq!(extension("a.tar.gz"), "gz");
        assert_eq!(extension(".bashrc"), "");
        assert_eq!(extension("Makefile"), "");
        assert_eq!(extension("x."), "");
    }

    #[test]
    fn tile_text_is_readable() {
        for c in theme::ACCENTS
            .iter()
            .copied()
            .chain([theme::DIR, theme::TILE_DIM, theme::TILE_UNIQUE])
        {
            let t = text_on(c);
            let (hi, lo) = (luminance(c).max(luminance(t)), luminance(c).min(luminance(t)));
            assert!(hi - lo > 0.3, "{c:?} vs {t:?}");
        }
        assert_eq!(text_on(theme::BRIGHT_YELLOW), theme::BG);
        assert_eq!(text_on(theme::DIR), theme::WHITE);
    }

    #[test]
    fn color_modes() {
        let l = demo::loaded();
        let (img, d) = (&l.image, &l.derived);
        let dir = l.image.find_path("/usr").unwrap();
        assert_eq!(node_color(ColorMode::Type, img, d, dir), theme::DIR);
        let a = l.image.find_path("/app/main.py").unwrap();
        let b = l.image.find_path("/app/util.py").unwrap();
        let so = l.image.find_path("/usr/lib/libc.so").unwrap();
        assert_eq!(
            node_color(ColorMode::Type, img, d, a),
            node_color(ColorMode::Type, img, d, b)
        );
        assert_ne!(
            node_color(ColorMode::Type, img, d, a),
            node_color(ColorMode::Type, img, d, so)
        );

        let pre = l.image.prefetch[0];
        let non = l.image.find_path("/etc/hostname").unwrap();
        assert!(!l.derived.prefetched[non]);
        assert!(
            luminance(node_color(ColorMode::Prefetch, img, d, pre))
                > luminance(node_color(ColorMode::Prefetch, img, d, non))
        );

        let shared = l.image.find_path("/opt/models/a.safetensors").unwrap();
        let uniq = l.image.find_path("/opt/models/unique.bin").unwrap();
        assert!(l.derived.shared_frac[shared] > 0.0);
        assert_eq!(l.derived.shared_frac[uniq], 0.0);
        assert!(
            luminance(node_color(ColorMode::Dedup, img, d, shared))
                > luminance(node_color(ColorMode::Dedup, img, d, uniq))
        );

        assert!(l.derived.dominant_blob[shared].is_some());
        assert_ne!(
            node_color(ColorMode::Blob, img, d, shared),
            node_color(ColorMode::Blob, img, d, so)
        );
    }

    #[test]
    fn flatten_respects_expansion_and_sort() {
        let l = demo::loaded();
        let mut expanded = HashSet::new();
        let top = flatten_tree(&l.derived.sorted_children, &expanded, ROOT);
        assert_eq!(top.len(), l.image.nodes[ROOT].children.len());
        assert!(top.iter().all(|r| r.depth == 0));
        let sizes: Vec<_> = top.iter().map(|r| l.size(r.id)).collect();
        assert!(sizes.windows(2).all(|w| w[0] >= w[1]));

        let usr = l.image.find_path("/usr").unwrap();
        expanded.insert(usr);
        let rows = flatten_tree(&l.derived.sorted_children, &expanded, ROOT);
        assert_eq!(rows.len(), top.len() + l.image.nodes[usr].children.len());
        let pos = rows.iter().position(|r| r.id == usr).unwrap();
        assert_eq!(rows[pos + 1].depth, 1);
        assert_eq!(l.image.nodes[rows[pos + 1].id].parent, Some(usr));
    }

    #[test]
    fn search_matches_paths_flat() {
        let l = demo::loaded();
        let hits = search_paths(&l, "SAFETENSORS", 100);
        assert!(!hits.is_empty());
        for h in &hits {
            assert!(l.image.path_of(*h).to_lowercase().contains("safetensors"));
        }
        let by_dir = search_paths(&l, "opt/models", 1000);
        assert!(by_dir.len() > hits.len());
        assert!(search_paths(&l, "", 10).is_empty());
        assert_eq!(search_paths(&l, "/", 3).len(), 3);
    }

    #[test]
    fn derived_aggregates() {
        let l = demo::loaded();
        let total_chunks: u64 = l.image.nodes.iter().map(|n| n.chunks.len() as u64).sum();
        assert_eq!(l.derived.subtree_chunks[ROOT], total_chunks);
        assert_eq!(
            l.derived.compressed_total,
            l.image.blobs.iter().map(|b| b.compressed_size).sum::<u64>()
        );
        assert_eq!(
            l.analysis.subtree_size[ROOT],
            l.image.nodes.iter().map(|n| n.size).sum::<u64>()
        );
    }
}
