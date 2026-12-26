use reqwest::Url;

/// The end of an address, with names made safe.
pub fn endpoint(parts: &[&str], query: &[(&str, &str)]) -> String {
    let mut url = Url::parse("http://server").expect("a valid address");
    if let Ok(mut path) = url.path_segments_mut() {
        path.clear().extend(parts);
    }
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    let path = url.path().trim_start_matches('/');
    match url.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.into(),
    }
}

#[cfg(test)]
#[path = "endpoint_test.rs"]
mod tests;
