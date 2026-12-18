use serde::Deserialize;
use std::collections::HashMap;

use crate::reference::Reference;
use ne_model::LayerHistory;

#[derive(Debug, Deserialize)]
struct RawConfig {
    #[serde(default)]
    history: Vec<RawEntry>,
}

#[derive(Debug, Deserialize)]
struct RawEntry {
    #[serde(default)]
    created: Option<String>,
    #[serde(default)]
    created_by: Option<String>,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    empty_layer: bool,
}

const DOCKER_HUB: &str = "registry-1.docker.io";

const SOURCE_ANNOTATIONS: [(&str, &str); 2] = [
    ("nydus.trace.source-reference", "nydus.trace.source-digest"),
    (
        "containerd.io/snapshot/nydus-source-reference",
        "containerd.io/snapshot/nydus-source-digest",
    ),
];

pub fn layer_steps(config: &[u8]) -> Vec<LayerHistory> {
    let Ok(raw) = serde_json::from_slice::<RawConfig>(config) else {
        return Vec::new();
    };
    raw.history
        .into_iter()
        .filter(|e| !e.empty_layer)
        .map(|e| LayerHistory {
            created_by: e.created_by.unwrap_or_default(),
            created: e.created,
            comment: e.comment,
        })
        .collect()
}

pub fn map_to_blobs(
    mut steps: Vec<LayerHistory>,
    blob_count: usize,
    trailing_bootstrap_entry: bool,
) -> Option<Vec<LayerHistory>> {
    if blob_count == 0 {
        return None;
    }
    if trailing_bootstrap_entry && steps.len() == blob_count + 1 {
        steps.pop();
    }
    (steps.len() == blob_count).then_some(steps)
}

pub fn source_annotation(annotations: &HashMap<String, String>) -> Option<(String, String)> {
    SOURCE_ANNOTATIONS.iter().find_map(|(r, d)| {
        let reference = annotations.get(*r)?.trim();
        let digest = annotations.get(*d)?.trim();
        (!reference.is_empty() && digest.starts_with("sha256:"))
            .then(|| (reference.to_string(), digest.to_string()))
    })
}

pub fn strip_tag(reference: &str) -> &str {
    let name = reference.split('@').next().unwrap_or(reference);
    match (name.rfind(':'), name.rfind('/')) {
        (Some(c), Some(s)) if c > s => &name[..c],
        (Some(c), None) => &name[..c],
        _ => name,
    }
}

pub fn source_reference(reference: &str, digest: &str) -> anyhow::Result<Reference> {
    let mut parsed = Reference::parse(strip_tag(reference))?;
    parsed.tag = None;
    parsed.digest = Some(digest.to_string());
    Ok(parsed)
}

pub fn source_allowed(image_registry: &str, source: &Reference) -> bool {
    source.registry == image_registry || source.registry == DOCKER_HUB
}

