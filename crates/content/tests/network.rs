use ne_content::{read_file, BlobSource};
use ne_model::Image;

struct Remote(ne_registry::BlobReader);

impl BlobSource for Remote {
    fn read(&self, blob_id: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
        self.0.read_range(blob_id, offset, len)
    }
}

fn open(reference: &str, platform: &str) -> (Image, Remote, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let fetched = ne_registry::fetch_bootstrap(reference, platform, dir.path()).unwrap();
    let image = ne_loader::load_bootstrap(&fetched.bootstrap_path).unwrap();
    let remote = Remote(ne_registry::BlobReader::connect(reference).unwrap());
    (image, remote, dir)
}

fn read(image: &Image, remote: &Remote, path: &str, limit: Option<u64>) -> ne_content::FileContent {
    let mut path = path.to_string();
    let mut node = image.find_path(&path).unwrap_or_else(|| panic!("{path} missing"));
    while let Some(target) = image.node(node).symlink_target.clone() {
        let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let joined = if target.starts_with('/') {
            target
        } else {
            format!("{dir}/{target}")
        };
        let mut parts: Vec<&str> = Vec::new();
        for p in joined.split('/').filter(|p| !p.is_empty() && *p != ".") {
            if p == ".." {
                parts.pop();
            } else {
                parts.push(p);
            }
        }
        path = format!("/{}", parts.join("/"));
        node = image.find_path(&path).unwrap_or_else(|| panic!("{path} missing"));
    }
    read_file(image, node, remote, limit).unwrap()
}

#[test]
#[ignore]
fn nginx_lz4_files() {
    let (image, remote, _dir) = open(
        "ghcr.io/dragonflyoss/image-service/nginx:nydus-latest",
        "linux/amd64",
    );

    let os = read(&image, &remote, "/etc/os-release", None);
    assert!(!os.truncated);
    assert!(String::from_utf8_lossy(&os.bytes).contains("Debian"));

    let entry = read(&image, &remote, "/docker-entrypoint.sh", None);
    assert!(entry.bytes.starts_with(b"#!/bin/sh"));

    let bin = read(&image, &remote, "/usr/sbin/nginx", Some(512 * 1024));
    assert!(bin.truncated);
    assert_eq!(bin.bytes.len(), 512 * 1024);
    assert!(bin.bytes.starts_with(b"\x7fELF"));
}

#[test]
#[ignore]
fn ubuntu_zstd_v6_file() {
    let (image, remote, _dir) = open(
        "ghcr.io/dragonflyoss/image-service/ubuntu:nydus-nightly-v6",
        "linux/arm64",
    );
    let os = read(&image, &remote, "/etc/os-release", None);
    assert!(String::from_utf8_lossy(&os.bytes).contains("Ubuntu"));
}
