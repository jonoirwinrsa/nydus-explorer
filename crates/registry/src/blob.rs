use anyhow::{anyhow, bail, Context, Result};
use std::sync::Mutex;

use crate::client::Client;
use crate::digest::validate_blob_id;
use crate::reference::Reference;

pub struct BlobReader {
    client: Mutex<Client>,
}

impl BlobReader {
    /// Prepares authenticated access to the blobs of `reference`'s repository.
    pub fn connect(reference: &str) -> Result<BlobReader> {
        let parsed = Reference::parse(reference)?;
        Ok(BlobReader {
            client: Mutex::new(Client::new(&parsed)),
        })
    }

    /// Reads `len` bytes at `offset` from blob `sha256:<blob_id>` with an HTTP range request.
    ///
    /// Requires a `206 Partial Content` response of exactly `len` bytes; a server that ignores
    /// `Range` (200) is an error rather than a silent full-blob download.
    pub fn read_range(&self, blob_id: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        validate_blob_id(blob_id)?;
        if len == 0 {
            return Ok(Vec::new());
        }
        let digest = format!("sha256:{blob_id}");
        let mut resp = {
            let mut client = self
                .client
                .lock()
                .map_err(|_| anyhow!("registry client poisoned"))?;
            client.blob_range(&digest, offset, len)?
        };
        let status = resp.status().as_u16();
        if status != 206 {
            bail!("blob {blob_id}: expected 206 Partial Content for range request, got HTTP {status}");
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(len.saturating_add(1))
            .read_to_vec()
            .with_context(|| format!("reading range of blob {blob_id}"))?;
        if body.len() as u64 != len {
            bail!(
                "blob {blob_id}: range returned {} bytes, expected {len}",
                body.len()
            );
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Response, TestServer};

    const ID: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn serve(blob: Vec<u8>, honor_range: bool) -> TestServer {
        TestServer::start(move |req| {
            let range = req
                .header("range")
                .and_then(|v| v.strip_prefix("bytes="))
                .map(|v| {
                    let (a, b) = v.split_once('-').unwrap();
                    (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())
                });
            match range {
                Some((a, b)) if honor_range => Response::new(206, blob[a..=b].to_vec()),
                _ => Response::new(200, blob.clone()),
            }
        })
    }

    #[test]
    fn reads_exact_range() {
        let blob: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
        let server = serve(blob.clone(), true);
        let reader = BlobReader::connect(&server.reference()).unwrap();
        assert_eq!(reader.read_range(ID, 100, 300).unwrap(), blob[100..400]);
        assert!(reader.read_range(ID, 0, 0).unwrap().is_empty());
        let reqs = server.requests();
        assert_eq!(reqs[0].header("range"), Some("bytes=100-399"));
        assert_eq!(reqs[0].path, format!("/v2/repo/img/blobs/sha256:{ID}"));
    }

    #[test]
    fn server_ignoring_range_is_an_error() {
        let server = serve(vec![1; 100], false);
        let reader = BlobReader::connect(&server.reference()).unwrap();
        let err = reader.read_range(ID, 10, 20).unwrap_err().to_string();
        assert!(err.contains("206"), "{err}");
    }

    #[test]
    fn short_range_is_an_error() {
        let server = TestServer::start(|_| Response::new(206, vec![0u8; 5]));
        let reader = BlobReader::connect(&server.reference()).unwrap();
        let err = reader.read_range(ID, 0, 10).unwrap_err().to_string();
        assert!(err.contains("expected 10"), "{err}");
    }

    #[test]
    fn malformed_blob_ids_and_overflowing_ranges_are_rejected() {
        let server = serve(vec![1; 100], true);
        let reader = BlobReader::connect(&server.reference()).unwrap();
        assert!(reader.read_range("abc", 0, 1).is_err());
        assert!(reader.read_range(&format!("{ID}/../x"), 0, 1).is_err());
        assert!(reader.read_range(ID, u64::MAX, 2).is_err());
        assert!(server.requests().is_empty());
    }

    #[test]
    fn reader_is_send_sync() {
        fn check<T: Send + Sync>() {}
        check::<BlobReader>();
    }
}
