//! What the regeneration command prints about the public API's coverage of
//! the daemon's requests.
use std::{collections::BTreeMap, fmt::Write as _};

use shoal_rpc::coverage::{Coverage, Request};

/// One line counting the requests of each coverage.
pub fn summary(requests: &[Request]) -> String {
    let count = |matches: fn(&Coverage) -> bool| {
        (requests.iter())
            .filter(|request| matches(&request.coverage))
            .count()
    };
    let exposed = count(|coverage| matches!(coverage, Coverage::Exposed(_)));
    let planned = count(|coverage| matches!(coverage, Coverage::Planned));
    let excluded = count(|coverage| matches!(coverage, Coverage::Excluded(_)));
    format!(
        "The public API sends {exposed} of the daemon's {} requests; {planned} are planned and \
         {excluded} excluded. `-- --coverage` lists them.",
        requests.len()
    )
}

/// Every request, grouped by its coverage: an exposed one with the methods
/// that send it, an excluded one under its reason.
pub fn listing(requests: &[Request]) -> String {
    let mut exposed = Vec::new();
    let mut planned = Vec::new();
    let mut excluded: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for request in requests {
        match request.coverage {
            Coverage::Exposed(methods) => exposed.push((request.name, methods.join(", "))),
            Coverage::Planned => planned.push(request.name),
            Coverage::Excluded(reason) => excluded.entry(reason).or_default().push(request.name),
        }
    }
    let mut listing = String::new();
    let _ = writeln!(listing, "Exposed ({}):", exposed.len());
    for (request, methods) in exposed {
        let _ = writeln!(listing, "  {request}: {methods}");
    }
    let _ = writeln!(listing, "Planned ({}):", planned.len());
    for request in planned {
        let _ = writeln!(listing, "  {request}");
    }
    let count: usize = excluded.values().map(Vec::len).sum();
    let _ = writeln!(listing, "Excluded ({count}):");
    for (reason, requests) in excluded {
        let _ = writeln!(listing, "  Because {reason}:");
        for request in requests {
            let _ = writeln!(listing, "    {request}");
        }
    }
    listing
}

#[cfg(test)]
mod tests;
