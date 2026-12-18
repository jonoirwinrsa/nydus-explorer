use anyhow::{bail, Result};

pub fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub registry: String,
    pub repository: String,
    pub tag: Option<String>,
    pub digest: Option<String>,
}

impl Reference {
    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        if input.is_empty() {
            bail!("empty image reference");
        }
        let (name, digest) = match input.split_once('@') {
            Some((n, d)) => (n, Some(d.to_string())),
            None => (input, None),
        };
        let last_slash = name.rfind('/');
        let (name, tag) = match name.rfind(':') {
            Some(i) if last_slash.is_none_or(|s| i > s) => (&name[..i], Some(name[i + 1..].to_string())),
            _ => (name, None),
        };
        let (registry, repository) = match name.split_once('/') {
            Some((first, rest)) if first.contains('.') || first.contains(':') || first == "localhost" => {
                (first.to_string(), rest.to_string())
            }
            _ => ("docker.io".to_string(), name.to_string()),
        };
        let (registry, repository) = if registry == "docker.io" || registry == "index.docker.io" {
            let repo = if repository.contains('/') {
                repository
            } else {
                format!("library/{repository}")
            };
            ("registry-1.docker.io".to_string(), repo)
        } else {
            (registry, repository)
        };
        if repository.is_empty() || !valid_repository(&repository) || !valid_registry(&registry) {
            bail!("invalid image reference: {input}");
        }
        if tag.as_deref().is_some_and(|t| !valid_tag(t)) {
            bail!("invalid image tag in reference: {input}");
        }
        let tag = match (&tag, &digest) {
            (None, None) => Some("latest".to_string()),
            _ => tag,
        };
        Ok(Self {
            registry,
            repository,
            tag,
            digest,
        })
    }

    pub fn manifest_ref(&self) -> &str {
        self.digest.as_deref().or(self.tag.as_deref()).unwrap_or("latest")
    }

    pub fn base_url(&self) -> String {
        let host = self.registry.split(':').next().unwrap_or("");
        let scheme = if is_loopback_host(host) { "http" } else { "https" };
        format!("{scheme}://{}", self.registry)
    }
}

fn valid_repository(s: &str) -> bool {
    s.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    })
}

fn valid_registry(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
}

pub fn valid_tag(s: &str) -> bool {
    let mut bytes = s.bytes();
    s.len() <= 128
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Reference {
        Reference::parse(s).unwrap()
    }

    #[test]
    fn full_reference_with_tag() {
        let r = p("ghcr.io/dragonflyoss/image-service/alpine:nydus-latest");
        assert_eq!(r.registry, "ghcr.io");
        assert_eq!(r.repository, "dragonflyoss/image-service/alpine");
        assert_eq!(r.tag.as_deref(), Some("nydus-latest"));
        assert_eq!(r.digest, None);
        assert_eq!(r.manifest_ref(), "nydus-latest");
    }

    #[test]
    fn docker_hub_shorthand() {
        let r = p("alpine:3");
        assert_eq!(r.registry, "registry-1.docker.io");
        assert_eq!(r.repository, "library/alpine");
        assert_eq!(r.tag.as_deref(), Some("3"));
    }

    #[test]
    fn docker_hub_user_repo_default_tag() {
        let r = p("someuser/app");
        assert_eq!(r.registry, "registry-1.docker.io");
        assert_eq!(r.repository, "someuser/app");
        assert_eq!(r.tag.as_deref(), Some("latest"));
    }

    #[test]
    fn explicit_docker_io() {
        let r = p("docker.io/library/ubuntu:22.04");
        assert_eq!(r.registry, "registry-1.docker.io");
        assert_eq!(r.repository, "library/ubuntu");
    }

    #[test]
    fn digest_reference() {
        let r = p("ghcr.io/org/img@sha256:abc123");
        assert_eq!(r.repository, "org/img");
        assert_eq!(r.tag, None);
        assert_eq!(r.digest.as_deref(), Some("sha256:abc123"));
        assert_eq!(r.manifest_ref(), "sha256:abc123");
    }

    #[test]
    fn tag_and_digest() {
        let r = p("quay.io/a/b:v1@sha256:ff");
        assert_eq!(r.tag.as_deref(), Some("v1"));
        assert_eq!(r.manifest_ref(), "sha256:ff");
    }

    #[test]
    fn localhost_with_port() {
        let r = p("localhost:5000/x");
        assert_eq!(r.registry, "localhost:5000");
        assert_eq!(r.repository, "x");
        assert_eq!(r.tag.as_deref(), Some("latest"));
        assert_eq!(r.base_url(), "http://localhost:5000");
    }

    #[test]
    fn registry_port_with_tag() {
        let r = p("registry.local:5000/team/app:1.2");
        assert_eq!(r.registry, "registry.local:5000");
        assert_eq!(r.repository, "team/app");
        assert_eq!(r.tag.as_deref(), Some("1.2"));
        assert_eq!(r.base_url(), "https://registry.local:5000");
    }

    #[test]
    fn hostile_references_are_rejected() {
        for bad in [
            "ghcr.io/org/../../etc/passwd:v1",
            "ghcr.io/org/img?x=1:v1",
            "ghcr.io/org/img:v1/../x",
            "ghcr.io/org//img",
            "ghcr.io/org/img:bad tag",
        ] {
            assert!(Reference::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn loopback_hosts() {
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(!is_loopback_host("localhost.evil.com"));
    }

    #[test]
    fn empty_is_error() {
        assert!(Reference::parse("  ").is_err());
    }
}