pub fn source_label(reference: &str, digest: &str) -> String {
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    let short: String = hex.chars().take(12).collect();
    format!("source image {}@sha256:{short}", strip_tag(reference))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn manifest_annotations(name: &str) -> HashMap<String, String> {
        let v: serde_json::Value = serde_json::from_slice(&fixture(name)).unwrap();
        serde_json::from_value(v["annotations"].clone()).unwrap()
    }

    #[test]
    fn ubuntu_config_keeps_non_empty_entries() {
        let steps = layer_steps(&fixture("ubuntu-config.json"));
        assert_eq!(steps.len(), 2);
        assert!(steps[0].created_by.contains("ADD file:"));
        assert_eq!(steps[1].created_by, "Nydus Converter");
    }

    #[test]
    fn ubuntu_config_drops_bootstrap_entry() {
        let steps = layer_steps(&fixture("ubuntu-config.json"));
        let mapped = map_to_blobs(steps, 1, true).unwrap();
        assert_eq!(mapped.len(), 1);
        assert!(mapped[0].created_by.contains("ADD file:"));
    }

    #[test]
    fn bootstrap_entry_not_dropped_when_disallowed() {
        let steps = layer_steps(&fixture("ubuntu-config.json"));
        assert!(map_to_blobs(steps, 1, false).is_none());
    }

    #[test]
    fn count_mismatch_is_none() {
        let steps = layer_steps(&fixture("nginx-source-config.json"));
        assert_eq!(steps.len(), 6);
        assert!(map_to_blobs(steps.clone(), 4, true).is_none());
        assert!(map_to_blobs(steps.clone(), 8, true).is_none());
        assert!(map_to_blobs(steps, 0, true).is_none());
    }

    #[test]
    fn nginx_source_maps_to_six_blobs() {
        let steps = layer_steps(&fixture("nginx-source-config.json"));
        let mapped = map_to_blobs(steps, 6, false).unwrap();
        assert!(mapped[0].created_by.contains("ADD file:"));
        assert!(mapped[1].created_by.contains("addgroup"));
        assert!(mapped[0].created.is_some());
    }

    #[test]
    fn nginx_own_config_has_no_history() {
        assert!(layer_steps(&fixture("nginx-config.json")).is_empty());
    }

    #[test]
    fn garbage_config_is_empty() {
        assert!(layer_steps(b"not json").is_empty());
    }

    #[test]
    fn old_nydusify_annotations() {
        let (r, d) = source_annotation(&manifest_annotations("nginx-arm64-manifest.json")).unwrap();
        assert_eq!(r, "nginx:latest");
        assert!(d.starts_with("sha256:25dedae0"));
    }

    #[test]
    fn new_nydusify_annotations() {
        let (r, d) = source_annotation(&manifest_annotations("ubuntu-arm64-manifest.json")).unwrap();
        assert_eq!(r, "docker.io/library/ubuntu:latest");
        assert!(d.starts_with("sha256:94d12db8"));
    }

    #[test]
    fn missing_annotations_is_none() {
        assert!(source_annotation(&HashMap::new()).is_none());
        let mut a = HashMap::new();
        a.insert(
            "nydus.trace.source-reference".to_string(),
            "nginx:latest".to_string(),
        );
        assert!(source_annotation(&a).is_none());
    }

    #[test]
    fn source_reference_is_digest_pinned() {
        let r = source_reference("nginx:latest", "sha256:25dedae0").unwrap();
        assert_eq!(r.registry, "registry-1.docker.io");
        assert_eq!(r.repository, "library/nginx");
        assert_eq!(r.tag, None);
        assert_eq!(r.manifest_ref(), "sha256:25dedae0");

        let r = source_reference("ghcr.io/org/img:v1", "sha256:ff").unwrap();
        assert_eq!(r.registry, "ghcr.io");
        assert_eq!(r.repository, "org/img");
        assert_eq!(r.manifest_ref(), "sha256:ff");

        let r = source_reference("localhost:5000/x", "sha256:ff").unwrap();
        assert_eq!(r.registry, "localhost:5000");
        assert_eq!(r.repository, "x");
    }

    #[test]
    fn source_host_must_match_image_or_be_docker_hub() {
        let src = |r: &str| source_reference(r, "sha256:ff").unwrap();
        assert!(source_allowed("ghcr.io", &src("ghcr.io/org/base:1")));
        assert!(source_allowed("ghcr.io", &src("nginx:latest")));
        assert!(source_allowed("ghcr.io", &src("docker.io/library/ubuntu:latest")));
        assert!(!source_allowed("ghcr.io", &src("169.254.169.254/latest")));
        assert!(!source_allowed("ghcr.io", &src("evil.example.com/org/base:1")));
        assert!(!source_allowed("ghcr.io", &src("localhost:5000/base:1")));
    }

    #[test]
    fn labels_use_short_digest() {
        assert_eq!(
            source_label(
                "nginx:latest",
                "sha256:25dedae0aceb6b4fe5837a0acbacc6580453717f126a095aa05a3c6fcea14dd4"
            ),
            "source image nginx@sha256:25dedae0aceb"
        );
    }
}
