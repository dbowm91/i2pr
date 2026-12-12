//! In-process retrieval of a shipped addressbook subscription page.
//!
//! The subscription URLs are operator configuration. This module turns one
//! URL plus a stored destination into a streaming HTTP request, and it
//! decides when the returned bytes are a hosts page. It opens no socket.

#![forbid(unsafe_code)]

use i2pr_addressbook::ingest_subscription_body;
use i2pr_netdb::DestinationHash;
use i2pr_proto::Destination;

use crate::ntcp2_inbound_log;

/// Largest subscription body retained from one indexer response.
pub const MAX_INDEXER_RESPONSE_BYTES: usize = 262_144;
/// Largest hosts-file seed the address book will read at startup.
pub const MAX_INDEXER_SEED_BYTES: usize = 65_536;
/// Host lines copied from one retrieved page into the address book.
pub const MAX_INDEXER_INGEST_LINES: usize = 1000;

/// One indexer the trial destination will open a stream to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexerPageTarget {
    /// Short token safe to log (`notbob`, `i2p-projekt`).
    pub label: String,
    /// Hostname placed in the HTTP `Host` header.
    pub host: String,
    /// Origin-form request path.
    pub path: String,
    /// Destination the address book stored for `host`.
    pub destination: DestinationHash,
}

/// Parsed HTTP response, or a reason to keep reading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IndexerHttpView {
    /// Headers or the declared body are not complete yet.
    Incomplete,
    /// A status line and a bounded body are available.
    Complete { status: u16, body: Vec<u8> },
    /// The bytes are not an HTTP response.
    Unusable,
}

/// Accumulates one indexer HTTP response.
#[derive(Clone, Debug, Default)]
pub struct IndexerResponseBuffer {
    raw: Vec<u8>,
}

impl IndexerResponseBuffer {
    /// Appends inbound streaming bytes, dropping anything past the cap.
    pub fn push(&mut self, bytes: &[u8]) {
        let room = MAX_INDEXER_RESPONSE_BYTES.saturating_sub(self.raw.len());
        let take = room.min(bytes.len());
        self.raw.extend_from_slice(&bytes[..take]);
    }

    /// Whether any body byte has arrived after the header block.
    pub fn has_body(&self) -> bool {
        find_header_end(&self.raw)
            .is_some_and(|header_end| self.raw.len() > header_end.saturating_add(4))
    }

    /// Interprets the bytes accumulated so far.
    pub fn view(&self) -> IndexerHttpView {
        let Some(header_end) = find_header_end(&self.raw) else {
            if self.raw.len() >= 64 * 1024 {
                return IndexerHttpView::Unusable;
            }
            return IndexerHttpView::Incomplete;
        };
        let header = &self.raw[..header_end];
        let Some(status) = status_code(header) else {
            return IndexerHttpView::Unusable;
        };
        let body_at = header_end.saturating_add(4);
        let body = if body_at >= self.raw.len() {
            &[][..]
        } else {
            &self.raw[body_at..]
        };
        if status != 200 {
            return IndexerHttpView::Complete {
                status,
                body: Vec::new(),
            };
        }
        match content_length(header) {
            Some(length) => {
                let wanted = length.min(MAX_INDEXER_RESPONSE_BYTES);
                if body.len() < wanted && self.raw.len() < MAX_INDEXER_RESPONSE_BYTES {
                    IndexerHttpView::Incomplete
                } else {
                    let end = body.len().min(wanted);
                    IndexerHttpView::Complete {
                        status,
                        body: body[..end].to_vec(),
                    }
                }
            }
            None if self.raw.len() >= MAX_INDEXER_RESPONSE_BYTES => IndexerHttpView::Complete {
                status,
                body: body.to_vec(),
            },
            None => IndexerHttpView::Incomplete,
        }
    }

    /// Treats the bytes on hand as the whole response. Used when the peer
    /// sends no content length and then goes quiet.
    pub fn finish(&self) -> IndexerHttpView {
        match self.view() {
            IndexerHttpView::Incomplete => {
                let Some(header_end) = find_header_end(&self.raw) else {
                    return IndexerHttpView::Incomplete;
                };
                let Some(status) = status_code(&self.raw[..header_end]) else {
                    return IndexerHttpView::Unusable;
                };
                let body_at = header_end.saturating_add(4);
                let body = if body_at >= self.raw.len() {
                    Vec::new()
                } else {
                    self.raw[body_at..].to_vec()
                };
                IndexerHttpView::Complete { status, body }
            }
            other => other,
        }
    }
}

/// Splits a subscription URL into a lowercase host and an origin-form path.
pub fn subscription_endpoint(url: &str) -> Option<(String, String)> {
    let rest = if url.len() >= 8 && url[..8].eq_ignore_ascii_case("https://") {
        &url[8..]
    } else if url.len() >= 7 && url[..7].eq_ignore_ascii_case("http://") {
        &url[7..]
    } else {
        return None;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return None;
    }
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    if !host.to_ascii_lowercase().ends_with(".i2p") {
        return None;
    }
    let mut path = if end == rest.len() {
        "/".to_owned()
    } else {
        rest[end..].split('#').next().unwrap_or("/").to_owned()
    };
    if path.is_empty() || path.starts_with('#') {
        path = "/".to_owned();
    }
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    Some((host.to_ascii_lowercase(), path))
}

