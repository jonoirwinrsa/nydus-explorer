use std::path::{Path, PathBuf};

use ne_loader::load_bootstrap;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn load_patched(data: &[u8]) -> anyhow::Result<usize> {
    let dir = tempfile::tempdir().unwrap();
    let path: &Path = &dir.path().join("x.boot");
    std::fs::write(path, data).unwrap();
    load_bootstrap(path).map(|i| i.nodes.len())
}

#[test]
fn huge_inode_count_does_not_abort() {
    let original = std::fs::read(fixture("ubuntu-v6.boot")).unwrap();
    for v in [1u64 << 40, 1 << 62, u64::MAX] {
        let mut data = original.clone();
        data[1040..1048].copy_from_slice(&v.to_le_bytes());
        let _ = load_patched(&data);
    }
}

#[test]
fn truncated_bootstrap_is_an_error() {
    let original = std::fs::read(fixture("ubuntu-v6.boot")).unwrap();
    for len in [0, 10, 1024, 2000, original.len() / 2] {
        assert!(load_patched(&original[..len]).is_err(), "len {len}");
    }
}

#[test]
fn random_bytes_are_an_error() {
    let mut state = 0x9e3779b97f4a7c15u64;
    let data: Vec<u8> = (0..16384)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    assert!(load_patched(&data).is_err());
}

#[test]
fn corrupted_bytes_never_panic() {
    let original = std::fs::read(fixture("ubuntu-v6.boot")).unwrap();
    for off in (1024..4096).step_by(37) {
        let mut data = original.clone();
        data[off] ^= 0xff;
        let _ = load_patched(&data);
    }
}
