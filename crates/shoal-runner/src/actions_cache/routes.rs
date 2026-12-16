use hyper::Method;

use super::selection::EntryId;

const BASE: &str = "/_apis/artifactcache/";

/// A request of forgejo-runner's cache protocol, which its proxy forwards
/// without its own path prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Look up the entry to restore for the query's keys and version.
    Find {
        keys: Vec<String>,
        version: String,
    },
    Reserve,
    /// A chunk of an entry's archive.
    Upload(EntryId),
    Commit(EntryId),
    Download(EntryId),
    /// Delete entries, which the protocol names and no client sends.
    Clean,
}

/// The route of `method` on `path` with `query`, or `None` for one the
/// protocol does not have.
pub fn route(method: &Method, path: &str, query: Option<&str>) -> Option<Route> {
    let rest = path.strip_prefix(BASE)?;
    let id = |tail: &str| EntryId::parse(tail);
    match (method, rest.split_once('/')) {
        (&Method::GET, None) if rest == "cache" => Some(find(query.unwrap_or_default())),
        (&Method::POST, None) if rest == "caches" => Some(Route::Reserve),
        (&Method::POST, None) if rest == "clean" => Some(Route::Clean),
        (&Method::PATCH, Some(("caches", tail))) => id(tail).map(Route::Upload),
        (&Method::POST, Some(("caches", tail))) => id(tail).map(Route::Commit),
        (&Method::GET, Some(("artifacts", tail))) => id(tail).map(Route::Download),
        _ => None,
    }
}

/// Keys match whatever their case, as on the forge's own cache server.
fn find(query: &str) -> Route {
    let mut route = (Vec::new(), String::new());
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        match &*name {
            "keys" => route.0 = value.split(',').map(str::to_lowercase).collect(),
            "version" => route.1 = value.into_owned(),
            _ => {}
        }
    }
    Route::Find {
        keys: route.0,
        version: route.1,
    }
}

/// The first byte of a chunk, from its `Content-Range` of the form
/// `bytes 0-99/*`.
pub fn chunk_start(content_range: &str) -> Option<u64> {
    let range = content_range.strip_prefix("bytes ")?;
    let (start, _) = range.split_once('-')?;
    start.parse().ok()
}

#[cfg(test)]
mod tests;
