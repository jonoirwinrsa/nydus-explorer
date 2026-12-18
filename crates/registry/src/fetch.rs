use anyhow::{anyhow, bail, Context, Result};
use ne_model::{LayerHistory, LayerInfo};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::client::Client;
use crate::digest::{sha256_digest, verify_digest};
use crate::history;
use crate::manifest::{find_bootstrap, select_platform, Document, ACCEPT};
use crate::reference::Reference;

const BOOTSTRAP_ENTRY: &str = "image/image.boot";
const MAX_CONFIG_BLOB: u64 = 16 * 1024 * 1024;
const MAX_BOOTSTRAP_BLOB: u64 = 512 * 1024 * 1024;
const MAX_BOOTSTRAP_ENTRY: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Fetched {
    pub reference: String,
    pub manifest_digest: String,
    pub platform: String,
    pub bootstrap_path: PathBuf,
    pub layers: Vec<LayerInfo>,
    pub blob_history: Vec<LayerHistory>,
    pub history_source: Option<String>,
}

fn extract_bootstrap(blob: impl Read, dest: &Path, max_entry: u64) -> Result<()> {
    let gz = flate2::read::GzDecoder::new(blob);
    let mut archive = tar::Archive::new(gz);
    for entry in archive.entries().context("bootstrap layer is not a valid tar")? {
        let entry = entry?;
        let path = entry.path()?.to_string_lossy().into_owned();
        if path.strip_prefix("./").unwrap_or(&path) != BOOTSTRAP_ENTRY {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            bail!("{BOOTSTRAP_ENTRY} in the bootstrap layer is not a regular file");
        }
        if entry.size() > max_entry {
            bail!(
                "{BOOTSTRAP_ENTRY} is {} bytes, larger than the {max_entry} byte limit",
                entry.size()
            );
        }
        let mut out = std::fs::File::create(dest).with_context(|| format!("creating {}", dest.display()))?;
        let copied = std::io::copy(&mut entry.take(max_entry), &mut out);
        if let Err(e) = copied {
            let _ = std::fs::remove_file(dest);
            return Err(anyhow!(e).context(format!("writing {}", dest.display())));
        }
        return Ok(());
    }
    bail!("bootstrap layer does not contain {BOOTSTRAP_ENTRY}")
}

fn fetch_manifest(
    client: &mut Client,
    reference: &str,
    expected_digest: Option<&str>,
    platform: &str,
) -> Result<(Vec<u8>, Document)> {
    let mut bytes = client.manifest(reference, ACCEPT)?;
    if let Some(expected) = expected_digest {
        verify_digest(&bytes, expected).context("manifest does not match the pinned digest")?;
    }
    let mut doc = Document::parse(&bytes)?;
    if doc.is_index() {
        let chosen = select_platform(&doc.manifests, platform)?.clone();
        bytes = client.manifest(&chosen.digest, ACCEPT)?;
        verify_digest(&bytes, &chosen.digest).context("platform manifest does not match the index")?;
        doc = Document::parse(&bytes)?;
        if doc.is_index() {
            bail!("nested image index for {platform} is not supported");
        }
    }
    Ok((bytes, doc))
}

/// Resolves `reference` (e.g. `ghcr.io/org/img:tag`) for `platform` (e.g. `linux/arm64`),
/// downloads the Nydus bootstrap layer and extracts `image/image.boot` into `dest_dir`.
pub fn fetch_bootstrap(reference: &str, platform: &str, dest_dir: &Path) -> Result<Fetched> {
    crate::manifest::parse_platform(platform)?;
    let parsed = Reference::parse(reference)?;
    let mut client = Client::new(&parsed);

    let (bytes, doc) = fetch_manifest(
        &mut client,
        parsed.manifest_ref(),
        parsed.digest.as_deref(),
        platform,
    )?;
    let manifest_digest = sha256_digest(&bytes);
    let boot_idx = find_bootstrap(&doc.layers)?;
    let boot = &doc.layers[boot_idx];

    let mut blob = tempfile::tempfile().context("creating temporary file for the bootstrap layer")?;
    let actual = client.blob_to_writer(&boot.digest, MAX_BOOTSTRAP_BLOB, &mut blob)?;
    if actual != boot.digest {
        bail!(
            "bootstrap blob digest mismatch: expected {}, got {actual}",
            boot.digest
        );
    }
    blob.seek(SeekFrom::Start(0))?;

    std::fs::create_dir_all(dest_dir).with_context(|| format!("creating {}", dest_dir.display()))?;
    let hex = manifest_digest
        .strip_prefix("sha256:")
        .ok_or_else(|| anyhow!("bad digest"))?;
    let bootstrap_path = dest_dir.join(format!("{hex}.boot"));
    extract_bootstrap(BufReader::new(blob), &bootstrap_path, MAX_BOOTSTRAP_ENTRY)?;

    let layers: Vec<LayerInfo> = doc
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| LayerInfo {
            digest: l.digest.clone(),
            media_type: l.media_type.clone(),
            size: l.size,
            is_bootstrap: i == boot_idx,
        })
        .collect();

    let blob_count = layers.iter().filter(|l| !l.is_bootstrap).count();
    let (blob_history, history_source) =
        resolve_history(&mut client, &parsed.registry, &doc, platform, blob_count).unwrap_or_default();

    Ok(Fetched {
        reference: reference.to_string(),
        manifest_digest,
        platform: platform.to_string(),
        bootstrap_path,
        layers,
        blob_history,
        history_source,
    })
}

