use anyhow::{Context, Result};

/// The level for a body the poll replaces as often as its item changes:
/// JSON of this kind shrinks several times over at the fastest one.
const LEVEL: i32 = 1;

/// A response's body as the memory keeps it, since the text takes several
/// times the bytes, and its parsed JSON several times the text's.
pub(super) struct Body {
    compressed: Box<[u8]>,
    length: usize,
}

impl Body {
    pub fn compress(text: &str) -> Result<Self> {
        let compressed =
            zstd::bulk::compress(text.as_bytes(), LEVEL).context("compress a forge response")?;
        Ok(Self {
            compressed: compressed.into(),
            length: text.len(),
        })
    }

    pub fn text(&self) -> Result<String> {
        let text = zstd::bulk::decompress(&self.compressed, self.length)
            .context("decompress a forge response")?;
        String::from_utf8(text).context("read a remembered forge response")
    }

    #[cfg(test)]
    pub fn kept_bytes(&self) -> usize {
        self.compressed.len()
    }
}
