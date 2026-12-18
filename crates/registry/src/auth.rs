use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::reference::is_loopback_host;

const HELPER_TIMEOUT: Duration = Duration::from_secs(30);
const HELPER_MAX_OUTPUT: u64 = 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl Credentials {
    pub fn basic_header(&self) -> String {
        format!(
            "Basic {}",
            STANDARD.encode(format!("{}:{}", self.username, self.password))
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub scheme: String,
    pub params: HashMap<String, String>,
}

pub fn parse_www_authenticate(header: &str) -> Option<Challenge> {
    let header = header.trim();
    let (scheme, rest) = match header.split_once(char::is_whitespace) {
        Some((s, r)) => (s, r),
        None => (header, ""),
    };
    if scheme.is_empty() {
        return None;
    }
    let mut params = HashMap::new();
    let mut chars = rest.chars().peekable();
    loop {
        while matches!(chars.peek(), Some(c) if c.is_whitespace() || *c == ',') {
            chars.next();
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' {
                break;
            }
            key.push(c);
            chars.next();
        }
        if chars.next().is_none() {
            break;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            value.push(n);
                        }
                    }
                    '"' => break,
                    _ => value.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                value.push(c);
                chars.next();
            }
        }
        params.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    Some(Challenge {
        scheme: scheme.to_string(),
        params,
    })
}

#[derive(Debug, Deserialize, Default)]
struct AuthEntry {
    #[serde(default)]
    auth: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct DockerConfig {
    #[serde(default)]
    auths: HashMap<String, AuthEntry>,
    #[serde(default, rename = "credHelpers")]
    cred_helpers: HashMap<String, String>,
    #[serde(default, rename = "credsStore")]
    creds_store: Option<String>,
}

fn host_keys(host: &str) -> Vec<String> {
    let mut keys = vec![
        host.to_string(),
        format!("https://{host}"),
        format!("http://{host}"),
    ];
    if host == "registry-1.docker.io" || host == "docker.io" || host == "index.docker.io" {
        keys.extend([
            "https://index.docker.io/v1/".to_string(),
            "index.docker.io".to_string(),
            "docker.io".to_string(),
            "registry-1.docker.io".to_string(),
        ]);
    }
    keys
}

fn decode_auth(entry: &AuthEntry) -> Option<Credentials> {
    if let Some(a) = entry.auth.as_deref().filter(|a| !a.is_empty()) {
        let raw = STANDARD.decode(a.trim()).ok()?;
        let s = String::from_utf8(raw).ok()?;
        let (u, p) = s.split_once(':')?;
        return Some(Credentials {
            username: u.to_string(),
            password: p.to_string(),
        });
    }
    match (&entry.username, &entry.password) {
        (Some(u), Some(p)) if !u.is_empty() => Some(Credentials {
            username: u.clone(),
            password: p.clone(),
        }),
        _ => None,
    }
}

pub type HelperRunner<'a> = &'a dyn Fn(&str, &str) -> Result<Option<Credentials>>;

pub fn credentials_from_config(
    json: &str,
    host: &str,
    run_helper: HelperRunner,
) -> Result<Option<Credentials>> {
    let cfg: DockerConfig = serde_json::from_str(json).map_err(|e| anyhow!("invalid docker config: {e}"))?;
    let keys = host_keys(host);
    for k in &keys {
        if let Some(helper) = cfg.cred_helpers.get(k) {
            validate_helper_name(helper)?;
            if let Some(c) = run_helper(helper, k_for_helper(k, host))? {
                return Ok(Some(c));
            }
        }
    }
    for k in &keys {
        if let Some(c) = cfg.auths.get(k).and_then(decode_auth) {
            return Ok(Some(c));
        }
    }
    if let Some(store) = cfg.creds_store.as_deref().filter(|s| !s.is_empty()) {
        validate_helper_name(store)?;
        for k in &keys {
            if cfg.auths.contains_key(k) || k == host {
                if let Some(c) = run_helper(store, k_for_helper(k, host))? {
                    return Ok(Some(c));
                }
            }
        }
    }
    Ok(None)
}

fn k_for_helper<'a>(key: &'a str, host: &'a str) -> &'a str {
    if key.starts_with("http") {
        key
    } else {
        host
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HelperOutput {
    username: String,
    secret: String,
}

pub fn validate_helper_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !ok {
        bail!("invalid credential helper name {name:?} in docker config");
    }
    Ok(())
}

pub fn run_credential_helper(helper: &str, server: &str) -> Result<Option<Credentials>> {
    validate_helper_name(helper)?;
    run_helper_command(
        Command::new(format!("docker-credential-{helper}")).arg("get"),
        server,
        HELPER_TIMEOUT,
    )
}

fn run_helper_command(cmd: &mut Command, server: &str, timeout: Duration) -> Result<Option<Credentials>> {
    let mut child = match cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(anyhow!("could not run credential helper: {e}")),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(server.as_bytes());
    }
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("credential helper has no stdout"))?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut stdout).take(HELPER_MAX_OUTPUT).read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("credential helper timed out after {}s", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = reader.join().unwrap_or_default();
    if !status.success() {
        return Ok(None);
    }
    let parsed: HelperOutput = match serde_json::from_slice(&out) {
        Ok(p) => p,
        Err(_) => return Ok(None),
    };
    if parsed.username == "<token>" {
        bail!("identity-token credentials are not supported for {server}");
    }
    Ok(Some(Credentials {
        username: parsed.username,
        password: parsed.secret,
    }))
}

