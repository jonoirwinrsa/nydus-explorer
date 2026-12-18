use crate::auth::{
    ensure_secure_url, load_credentials, parse_www_authenticate, token_url, Credentials, TokenResponse,
};
use crate::digest::{validate_digest, HashingWriter};
use crate::reference::{valid_tag, Reference};
use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::time::Duration;
use ureq::http::Response;
use ureq::{Agent, Body};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
const METADATA_TIMEOUT: Duration = Duration::from_secs(60);
const READ_STALL_TIMEOUT: Duration = Duration::from_secs(30);
const DATA_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub type CredentialLoader = Box<dyn Fn(&str) -> Result<Option<Credentials>> + Send>;

#[derive(Clone, Copy)]
enum Transfer {
    Metadata,
    Data,
}

pub struct Client {
    metadata: Agent,
    data: Agent,
    base: String,
    registry: String,
    repository: String,
    loader: CredentialLoader,
    creds: Option<Credentials>,
    creds_error: Option<String>,
    creds_loaded: bool,
    authorization: Option<String>,
}

fn agent(global: Duration, per_read: Option<Duration>) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_resolve(Some(CONNECT_TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .timeout_per_read(per_read)
        .timeout_global(Some(global))
        .build()
        .into()
}

impl Client {
    pub fn new(reference: &Reference) -> Self {
        Self::with_loader(reference, Box::new(load_credentials))
    }

    pub fn with_loader(reference: &Reference, loader: CredentialLoader) -> Self {
        Self {
            metadata: agent(METADATA_TIMEOUT, None),
            data: agent(DATA_TIMEOUT, Some(READ_STALL_TIMEOUT)),
            base: reference.base_url(),
            registry: reference.registry.clone(),
            repository: reference.repository.clone(),
            loader,
            creds: None,
            creds_error: None,
            creds_loaded: false,
            authorization: None,
        }
    }

    fn load_creds_once(&mut self) {
        if self.creds_loaded {
            return;
        }
        self.creds_loaded = true;
        match (self.loader)(&self.registry) {
            Ok(c) => self.creds = c,
            Err(e) => self.creds_error = Some(format!("{e:#}")),
        }
    }

    fn cred_hint(&self) -> String {
        match &self.creds_error {
            Some(e) => format!(" (could not load docker credentials: {e})"),
            None => String::new(),
        }
    }

    fn send(
        &self,
        kind: Transfer,
        url: &str,
        accept: Option<&str>,
        range: Option<&str>,
    ) -> Result<Response<Body>> {
        let agent = match kind {
            Transfer::Metadata => &self.metadata,
            Transfer::Data => &self.data,
        };
        let mut req = agent.get(url);
        if let Some(a) = accept {
            req = req.header("Accept", a);
        }
        if let Some(r) = range {
            req = req.header("Range", r);
        }
        if let Some(auth) = &self.authorization {
            req = req.header("Authorization", auth);
        }
        req.call().with_context(|| format!("request to {url} failed"))
    }

    fn get(
        &mut self,
        kind: Transfer,
        url: &str,
        accept: Option<&str>,
        range: Option<&str>,
    ) -> Result<Response<Body>> {
        let mut resp = self.send(kind, url, accept, range)?;
        if resp.status().as_u16() == 401 {
            self.negotiate(&resp)?;
            resp = self.send(kind, url, accept, range)?;
        }
        let status = resp.status().as_u16();
        if status >= 400 {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            bail!(
                "GET {url} returned HTTP {status}: {}{}",
                body.chars().take(300).collect::<String>(),
                if status == 401 {
                    self.cred_hint()
                } else {
                    String::new()
                }
            );
        }
        Ok(resp)
    }

    fn negotiate(&mut self, resp: &Response<Body>) -> Result<()> {
        let header = resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| anyhow!("registry returned 401 without a WWW-Authenticate header"))?;
        let challenge = parse_www_authenticate(header)
            .ok_or_else(|| anyhow!("unparseable WWW-Authenticate header: {header}"))?;
        self.load_creds_once();
        if challenge.scheme.eq_ignore_ascii_case("basic") {
            ensure_secure_url(&self.base)?;
            let creds = self.creds.as_ref().ok_or_else(|| {
                anyhow!(
                    "registry requires credentials; none found in docker config{}",
                    self.cred_hint()
                )
            })?;
            self.authorization = Some(creds.basic_header());
            return Ok(());
        }
        if !challenge.scheme.eq_ignore_ascii_case("bearer") {
            bail!("unsupported auth scheme {}", challenge.scheme);
        }
        let url = token_url(&challenge, &format!("repository:{}:pull", self.repository))?;
        let mut req = self.metadata.get(&url);
        if let Some(c) = &self.creds {
            req = req.header("Authorization", c.basic_header());
        }
        let mut token_resp = req
            .call()
            .with_context(|| format!("token request to {url} failed"))?;
        let status = token_resp.status().as_u16();
        if status >= 400 {
            bail!(
                "token endpoint returned HTTP {status}; check credentials or image access{}",
                self.cred_hint()
            );
        }
        let parsed: TokenResponse = token_resp.body_mut().read_json()?;
        self.authorization = Some(format!("Bearer {}", parsed.into_token()?));
        Ok(())
    }

    pub fn manifest(&mut self, reference: &str, accept: &str) -> Result<Vec<u8>> {
        if reference.starts_with("sha256:") {
            validate_digest(reference)?;
        } else if !valid_tag(reference) {
            bail!("invalid manifest reference {reference:?}");
        }
        let url = format!("{}/v2/{}/manifests/{}", self.base, self.repository, reference);
        let mut resp = self.get(Transfer::Metadata, &url, Some(accept), None)?;
        Ok(resp.body_mut().read_to_vec()?)
    }

    fn blob_url(&self, digest: &str) -> Result<String> {
        validate_digest(digest)?;
        Ok(format!("{}/v2/{}/blobs/{}", self.base, self.repository, digest))
    }

    pub fn blob(&mut self, digest: &str, limit: u64) -> Result<Vec<u8>> {
        let url = self.blob_url(digest)?;
        let mut resp = self.get(Transfer::Metadata, &url, None, None)?;
        Ok(resp.body_mut().with_config().limit(limit).read_to_vec()?)
    }

    /// Streams the blob into `out`, failing once more than `limit` bytes arrive, and returns
    /// the `sha256:` digest of the bytes written.
    pub fn blob_to_writer(&mut self, digest: &str, limit: u64, out: &mut dyn Write) -> Result<String> {
        let url = self.blob_url(digest)?;
        let mut resp = self.get(Transfer::Data, &url, None, None)?;
        let mut reader = resp.body_mut().with_config().limit(limit).reader();
        let mut hashing = HashingWriter::new(out);
        std::io::copy(&mut reader, &mut hashing)
            .with_context(|| format!("downloading blob {digest} (limit {limit} bytes)"))?;
        Ok(hashing.finish().1)
    }

    pub fn blob_range(&mut self, digest: &str, offset: u64, len: u64) -> Result<Response<Body>> {
        let url = self.blob_url(digest)?;
        let last = offset
            .checked_add(len)
            .and_then(|end| end.checked_sub(1))
            .ok_or_else(|| anyhow!("invalid blob range: offset {offset} + length {len}"))?;
        let range = format!("bytes={offset}-{last}");
        self.get(Transfer::Data, &url, None, Some(&range))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Request, Response as Reply, TestServer};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const DIGEST: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const ACCEPT: &str = "application/vnd.oci.image.manifest.v1+json";

    fn creds() -> Credentials {
        Credentials {
            username: "alice".into(),
            password: "s3cret".into(),
        }
    }

    fn client(server: &TestServer, creds: Option<Credentials>) -> Client {
        let reference = Reference::parse(&server.reference()).unwrap();
        Client::with_loader(&reference, Box::new(move |_| Ok(creds.clone())))
    }

    fn manifest_path(path: &str) -> bool {
        path.starts_with("/v2/repo/img/manifests/")
    }

    fn bearer_server(expect_basic_on_token: Option<&'static str>) -> TestServer {
        TestServer::start(move |req: &Request| {
            if req.path.starts_with("/token") {
                if req.header("authorization") != expect_basic_on_token {
                    return Reply::new(401, "denied");
                }
                return Reply::new(200, r#"{"token":"tok123"}"#);
            }
            match req.header("authorization") {
                Some("Bearer tok123") => Reply::new(200, "manifest-bytes"),
                _ => Reply::new(401, "").header(
                    "WWW-Authenticate",
                    format!(
                        r#"Bearer realm="http://{}/token",service="reg",scope="repository:repo/img:pull""#,
                        req.host()
                    ),
                ),
            }
        })
    }

    #[test]
    fn anonymous_bearer_flow() {
        let server = bearer_server(None);
        let mut c = client(&server, None);
        assert_eq!(c.manifest("tag", ACCEPT).unwrap(), b"manifest-bytes");
        let reqs = server.requests();
        let token_req = reqs.iter().find(|r| r.path.starts_with("/token")).unwrap();
        assert!(token_req.header("authorization").is_none());
        assert!(token_req.path.contains("service=reg"));
        assert!(token_req.path.contains("scope=repository%3Arepo/img%3Apull"));
    }

    #[test]
    fn bearer_flow_sends_basic_creds_to_token_endpoint_only() {
        let expected = Box::leak(creds().basic_header().into_boxed_str());
        let server = bearer_server(Some(expected));
        let mut c = client(&server, Some(creds()));
        assert_eq!(c.manifest("tag", ACCEPT).unwrap(), b"manifest-bytes");
        for r in server.requests().iter().filter(|r| manifest_path(&r.path)) {
            assert_ne!(
                r.header("authorization"),
                Some(&*expected),
                "creds leaked to registry"
            );
        }
    }

    #[test]
    fn basic_flow() {
        let server = TestServer::start(|req: &Request| {
            if req.header("authorization") == Some(&creds().basic_header()) {
                Reply::new(200, "ok")
            } else {
                Reply::new(401, "").header("WWW-Authenticate", r#"Basic realm="Registry""#)
            }
        });
        let mut c = client(&server, Some(creds()));
        assert_eq!(c.manifest("tag", ACCEPT).unwrap(), b"ok");
    }

    #[test]
    fn basic_flow_without_creds_explains() {
        let server = TestServer::start(|_| {
            Reply::new(401, "").header("WWW-Authenticate", r#"Basic realm="Registry""#)
        });
        let mut c = client(&server, None);
        let err = c.manifest("tag", ACCEPT).unwrap_err().to_string();
        assert!(err.contains("requires credentials"), "{err}");
    }

    #[test]
    fn token_endpoint_error_is_reported() {
        let server = TestServer::start(|req: &Request| {
            if req.path.starts_with("/token") {
                return Reply::new(403, "nope");
            }
            Reply::new(401, "").header(
                "WWW-Authenticate",
                format!(r#"Bearer realm="http://{}/token",service="reg""#, req.host()),
            )
        });
        let mut c = client(&server, None);
        let err = c.manifest("tag", ACCEPT).unwrap_err().to_string();
        assert!(err.contains("token endpoint returned HTTP 403"), "{err}");
    }

    #[test]
    fn non_loopback_http_realm_is_rejected_without_contacting_it() {
        let server = TestServer::start(|_| {
            Reply::new(401, "").header(
                "WWW-Authenticate",
                r#"Bearer realm="http://auth.invalid/token",service="reg""#,
            )
        });
        let mut c = client(&server, Some(creds()));
        let err = c.manifest("tag", ACCEPT).unwrap_err().to_string();
        assert!(err.contains("non-https"), "{err}");
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn credentials_load_lazily_and_errors_surface() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let plain = TestServer::start(|_| Reply::new(200, "ok"));
        let reference = Reference::parse(&plain.reference()).unwrap();
        let mut c = Client::with_loader(
            &reference,
            Box::new(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(None)
            }),
        );
        c.manifest("tag", ACCEPT).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        let denied = TestServer::start(|req: &Request| {
            Reply::new(401, "").header(
                "WWW-Authenticate",
                format!(r#"Bearer realm="http://{}/token""#, req.host()),
            )
        });
        let reference = Reference::parse(&denied.reference()).unwrap();
        let mut c = Client::with_loader(
            &reference,
            Box::new(|_| Err(anyhow!("invalid docker config: boom"))),
        );
        let err = c.manifest("tag", ACCEPT).unwrap_err().to_string();
        assert!(err.contains("invalid docker config: boom"), "{err}");
    }

    #[test]
    fn invalid_digests_and_tags_never_reach_the_network() {
        let server = TestServer::start(|_| Reply::new(200, "ok"));
        let mut c = client(&server, None);
        assert!(c.blob("sha256:../../x", 10).is_err());
        assert!(c.blob_range("sha256:zz", 0, 1).is_err());
        assert!(c.manifest("../x", ACCEPT).is_err());
        assert!(c.manifest("tag?x=1", ACCEPT).is_err());
        assert!(server.requests().is_empty());
    }

    #[test]
    fn range_arithmetic_overflow_is_an_error() {
        let server = TestServer::start(|_| Reply::new(200, "ok"));
        let mut c = client(&server, None);
        assert!(c.blob_range(DIGEST, u64::MAX, 2).is_err());
        assert!(c.blob_range(DIGEST, 0, 0).is_err());
        assert!(server.requests().is_empty());
    }

    #[test]
    fn blob_download_is_capped_and_hashed() {
        let server = TestServer::start(|_| Reply::new(200, "abc"));
        let mut c = client(&server, None);
        let mut out = Vec::new();
        assert_eq!(c.blob_to_writer(DIGEST, 1024, &mut out).unwrap(), DIGEST);
        assert_eq!(out, b"abc");
        let mut out = Vec::new();
        assert!(c.blob_to_writer(DIGEST, 2, &mut out).is_err());
    }
}
