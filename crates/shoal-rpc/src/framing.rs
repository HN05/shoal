//! The LSP base protocol's framing, which `shoal rpc` and `shoal lsp` share:
//! a `Content-Length` header giving the UTF-8 body's length in bytes, a
//! blank line, then exactly that many bytes of JSON.
use std::fmt;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The largest message body a connection accepts.
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

/// The most bytes a message's header lines may take together.
pub const MAX_HEADER_BYTES: usize = 8 * 1024;

const CONTENT_LENGTH: &str = "content-length";

#[derive(Debug)]
pub enum FrameError {
    /// The header breaks the framing rules, so the stream cannot be read on.
    Malformed(String),
    TooLarge {
        length: usize,
    },
    /// The input ended inside a message.
    Truncated,
    Io(std::io::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(reason) => write!(f, "malformed message header: {reason}"),
            Self::TooLarge { length } => write!(
                f,
                "a message of {length} bytes exceeds the limit of {MAX_BODY_BYTES} bytes"
            ),
            Self::Truncated => f.write_str("the input ended inside a message"),
            Self::Io(error) => write!(f, "reading a message failed: {error}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// The next message's body, or none where the input ends between messages.
pub async fn read_frame(
    reader: &mut (impl AsyncBufRead + Unpin),
) -> Result<Option<Vec<u8>>, FrameError> {
    let Some(length) = read_header(reader).await? else {
        return Ok(None);
    };
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
            FrameError::Truncated
        } else {
            FrameError::Io(error)
        }
    })?;
    Ok(Some(body))
}

/// The body length a header gives, or none at the end of the input.
async fn read_header(
    reader: &mut (impl AsyncBufRead + Unpin),
) -> Result<Option<usize>, FrameError> {
    let mut length = None;
    let mut read = 0;
    loop {
        let mut line = Vec::new();
        let limit = (MAX_HEADER_BYTES - read + 1) as u64;
        let count = (&mut *reader)
            .take(limit)
            .read_until(b'\n', &mut line)
            .await
            .map_err(FrameError::Io)?;
        read += count;
        if count == 0 {
            return match read {
                0 => Ok(None),
                _ => Err(FrameError::Truncated),
            };
        }
        if read > MAX_HEADER_BYTES {
            return Err(FrameError::Malformed(format!(
                "the header exceeds {MAX_HEADER_BYTES} bytes"
            )));
        }
        let Some(line) = line.strip_suffix(b"\r\n") else {
            return match line.last() {
                Some(b'\n') => Err(FrameError::Malformed(
                    "a header line ends without \\r\\n".into(),
                )),
                _ => Err(FrameError::Truncated),
            };
        };
        if line.is_empty() {
            return match length {
                Some(length) => Ok(Some(length)),
                None => Err(FrameError::Malformed("no Content-Length header".into())),
            };
        }
        if let Some(value) = header_value(line, CONTENT_LENGTH)? {
            length = Some(parse_length(value)?);
        }
    }
}

/// The value of `line` when it is the header `name`, which compares
/// without regard to case.
fn header_value<'a>(line: &'a [u8], name: &str) -> Result<Option<&'a str>, FrameError> {
    let line = std::str::from_utf8(line)
        .map_err(|_| FrameError::Malformed("a header line is not UTF-8".into()))?;
    let Some((field, value)) = line.split_once(':') else {
        return Err(FrameError::Malformed(format!("`{line}` is no header")));
    };
    Ok(field.eq_ignore_ascii_case(name).then(|| value.trim()))
}

fn parse_length(value: &str) -> Result<usize, FrameError> {
    let length: usize = value
        .parse()
        .map_err(|_| FrameError::Malformed(format!("`{value}` is no Content-Length")))?;
    if length > MAX_BODY_BYTES {
        return Err(FrameError::TooLarge { length });
    }
    Ok(length)
}

pub async fn write_frame(
    writer: &mut (impl AsyncWrite + Unpin),
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(body).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests;
