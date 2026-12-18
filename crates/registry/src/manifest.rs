use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use std::collections::HashMap;

pub const BOOTSTRAP_ANNOTATION: &str = "containerd.io/snapshot/nydus-bootstrap";
pub const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json";

#[derive(Debug, Clone, Deserialize)]
pub struct Descriptor {
    #[serde(rename = "mediaType", default)]
    pub media_type: String,
    pub digest: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub annotations: HashMap<String, String>,
    #[serde(default)]
    pub platform: Option<PlatformSpec>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlatformSpec {
    pub architecture: String,
    pub os: String,
    #[serde(default)]
    pub variant: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub config: Option<Descriptor>,
    #[serde(default)]
    pub annotations: HashMap<String, String>,
    #[serde(default)]
    pub manifests: Vec<Descriptor>,
    #[serde(default)]
    pub layers: Vec<Descriptor>,
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).map_err(|e| anyhow!("invalid manifest JSON: {e}"))
    }

    pub fn is_index(&self) -> bool {
        !self.manifests.is_empty()
    }
}

pub fn parse_platform(platform: &str) -> Result<(String, String, Option<String>)> {
    let parts: Vec<&str> = platform.split('/').collect();
    match parts.as_slice() {
        [os, arch] if !os.is_empty() && !arch.is_empty() => Ok((os.to_string(), arch.to_string(), None)),
        [os, arch, variant] if !os.is_empty() && !arch.is_empty() => {
            Ok((os.to_string(), arch.to_string(), Some(variant.to_string())))
        }
        _ => bail!("invalid platform {platform:?}, expected os/arch[/variant]"),
    }
}

fn describe(p: &PlatformSpec) -> String {
    match &p.variant {
        Some(v) => format!("{}/{}/{}", p.os, p.architecture, v),
        None => format!("{}/{}", p.os, p.architecture),
    }
}

pub fn select_platform<'a>(manifests: &'a [Descriptor], platform: &str) -> Result<&'a Descriptor> {
    let (os, arch, variant) = parse_platform(platform)?;
    let matches = |d: &&Descriptor| {
        d.platform
            .as_ref()
            .is_some_and(|p| p.os == os && p.architecture == arch)
    };
    let candidates: Vec<&Descriptor> = manifests.iter().filter(matches).collect();
    let chosen = match &variant {
        Some(v) => candidates
            .iter()
            .find(|d| d.platform.as_ref().and_then(|p| p.variant.as_ref()) == Some(v)),
        None => candidates.first(),
    };
    chosen.copied().ok_or_else(|| {
        let available: Vec<String> = manifests
            .iter()
            .filter_map(|d| d.platform.as_ref().map(describe))
            .collect();
        anyhow!(
            "platform {platform} not found in image index; available: {}",
            if available.is_empty() {
                "none".to_string()
            } else {
                available.join(", ")
            }
        )
    })
}

fn is_nydus_layer(l: &Descriptor) -> bool {
    l.media_type.contains("nydus") || l.annotations.keys().any(|k| k.contains("nydus"))
}

pub fn find_bootstrap(layers: &[Descriptor]) -> Result<usize> {
    if let Some(i) = layers.iter().position(|l| {
        l.annotations
            .get(BOOTSTRAP_ANNOTATION)
            .is_some_and(|v| v == "true")
    }) {
        return Ok(i);
    }
    if let Some(i) = layers
        .iter()
        .position(|l| l.media_type.contains("nydus.bootstrap"))
    {
        return Ok(i);
    }
    if !layers.is_empty() && layers.iter().any(is_nydus_layer) {
        return Ok(layers.len() - 1);
    }
    bail!("image is not a Nydus image: no nydus bootstrap layer in manifest")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Document {
        let path = format!("{}/../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        Document::parse(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn ubuntu_is_index_and_selects_arm64_v8() {
        let doc = fixture("ubuntu-index-or-manifest.json");
        assert!(doc.is_index());
        let d = select_platform(&doc.manifests, "linux/arm64").unwrap();
        assert!(d.digest.starts_with("sha256:7fcd1e0c"));
        let d = select_platform(&doc.manifests, "linux/arm64/v8").unwrap();
        assert!(d.digest.starts_with("sha256:7fcd1e0c"));
        let d = select_platform(&doc.manifests, "linux/amd64").unwrap();
        assert!(d.digest.starts_with("sha256:335e797b"));
    }

    #[test]
    fn missing_platform_lists_available() {
        let doc = fixture("ubuntu-index-or-manifest.json");
        let err = select_platform(&doc.manifests, "linux/s390x")
            .unwrap_err()
            .to_string();
        assert!(err.contains("linux/s390x"));
        assert!(err.contains("linux/amd64"));
        assert!(err.contains("linux/arm64/v8"));
        assert!(select_platform(&doc.manifests, "linux/arm64/v7").is_err());
    }

    #[test]
    fn bad_platform_string() {
        assert!(parse_platform("arm64").is_err());
        assert_eq!(
            parse_platform("linux/arm64/v8").unwrap(),
            ("linux".into(), "arm64".into(), Some("v8".into()))
        );
    }

    #[test]
    fn alpine_and_nginx_are_plain_manifests() {
        for name in ["alpine-index-or-manifest.json", "nginx-index-or-manifest.json"] {
            let doc = fixture(name);
            assert!(!doc.is_index());
            assert!(!doc.layers.is_empty());
        }
    }

    #[test]
    fn bootstrap_is_annotated_layer() {
        for name in [
            "alpine-index-or-manifest.json",
            "nginx-index-or-manifest.json",
            "ubuntu-arm64-manifest.json",
            "alpine-arm64-manifest.json",
            "nginx-arm64-manifest.json",
        ] {
            let doc = fixture(name);
            let i = find_bootstrap(&doc.layers).unwrap();
            assert_eq!(
                doc.layers[i]
                    .annotations
                    .get(BOOTSTRAP_ANNOTATION)
                    .map(String::as_str),
                Some("true"),
                "{name}"
            );
            assert_eq!(i, doc.layers.len() - 1, "{name}");
        }
    }

    fn layer(media_type: &str, ann: &[(&str, &str)]) -> Descriptor {
        Descriptor {
            media_type: media_type.into(),
            digest: "sha256:00".into(),
            size: 1,
            annotations: ann.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            platform: None,
        }
    }

    #[test]
    fn bootstrap_media_type_fallback() {
        let layers = vec![
            layer("application/vnd.oci.image.layer.nydus.bootstrap.v1", &[]),
            layer("application/vnd.oci.image.layer.nydus.blob.v1", &[]),
        ];
        assert_eq!(find_bootstrap(&layers).unwrap(), 0);
    }

    #[test]
    fn bootstrap_last_layer_fallback() {
        let layers = vec![
            layer("application/vnd.oci.image.layer.nydus.blob.v1", &[]),
            layer("application/vnd.oci.image.layer.v1.tar+gzip", &[]),
        ];
        assert_eq!(find_bootstrap(&layers).unwrap(), 1);
    }

    #[test]
    fn plain_image_is_not_nydus() {
        let layers = vec![layer("application/vnd.oci.image.layer.v1.tar+gzip", &[])];
        let err = find_bootstrap(&layers).unwrap_err().to_string();
        assert!(err.contains("not a Nydus image"));
    }
}