fn fetch_config_steps(client: &mut Client, doc: &Document) -> Option<Vec<LayerHistory>> {
    let config = doc.config.as_ref()?;
    let bytes = client.blob(&config.digest, MAX_CONFIG_BLOB).ok()?;
    verify_digest(&bytes, &config.digest).ok()?;
    Some(history::layer_steps(&bytes))
}

fn resolve_history(
    client: &mut Client,
    image_registry: &str,
    doc: &Document,
    platform: &str,
    blob_count: usize,
) -> Option<(Vec<LayerHistory>, Option<String>)> {
    if let Some(steps) =
        fetch_config_steps(client, doc).and_then(|steps| history::map_to_blobs(steps, blob_count, true))
    {
        return Some((steps, Some("image config".to_string())));
    }
    let (source_ref, source_digest) = history::source_annotation(&doc.annotations)?;
    let parsed = history::source_reference(&source_ref, &source_digest).ok()?;
    if !history::source_allowed(image_registry, &parsed) {
        return None;
    }
    let mut source = Client::new(&parsed);
    let (_, source_doc) = fetch_manifest(
        &mut source,
        parsed.manifest_ref(),
        parsed.digest.as_deref(),
        platform,
    )
    .ok()?;
    let steps = history::map_to_blobs(fetch_config_steps(&mut source, &source_doc)?, blob_count, false)?;
    Some((steps, Some(history::source_label(&source_ref, &source_digest))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::BOOTSTRAP_ANNOTATION;
    use crate::testutil::{Response, TestServer};
    use std::collections::HashMap;
    use std::io::{Cursor, Write};
    use tar::EntryType;

    fn targz_entries(entries: &[(&str, EntryType, &[u8], Option<&str>)]) -> Vec<u8> {
        let mut tar_bytes = Vec::new();
        {
            let mut b = tar::Builder::new(&mut tar_bytes);
            for (name, ty, data, link) in entries {
                let mut h = tar::Header::new_gnu();
                h.set_entry_type(*ty);
                h.set_size(data.len() as u64);
                h.set_mode(0o644);
                if let Some(l) = link {
                    h.set_link_name(l).unwrap();
                }
                h.set_cksum();
                b.append_data(&mut h, name, *data).unwrap();
            }
            b.finish().unwrap();
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&tar_bytes).unwrap();
        gz.finish().unwrap()
    }

    fn targz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let entries: Vec<_> = entries
            .iter()
            .map(|(n, d)| (*n, EntryType::Regular, *d, None))
            .collect();
        targz_entries(&entries)
    }

    fn extract(blob: Vec<u8>, max: u64) -> (Result<()>, tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("a.boot");
        let r = extract_bootstrap(Cursor::new(blob), &out, max);
        (r, dir, out)
    }

    #[test]
    fn extracts_image_boot() {
        let blob = targz(&[
            ("image/image.blob.meta", b"x"),
            ("image/image.boot", b"RAFS-DATA"),
        ]);
        let (r, _dir, out) = extract(blob, 1024);
        r.unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"RAFS-DATA");
    }

    #[test]
    fn dot_slash_prefix_is_accepted() {
        let (r, _dir, out) = extract(targz(&[("./image/image.boot", b"RAFS")]), 1024);
        r.unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"RAFS");
    }

    #[test]
    fn missing_entry_is_error() {
        let (r, _dir, out) = extract(targz(&[("other", b"x")]), 1024);
        assert!(r.is_err());
        assert!(!out.exists());
    }

    #[test]
    fn oversized_entry_is_rejected_before_writing() {
        let bomb = vec![0u8; 1024 * 1024];
        let blob = targz(&[("image/image.boot", &bomb)]);
        assert!(blob.len() < 10 * 1024, "bomb should compress well");
        let (r, _dir, out) = extract(blob, 4096);
        let err = r.unwrap_err().to_string();
        assert!(err.contains("larger than"), "{err}");
        assert!(!out.exists());
    }

    #[test]
    fn entry_at_the_limit_is_accepted() {
        let (r, _dir, _) = extract(targz(&[("image/image.boot", &[7u8; 64])]), 64);
        r.unwrap();
    }

    #[test]
    fn symlink_and_hardlink_entries_are_rejected() {
        for ty in [EntryType::Symlink, EntryType::Link] {
            let blob = targz_entries(&[("image/image.boot", ty, b"", Some("/etc/passwd"))]);
            let (r, _dir, out) = extract(blob, 1024);
            let err = r.unwrap_err().to_string();
            assert!(err.contains("not a regular file"), "{ty:?}: {err}");
            assert!(!out.exists());
        }
    }

    #[test]
    fn non_gzip_blob_is_error() {
        let (r, _dir, _) = extract(b"not a tarball".to_vec(), 1024);
        assert!(r.is_err());
    }

    struct Image {
        manifest_digest: String,
        reference: String,
        _server: TestServer,
    }

    fn json_manifest(boot_digest: &str, config_digest: &str, extra: &str) -> Vec<u8> {
        format!(
            r#"{{"schemaVersion":2,"config":{{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"{config_digest}","size":1}},
            "layers":[
              {{"mediaType":"application/vnd.oci.image.layer.nydus.blob.v1","digest":"sha256:{}","size":10}},
              {{"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"{boot_digest}","size":1,"annotations":{{"{BOOTSTRAP_ANNOTATION}":"true"}}}}
            ]{extra}}}"#,
            "ab".repeat(32)
        )
        .into_bytes()
    }

    struct Setup {
        boot_blob: Vec<u8>,
        boot_digest_override: Option<String>,
        config: Vec<u8>,
        config_digest_override: Option<String>,
        manifest_extra: String,
        pin: PinMode,
    }

    enum PinMode {
        None,
        Correct,
        Wrong,
    }

    impl Default for Setup {
        fn default() -> Self {
            Self {
                boot_blob: targz(&[("image/image.boot", b"RAFS-DATA")]),
                boot_digest_override: None,
                config: br#"{"history":[{"created_by":"ADD file"},{"created_by":"Nydus Converter"}]}"#
                    .to_vec(),
                config_digest_override: None,
                manifest_extra: String::new(),
                pin: PinMode::None,
            }
        }
    }

    fn serve(setup: Setup) -> Image {
        let boot_digest = setup
            .boot_digest_override
            .clone()
            .unwrap_or_else(|| sha256_digest(&setup.boot_blob));
        let config_digest = setup
            .config_digest_override
            .clone()
            .unwrap_or_else(|| sha256_digest(&setup.config));
        let manifest = json_manifest(&boot_digest, &config_digest, &setup.manifest_extra);
        let manifest_digest = sha256_digest(&manifest);
        let mut files = HashMap::new();
        files.insert("/v2/repo/img/manifests/tag".to_string(), manifest.clone());
        files.insert(format!("/v2/repo/img/manifests/{manifest_digest}"), manifest);
        files.insert(
            format!("/v2/repo/img/blobs/{boot_digest}"),
            setup.boot_blob.clone(),
        );
        files.insert(
            format!("/v2/repo/img/blobs/{config_digest}"),
            setup.config.clone(),
        );
        if matches!(setup.pin, PinMode::Wrong) {
            let body = files["/v2/repo/img/manifests/tag"].clone();
            files.insert(format!("/v2/repo/img/manifests/sha256:{}", "00".repeat(32)), body);
        }
        let served = files;
        let server = TestServer::start(move |req| match served.get(&req.path) {
            Some(body) => Response::new(200, body.clone()),
            None => Response::new(404, "missing"),
        });
        let reference = match setup.pin {
            PinMode::None => server.reference(),
            PinMode::Correct => format!("{}/repo/img@{manifest_digest}", server.registry),
            PinMode::Wrong => format!("{}/repo/img@sha256:{}", server.registry, "00".repeat(32)),
        };
        Image {
            manifest_digest,
            reference,
            _server: server,
        }
    }

    fn fetch(image: &Image) -> Result<Fetched> {
        let dir = tempfile::tempdir().unwrap();
        let f = fetch_bootstrap(&image.reference, "linux/arm64", dir.path());
        if let Ok(f) = &f {
            assert_eq!(std::fs::read(&f.bootstrap_path).unwrap(), b"RAFS-DATA");
        }
        f
    }

    #[test]
    fn fetches_bootstrap_layers_and_history() {
        let image = serve(Setup::default());
        let f = fetch(&image).unwrap();
        assert_eq!(f.manifest_digest, image.manifest_digest);
        assert_eq!(f.layers.len(), 2);
        assert!(f.layers[1].is_bootstrap && !f.layers[0].is_bootstrap);
        assert_eq!(f.blob_history.len(), 1);
        assert_eq!(f.blob_history[0].created_by, "ADD file");
        assert_eq!(f.history_source.as_deref(), Some("image config"));
    }

    #[test]
    fn pinned_digest_that_matches_is_accepted() {
        let image = serve(Setup {
            pin: PinMode::Correct,
            ..Setup::default()
        });
        fetch(&image).unwrap();
    }

    #[test]
    fn pinned_digest_mismatch_is_rejected() {
        let image = serve(Setup {
            pin: PinMode::Wrong,
            ..Setup::default()
        });
        let err = format!("{:#}", fetch(&image).unwrap_err());
        assert!(err.contains("pinned digest"), "{err}");
    }

    #[test]
    fn bootstrap_blob_digest_mismatch_is_rejected() {
        let wrong = format!("sha256:{}", "11".repeat(32));
        let image = serve(Setup {
            boot_digest_override: Some(wrong),
            ..Setup::default()
        });
        let err = format!("{:#}", fetch(&image).unwrap_err());
        assert!(err.contains("digest mismatch"), "{err}");
    }

    #[test]
    fn config_digest_mismatch_skips_history() {
        let wrong = format!("sha256:{}", "22".repeat(32));
        let image = serve(Setup {
            config_digest_override: Some(wrong),
            ..Setup::default()
        });
        let f = fetch(&image).unwrap();
        assert!(f.blob_history.is_empty());
        assert!(f.history_source.is_none());
    }

    #[test]
    fn source_annotation_on_foreign_host_is_not_followed() {
        let extra = r#","annotations":{"nydus.trace.source-reference":"169.254.169.254/evil/base:1","nydus.trace.source-digest":"sha256:ff"}"#;
        let image = serve(Setup {
            config: br#"{"history":[]}"#.to_vec(),
            manifest_extra: extra.to_string(),
            ..Setup::default()
        });
        let f = fetch(&image).unwrap();
        assert!(f.blob_history.is_empty());
        assert!(f.history_source.is_none());
    }

    #[test]
    #[ignore]
    fn fetches_real_nydus_bootstrap() {
        let dir = tempfile::tempdir().unwrap();
        let f = fetch_bootstrap(
            "ghcr.io/dragonflyoss/image-service/alpine:nydus-latest",
            "linux/arm64",
            dir.path(),
        )
        .unwrap();
        let data = std::fs::read(&f.bootstrap_path).unwrap();
        assert_eq!(data.len(), 96256);
        assert_eq!(&data[..4], b"SFAR");
        assert_eq!(f.layers.iter().filter(|l| l.is_bootstrap).count(), 1);
        assert!(f.manifest_digest.starts_with("sha256:"));
    }

    fn fetch_history(reference: &str, platform: &str) -> Fetched {
        let dir = tempfile::tempdir().unwrap();
        fetch_bootstrap(reference, platform, dir.path()).unwrap()
    }

    #[test]
    #[ignore]
    fn nginx_history_from_source_image() {
        for platform in ["linux/amd64", "linux/arm64"] {
            let f = fetch_history("ghcr.io/dragonflyoss/image-service/nginx:nydus-latest", platform);
            assert_eq!(f.blob_history.len(), 6, "{platform}");
            assert!(f.blob_history[0].created_by.contains("ADD file:"));
            assert!(f.blob_history[1].created_by.contains("addgroup"));
            assert!(f
                .history_source
                .unwrap()
                .starts_with("source image nginx@sha256:25dedae0"));
        }
    }

    #[test]
    #[ignore]
    fn ubuntu_history_from_image_config() {
        let f = fetch_history(
            "ghcr.io/dragonflyoss/image-service/ubuntu:nydus-nightly-v6",
            "linux/arm64",
        );
        assert_eq!(f.blob_history.len(), 1);
        assert!(f.blob_history[0].created_by.contains("ADD file:"));
        assert!(f.history_source.is_some());
    }
}
