//! Bounded async HTTP/1.1 client over `tokio::net::TcpStream` for LAN filter
//! bundle transfer (`GET /v1/filter-bundle/{bundle_id}` and `POST /v1/filter-bundle`).
//!
//! Runs purely on the actor's single-threaded `tokio` runtime with zero extra
//! OS threads and enforces the `8 MiB` response/request cap on the wire.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::LanError;

/// Maximum HTTP response header section size (16 KiB).
const MAX_HEADER_BYTES: usize = 16 * 1024;
/// Default I/O timeout for LAN HTTP requests.
const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(15);

/// Parsed minimal HTTP/1.1 response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub retry_after_secs: Option<u64>,
    pub body: Vec<u8>,
}

/// Sends an authenticated `GET` request to `addr` and reads at most `max_body_bytes`.
pub async fn http_get(
    addr: SocketAddr,
    path: &str,
    pin: &str,
    max_body_bytes: usize,
) -> Result<HttpResponse, LanError> {
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {pin}\r\nConnection: close\r\n\r\n"
    );
    send_request(addr, request.as_bytes(), &[], max_body_bytes).await
}

/// Sends an authenticated `POST` JSON request to `addr` and reads at most `max_body_bytes`.
pub async fn http_post_json(
    addr: SocketAddr,
    path: &str,
    pin: &str,
    body: &[u8],
    max_body_bytes: usize,
) -> Result<HttpResponse, LanError> {
    let header = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {pin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    send_request(addr, header.as_bytes(), body, max_body_bytes).await
}

async fn send_request(
    addr: SocketAddr,
    header_bytes: &[u8],
    body_bytes: &[u8],
    max_body_bytes: usize,
) -> Result<HttpResponse, LanError> {
    tokio::time::timeout(HTTP_IO_TIMEOUT, async {
        let mut stream = TcpStream::connect(addr)
            .await
            .map_err(|err| LanError::Io(format!("HTTP connect to {addr} failed: {err}")))?;
        stream
            .write_all(header_bytes)
            .await
            .map_err(|err| LanError::Io(format!("HTTP write header failed: {err}")))?;
        if !body_bytes.is_empty() {
            stream
                .write_all(body_bytes)
                .await
                .map_err(|err| LanError::Io(format!("HTTP write body failed: {err}")))?;
        }
        stream
            .flush()
            .await
            .map_err(|err| LanError::Io(format!("HTTP flush failed: {err}")))?;

        read_response(&mut stream, max_body_bytes).await
    })
    .await
    .map_err(|_| LanError::Io(format!("HTTP request to {addr} timed out")))?
}

async fn read_response(
    stream: &mut TcpStream,
    max_body_bytes: usize,
) -> Result<HttpResponse, LanError> {
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];

    // Read until `\r\n\r\n` header terminator.
    let header_end = loop {
        if let Some(pos) = find_header_end(&raw) {
            break pos;
        }
        if raw.len() >= MAX_HEADER_BYTES {
            return Err(LanError::Protocol(
                "HTTP response headers exceeded 16 KiB limit".to_owned(),
            ));
        }
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|err| LanError::Io(format!("HTTP read header failed: {err}")))?;
        if n == 0 {
            return Err(LanError::Protocol(
                "unexpected EOF while reading HTTP response headers".to_owned(),
            ));
        }
        raw.extend_from_slice(&chunk[..n]);
    };

    let header_str = std::str::from_utf8(&raw[..header_end])
        .map_err(|err| LanError::Protocol(format!("invalid UTF-8 in HTTP headers: {err}")))?;
    let mut lines = header_str.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| LanError::Protocol("missing HTTP status line".to_owned()))?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| LanError::Protocol(format!("malformed HTTP status line: {status_line}")))?
        .parse()
        .map_err(|_| LanError::Protocol(format!("invalid HTTP status code: {status_line}")))?;

    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    let mut retry_after_secs: Option<u64> = None;

    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim();
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                content_length = Some(value.parse::<usize>().map_err(|_| {
                    LanError::Protocol(format!("invalid Content-Length '{value}'"))
                })?);
            } else if name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            } else if name.eq_ignore_ascii_case("retry-after") {
                retry_after_secs = value.parse::<u64>().ok();
            }
        }
    }

    if let Some(len) = content_length
        && len > max_body_bytes
    {
        return Err(LanError::PayloadTooLarge {
            actual: len,
            max: max_body_bytes,
        });
    }

    let mut body_buf = raw.split_off(header_end + 4);

    if is_chunked {
        let mut wire = body_buf;
        let max_wire = max_body_bytes.saturating_add(64 * 1024);
        loop {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|err| LanError::Io(format!("HTTP read chunked body failed: {err}")))?;
            if n == 0 {
                break;
            }
            if wire.len().saturating_add(n) > max_wire {
                return Err(LanError::PayloadTooLarge {
                    actual: wire.len().saturating_add(n),
                    max: max_body_bytes,
                });
            }
            wire.extend_from_slice(&chunk[..n]);
        }
        let decoded = decode_chunked(&wire, max_body_bytes)?;
        return Ok(HttpResponse {
            status,
            retry_after_secs,
            body: decoded,
        });
    }

    if let Some(expected_len) = content_length {
        if body_buf.len() > expected_len {
            body_buf.truncate(expected_len);
        }
        while body_buf.len() < expected_len {
            let remaining = expected_len - body_buf.len();
            let to_read = remaining.min(chunk.len());
            let n = stream
                .read(&mut chunk[..to_read])
                .await
                .map_err(|err| LanError::Io(format!("HTTP read body failed: {err}")))?;
            if n == 0 {
                return Err(LanError::Protocol(
                    "unexpected EOF before Content-Length satisfied".to_owned(),
                ));
            }
            body_buf.extend_from_slice(&chunk[..n]);
        }
    } else {
        // Read until EOF (`Connection: close`), strictly enforcing `max_body_bytes`.
        loop {
            if body_buf.len() > max_body_bytes {
                return Err(LanError::PayloadTooLarge {
                    actual: body_buf.len(),
                    max: max_body_bytes,
                });
            }
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|err| LanError::Io(format!("HTTP read body failed: {err}")))?;
            if n == 0 {
                break;
            }
            if body_buf.len().saturating_add(n) > max_body_bytes {
                return Err(LanError::PayloadTooLarge {
                    actual: body_buf.len().saturating_add(n),
                    max: max_body_bytes,
                });
            }
            body_buf.extend_from_slice(&chunk[..n]);
        }
    }

    Ok(HttpResponse {
        status,
        retry_after_secs,
        body: body_buf,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn decode_chunked(wire: &[u8], max_body_bytes: usize) -> Result<Vec<u8>, LanError> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    loop {
        let Some(rel_crlf) = wire[idx..].windows(2).position(|w| w == b"\r\n") else {
            return Err(LanError::Protocol("malformed chunked header".to_owned()));
        };
        let size_line = std::str::from_utf8(&wire[idx..idx + rel_crlf])
            .map_err(|_| LanError::Protocol("non-UTF-8 chunk size".to_owned()))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .map_err(|_| LanError::Protocol(format!("invalid chunk size '{size_hex}'")))?;
        idx += rel_crlf + 2;
        if chunk_len == 0 {
            break;
        }
        if out.len().saturating_add(chunk_len) > max_body_bytes {
            return Err(LanError::PayloadTooLarge {
                actual: out.len().saturating_add(chunk_len),
                max: max_body_bytes,
            });
        }
        if idx.saturating_add(chunk_len).saturating_add(2) > wire.len() {
            return Err(LanError::Protocol("truncated chunked body".to_owned()));
        }
        out.extend_from_slice(&wire[idx..idx + chunk_len]);
        idx += chunk_len + 2;
    }
    Ok(out)
}
