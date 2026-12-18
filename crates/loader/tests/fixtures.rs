use std::collections::HashSet;
use std::path::PathBuf;

use ne_loader::load_bootstrap;
use ne_model::{Image, NodeKind, RafsVersion, Source, ROOT};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn load(name: &str) -> Image {
    load_bootstrap(&fixture(name)).unwrap()
}

fn check_invariants(img: &Image, distinct_inos: usize, nodes: usize) {
    assert_eq!(img.nodes[ROOT].kind, NodeKind::Dir);
    assert_eq!(img.nodes[ROOT].name, "");
    assert_eq!(img.nodes[ROOT].parent, None);
    assert!(!img.blobs.is_empty());
    assert!(img.chunk_size > 0);
    assert_eq!(img.manifest_layers.len(), 0);
    let distinct: HashSet<u64> = img.nodes.iter().map(|n| n.ino).collect();
    assert_eq!(distinct.len(), distinct_inos);
    assert_eq!(img.nodes.len(), nodes);
    for (i, b) in img.blobs.iter().enumerate() {
        assert_eq!(b.index as usize, i);
        assert_eq!(b.id.len(), 64);
        assert!(!b.compressor.is_empty());
    }
    for (id, n) in img.nodes.iter().enumerate() {
        if id != ROOT {
            let p = n.parent.expect("non-root has parent");
            assert!(img.nodes[p].children.contains(&id));
            assert_eq!(img.nodes[p].kind, NodeKind::Dir);
        }
        let names: Vec<&str> = n.children.iter().map(|&c| img.nodes[c].name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        if n.kind != NodeKind::Dir {
            assert!(n.children.is_empty());
        }
        if n.kind == NodeKind::File {
            let sum: u64 = n.chunks.iter().map(|c| c.uncompressed_size as u64).sum();
            assert_eq!(sum, n.size, "{}", img.path_of(id));
            for c in &n.chunks {
                assert!((c.blob_index as usize) < img.blobs.len());
                assert_eq!(c.digest.len(), 64);
                assert!(c
                    .digest
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()));
            }
            let mut off = 0;
            for c in &n.chunks {
                assert_eq!(c.file_offset, off);
                off += c.uncompressed_size as u64;
            }
        }
        if n.kind == NodeKind::Symlink {
            assert!(n.symlink_target.is_some());
        }
    }
    for &p in &img.prefetch {
        assert!(p < img.nodes.len());
    }
}

#[test]
fn alpine_v5() {
    let img = load("alpine-v5.boot");
    assert_eq!(img.rafs_version, RafsVersion::V5);
    assert_eq!(img.source, Source::File(fixture("alpine-v5.boot")));
    assert_eq!(img.blobs.len(), 1);
    assert_eq!(img.blobs[0].compressed_size, 3659093);
    assert_eq!(img.blobs[0].uncompressed_size, 5510007);
    assert_eq!(
        img.blobs[0].id,
        "12dba7d4fae4c70e1421021dd1ef3e8a1a4f1a9369074fc912a636dd2afdd640"
    );
    assert_eq!(img.prefetch, vec![ROOT]);
    check_invariants(&img, 516, 516);
    let id = img.find_path("/etc/os-release").expect("os-release");
    let n = img.node(id);
    assert!(matches!(n.kind, NodeKind::File | NodeKind::Symlink));
    let bin = img.find_path("/bin/busybox").expect("busybox");
    assert_eq!(img.node(bin).kind, NodeKind::File);
    assert!(img.node(bin).size > 100_000);
    assert!(!img.node(bin).chunks.is_empty());
    assert_eq!(img.node(bin).mode & 0o170000, 0o100000);
}

#[test]
fn alpine_symlinks_and_hardlinks() {
    let img = load("alpine-v5.boot");
    let sh = img.find_path("/bin/sh").expect("sh");
    assert_eq!(img.node(sh).kind, NodeKind::Symlink);
    assert!(img
        .node(sh)
        .symlink_target
        .as_deref()
        .unwrap()
        .contains("busybox"));
    assert_eq!(img.node(sh).mode & 0o170000, 0o120000);
}

#[test]
fn nginx_v5() {
    let img = load("nginx-v5.boot");
    assert_eq!(img.rafs_version, RafsVersion::V5);
    assert_eq!(img.blobs.len(), 6);
    assert_eq!(img.blobs[0].compressed_size, 44469834);
    assert_eq!(img.blobs[5].uncompressed_size, 4613);
    assert_eq!(img.prefetch, vec![ROOT]);
    check_invariants(&img, 6098, 6100);
    assert!(img.find_path("/usr/sbin/nginx").is_some());
    let used: HashSet<u32> = img
        .nodes
        .iter()
        .flat_map(|n| n.chunks.iter().map(|c| c.blob_index))
        .collect();
    assert!(used.len() > 1);
}

#[test]
fn ubuntu_v6() {
    let img = load("ubuntu-v6.boot");
    assert_eq!(img.rafs_version, RafsVersion::V6);
    assert_eq!(img.blobs.len(), 1);
    assert_eq!(img.blobs[0].compressed_size, 30530358);
    assert_eq!(img.blobs[0].uncompressed_size, 75284480);
    assert_eq!(img.prefetch, vec![ROOT]);
    check_invariants(&img, 3508, 3510);
    let id = img.find_path("/etc/os-release").expect("os-release");
    assert!(matches!(img.node(id).kind, NodeKind::File | NodeKind::Symlink));
    assert!(img.find_path("/bin").is_some());
}

#[test]
fn metadata_fields() {
    for name in ["alpine-v5.boot", "nginx-v5.boot", "ubuntu-v6.boot"] {
        let img = load(name);
        assert!(!img.compressor.is_empty());
        assert!(!img.digester.is_empty());
        assert!(!img.features.is_empty());
        assert_eq!(img.digester, "blake3");
        assert!(img.nodes.iter().any(|n| n.mtime > 0));
        assert!(img.nodes.iter().any(|n| n.nlink > 0));
    }
}

#[test]
fn missing_file_errors() {
    assert!(load_bootstrap(&fixture("nope.boot")).is_err());
}
