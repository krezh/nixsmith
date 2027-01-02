use async_compression::tokio::bufread::{BzDecoder, XzDecoder, ZstdDecoder};
use reqwest::Url;
use tokio::io::{AsyncBufRead, AsyncRead};

use crate::{NarInfo, Upstream};

pub type Reader = Box<dyn AsyncRead + Send + Unpin>;

/// Where to get the NAR. Nothing if that is not at the upstream cache itself.
pub fn file_url(upstream: &Upstream, answer: &NarInfo) -> Option<Url> {
    let address = Url::parse(&format!("{}/", upstream.url.trim_end_matches('/'))).ok()?;
    let file = address.join(answer.file_url()?).ok()?;
    (file.origin() == address.origin()).then_some(file)
}

pub fn can_decompress(compression: &str) -> bool {
    matches!(compression, "none" | "bzip2" | "xz" | "zstd")
}

/// A file can consist of several compressed ones, as those of Nixsmith do.
pub fn decompress(
    compression: &str,
    file: impl AsyncBufRead + Send + Unpin + 'static,
) -> Option<Reader> {
    macro_rules! all_members {
        ($decoder:ident) => {{
            let mut decoder = $decoder::new(file);
            decoder.multiple_members(true);
            Box::new(decoder)
        }};
    }
    Some(match compression {
        "none" => Box::new(file),
        "bzip2" => all_members!(BzDecoder),
        "xz" => all_members!(XzDecoder),
        "zstd" => all_members!(ZstdDecoder),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