/// Token used in logs and evidence. Dots in the hostname stay, so
/// `i2p-projekt.i2p` becomes `i2p-projekt`.
pub fn indexer_label(host: &str) -> Option<String> {
    let label = host.strip_suffix(".i2p")?;
    if label.is_empty()
        || label.len() > 32
        || !label.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'.'
        })
    {
        return None;
    }
    Some(label.to_owned())
}

/// Builds one streaming target from a subscription URL and stored destination text.
pub fn target_from_subscription(url: &str, destination_text: &str) -> Option<IndexerPageTarget> {
    let (host, path) = subscription_endpoint(url)?;
    let label = indexer_label(&host)?;
    let bytes = i2pr_api::sam::base64::decode(destination_text, 4096).ok()?;
    let destination = Destination::decode(&bytes, 4096).ok()?;
    let hash = destination.hash().ok()?;
    Some(IndexerPageTarget {
        label,
        host,
        path,
        destination: DestinationHash::from_hash(hash),
    })
}

/// Origin-form GET for one subscription page.
pub fn indexer_http_request(host: &str, path: &str) -> Vec<u8> {
    format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept-Encoding: identity\r\n\r\n"
    )
    .into_bytes()
}

/// Keeps at most `max_lines` valid `hostname=destination` lines.
pub fn bounded_subscription_body(body: &[u8], max_lines: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut count = 0usize;
    if max_lines == 0 {
        return (out, count);
    }
    for line in body.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        if ingest_subscription_body(line).is_err() {
            continue;
        }
        out.extend_from_slice(line);
        out.push(b'\n');
        count += 1;
        if count == max_lines {
            break;
        }
    }
    (out, count)
}

/// Logs one retrieved indexer page. The line carries the short label and an
/// 8-character destination prefix.
pub fn log_indexer_page_retrieved(
    target: &IndexerPageTarget,
    status: u16,
    body_bytes: usize,
    entries: usize,
    transport: &str,
) {
    tracing::info!(
        tier = "ntcp2-indexer",
        indexer = %target.label,
        page_retrieved = 1_u8,
        http_status = status,
        body_bytes,
        entries,
        destination_prefix = %ntcp2_inbound_log::peer_hash_prefix(target.destination.as_bytes()),
        first_hop_transport = transport,
        "indexer page retrieved"
    );
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

fn status_code(header: &[u8]) -> Option<u16> {
    let line = header.split(|byte| *byte == b'\n').next()?;
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let text = std::str::from_utf8(line).ok()?;
    let mut parts = text.split_whitespace();
    let version = parts.next()?;
    if !version.starts_with("HTTP/1.") {
        return None;
    }
    parts.next()?.parse().ok()
}

fn content_length(header: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(header).ok()?;
    for line in text.split("\r\n") {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("content-length") {
            return value.trim().parse().ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_endpoint_keeps_the_shipped_paths() {
        assert_eq!(
            subscription_endpoint("http://notbob.i2p/hosts.txt"),
            Some(("notbob.i2p".to_owned(), "/hosts.txt".to_owned()))
        );
        assert_eq!(
            subscription_endpoint("http://i2p-projekt.i2p/hosts.txt"),
            Some(("i2p-projekt.i2p".to_owned(), "/hosts.txt".to_owned()))
        );
        assert_eq!(indexer_label("notbob.i2p").as_deref(), Some("notbob"));
        assert_eq!(
            indexer_label("i2p-projekt.i2p").as_deref(),
            Some("i2p-projekt")
        );
        assert!(subscription_endpoint("http://example.com/hosts.txt").is_none());
        assert!(indexer_label("NotBob.i2p").is_none());
    }

    #[test]
    fn http_view_waits_for_the_declared_body() {
        let mut buffer = IndexerResponseBuffer::default();
        buffer.push(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello");
        assert_eq!(buffer.view(), IndexerHttpView::Incomplete);
        buffer.push(b" world");
        assert_eq!(
            buffer.view(),
            IndexerHttpView::Complete {
                status: 200,
                body: b"hello world".to_vec(),
            }
        );
    }

    #[test]
    fn non_success_status_does_not_keep_a_body() {
        let mut buffer = IndexerResponseBuffer::default();
        buffer.push(b"HTTP/1.1 404 Not Found\r\nContent-Length: 3\r\n\r\nnope");
        assert_eq!(
            buffer.view(),
            IndexerHttpView::Complete {
                status: 404,
                body: Vec::new(),
            }
        );
    }

    #[test]
    fn bounded_body_keeps_valid_lines_only() {
        let mut destination = vec![0u8; 384];
        destination.extend_from_slice(&[5u8, 0, 4, 0, 7, 0, 4]);
        let text = i2pr_api::sam::base64::encode(&destination);
        let raw = format!("# comment\nnotbob.i2p={text}\nbad line\ni2p-projekt.i2p={text}\n");
        let (body, count) = bounded_subscription_body(raw.as_bytes(), 1);
        assert_eq!(count, 1);
        assert!(body.starts_with(b"notbob.i2p="));
        assert!(!body.windows(12).any(|window| window == b"i2p-projekt"));
    }

    #[test]
    fn request_names_the_host_and_path() {
        let request = indexer_http_request("notbob.i2p", "/hosts.txt");
        let text = String::from_utf8(request).expect("ascii");
        assert!(text.starts_with("GET /hosts.txt HTTP/1.1\r\n"));
        assert!(text.contains("Host: notbob.i2p\r\n"));
        assert!(text.contains("Accept-Encoding: identity\r\n"));
    }
}