pub fn docker_config_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("DOCKER_CONFIG") {
        return Some(Path::new(&dir).join("config.json"));
    }
    std::env::var_os("HOME").map(|h| Path::new(&h).join(".docker").join("config.json"))
}

pub fn load_credentials(host: &str) -> Result<Option<Credentials>> {
    let Some(path) = docker_config_path() else {
        return Ok(None);
    };
    let json = match std::fs::read_to_string(&path) {
        Ok(j) => j,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(anyhow!("reading {}: {e}", path.display())),
    };
    credentials_from_config(&json, host, &run_credential_helper)
        .map_err(|e| anyhow!("{}: {e}", path.display()))
}

#[derive(Deserialize)]
pub struct TokenResponse {
    pub token: Option<String>,
    pub access_token: Option<String>,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenResponse")
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("access_token", &self.access_token.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl TokenResponse {
    pub fn into_token(self) -> Result<String> {
        self.token
            .or(self.access_token)
            .ok_or_else(|| anyhow!("token endpoint response had no token"))
    }
}

pub fn token_url(challenge: &Challenge, default_scope: &str) -> Result<String> {
    let realm = challenge
        .params
        .get("realm")
        .ok_or_else(|| anyhow!("Bearer challenge without realm"))?;
    ensure_secure_url(realm)?;
    let mut url = realm.clone();
    let mut sep = if realm.contains('?') { '&' } else { '?' };
    if let Some(service) = challenge.params.get("service") {
        url.push_str(&format!("{sep}service={}", urlenc(service)));
        sep = '&';
    }
    let scope = challenge
        .params
        .get("scope")
        .map(String::as_str)
        .unwrap_or(default_scope);
    url.push_str(&format!("{sep}scope={}", urlenc(scope)));
    Ok(url)
}

pub fn ensure_secure_url(url: &str) -> Result<()> {
    let uri: ureq::http::Uri = url.parse().map_err(|_| anyhow!("invalid URL {url:?}"))?;
    match (uri.scheme_str(), uri.host()) {
        (Some("https"), Some(_)) => Ok(()),
        (Some("http"), Some(host)) if is_loopback_host(host) => Ok(()),
        _ => bail!("refusing to use non-https URL {url} for authentication"),
    }
}

fn urlenc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn no_helper(_: &str, _: &str) -> Result<Option<Credentials>> {
        Ok(None)
    }

    #[test]
    fn parses_bearer_challenge() {
        let c = parse_www_authenticate(
            r#"Bearer realm="https://ghcr.io/token",service="ghcr.io",scope="repository:a/b:pull""#,
        )
        .unwrap();
        assert_eq!(c.scheme, "Bearer");
        assert_eq!(c.params["realm"], "https://ghcr.io/token");
        assert_eq!(c.params["service"], "ghcr.io");
        assert_eq!(c.params["scope"], "repository:a/b:pull");
    }

    #[test]
    fn parses_scope_with_commas_and_basic() {
        let c = parse_www_authenticate(
            r#"Bearer realm="https://x/token", scope="repository:a/b:pull,push",service=x"#,
        )
        .unwrap();
        assert_eq!(c.params["scope"], "repository:a/b:pull,push");
        assert_eq!(c.params["service"], "x");
        let b = parse_www_authenticate(r#"Basic realm="Registry""#).unwrap();
        assert_eq!(b.scheme, "Basic");
        assert_eq!(b.params["realm"], "Registry");
        assert!(parse_www_authenticate("").is_none());
    }

    #[test]
    fn builds_token_url() {
        let c = parse_www_authenticate(
            r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io""#,
        )
        .unwrap();
        let url = token_url(&c, "repository:library/alpine:pull").unwrap();
        assert_eq!(
            url,
            "https://auth.docker.io/token?service=registry.docker.io&scope=repository%3Alibrary/alpine%3Apull"
        );
    }

    #[test]
    fn config_auth_entry() {
        let json = format!(
            r#"{{"auths":{{"ghcr.io":{{"auth":"{}"}}}}}}"#,
            STANDARD.encode("alice:s3cret")
        );
        let c = credentials_from_config(&json, "ghcr.io", &no_helper)
            .unwrap()
            .unwrap();
        assert_eq!(
            c,
            Credentials {
                username: "alice".into(),
                password: "s3cret".into()
            }
        );
        assert!(credentials_from_config(&json, "quay.io", &no_helper)
            .unwrap()
            .is_none());
    }

    #[test]
    fn config_docker_hub_key() {
        let json = format!(
            r#"{{"auths":{{"https://index.docker.io/v1/":{{"auth":"{}"}}}}}}"#,
            STANDARD.encode("bob:pw:with:colons")
        );
        let c = credentials_from_config(&json, "registry-1.docker.io", &no_helper)
            .unwrap()
            .unwrap();
        assert_eq!(c.username, "bob");
        assert_eq!(c.password, "pw:with:colons");
    }

    #[test]
    fn config_cred_helpers_and_store() {
        let calls = RefCell::new(Vec::new());
        let runner = |h: &str, s: &str| -> Result<Option<Credentials>> {
            calls.borrow_mut().push((h.to_string(), s.to_string()));
            Ok(Some(Credentials {
                username: h.into(),
                password: s.into(),
            }))
        };
        let json = r#"{"credHelpers":{"123.dkr.ecr.us-east-1.amazonaws.com":"ecr-login"},"credsStore":"osxkeychain"}"#;
        let c = credentials_from_config(json, "123.dkr.ecr.us-east-1.amazonaws.com", &runner)
            .unwrap()
            .unwrap();
        assert_eq!(c.username, "ecr-login");
        let c = credentials_from_config(json, "ghcr.io", &runner)
            .unwrap()
            .unwrap();
        assert_eq!(c.username, "osxkeychain");
        assert_eq!(c.password, "ghcr.io");
        assert_eq!(calls.borrow().len(), 2);
    }

    #[test]
    fn config_loaded_from_temp_dir() {
        let dir = std::env::temp_dir().join(format!("ne-registry-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"auths":{{"example.com":{{"auth":"{}"}}}}}}"#,
                STANDARD.encode("u:p")
            ),
        )
        .unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        let c = credentials_from_config(&json, "example.com", &no_helper)
            .unwrap()
            .unwrap();
        assert_eq!(c.basic_header(), format!("Basic {}", STANDARD.encode("u:p")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_config_errors() {
        let err = credentials_from_config("not json", "x", &no_helper)
            .unwrap_err()
            .to_string();
        assert!(err.contains("invalid docker config"), "{err}");
    }

    #[test]
    fn rejects_bad_helper_names_without_running_them() {
        let ran = RefCell::new(false);
        let runner = |_: &str, _: &str| -> Result<Option<Credentials>> {
            *ran.borrow_mut() = true;
            Ok(None)
        };
        for name in ["../evil", "a b", "x;rm", "a/b", ""] {
            let json = format!(r#"{{"credHelpers":{{"ghcr.io":"{name}"}}}}"#);
            assert!(
                credentials_from_config(&json, "ghcr.io", &runner).is_err(),
                "{name}"
            );
            let json = format!(r#"{{"credsStore":"{name}"}}"#);
            let r = credentials_from_config(&json, "ghcr.io", &runner);
            assert!(r.is_err() || name.is_empty(), "{name}");
        }
        assert!(!*ran.borrow());
        assert!(validate_helper_name("osxkeychain").is_ok());
        assert!(validate_helper_name("ecr-login").is_ok());
        assert!(validate_helper_name("desktop.exe_1").is_ok());
        assert!(run_credential_helper("../evil", "x").is_err());
    }

    #[test]
    fn credentials_debug_redacts_password() {
        let c = Credentials {
            username: "alice".into(),
            password: "hunter2".into(),
        };
        let shown = format!("{c:?}");
        assert!(shown.contains("alice"));
        assert!(!shown.contains("hunter2"), "{shown}");
        let t = TokenResponse {
            token: Some("sekrit-token".into()),
            access_token: Some("sekrit-access".into()),
        };
        let shown = format!("{t:?}");
        assert!(!shown.contains("sekrit"), "{shown}");
    }

    #[test]
    fn rejects_insecure_token_realms() {
        let challenge = |realm: &str| Challenge {
            scheme: "Bearer".into(),
            params: [("realm".to_string(), realm.to_string())].into(),
        };
        assert!(token_url(&challenge("https://auth.example.com/token"), "s").is_ok());
        assert!(token_url(&challenge("http://127.0.0.1:5000/token"), "s").is_ok());
        assert!(token_url(&challenge("http://localhost:5000/token"), "s").is_ok());
        assert!(token_url(&challenge("http://auth.example.com/token"), "s").is_err());
        assert!(token_url(&challenge("ftp://127.0.0.1/token"), "s").is_err());
        assert!(token_url(&challenge("/token"), "s").is_err());
    }

    #[test]
    fn secure_url_rules() {
        assert!(ensure_secure_url("https://ghcr.io/v2/").is_ok());
        assert!(ensure_secure_url("http://[::1]:5000/v2/").is_ok());
        assert!(ensure_secure_url("http://ghcr.io/v2/").is_err());
        assert!(ensure_secure_url("http://127.0.0.1.evil.com/v2/").is_err());
    }

    #[cfg(unix)]
    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script);
        c
    }

    #[cfg(unix)]
    #[test]
    fn helper_output_is_parsed() {
        let mut cmd = sh(r#"cat >/dev/null; echo '{"Username":"u","Secret":"p"}'"#);
        let c = run_helper_command(&mut cmd, "ghcr.io", Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!((c.username.as_str(), c.password.as_str()), ("u", "p"));
    }

    #[cfg(unix)]
    #[test]
    fn hung_helper_is_killed() {
        let mut cmd = sh("sleep 30");
        let started = Instant::now();
        let err = run_helper_command(&mut cmd, "ghcr.io", Duration::from_millis(200))
            .unwrap_err()
            .to_string();
        assert!(err.contains("timed out"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn missing_helper_binary_is_no_credentials() {
        let mut cmd = Command::new("docker-credential-definitely-not-installed");
        assert!(run_helper_command(&mut cmd, "x", Duration::from_secs(1))
            .unwrap()
            .is_none());
    }
}
