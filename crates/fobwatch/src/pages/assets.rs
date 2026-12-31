//! The style, the script and the icon of the pages.

use std::hash::{DefaultHasher, Hash, Hasher};

use laravel::embed::Embedded;
use laravel::prelude::*;

static PUBLIC: Embedded = laravel::embed!("resources/public");

/// Serves a file. This is outside the web group, because a file needs no session, and it says nothing about the tasks.
pub async fn show(Params(file): Params<String>, request: Request) -> laravel::Result<Response> {
    let bytes = PUBLIC.get(&file).or_abort(404)?;
    let kind = match file.rsplit_once('.') {
        Some((_, "css")) => "text/css; charset=utf-8",
        Some((_, "js")) => "text/javascript; charset=utf-8",
        Some((_, "svg")) => "image/svg+xml",
        _ => "application/octet-stream",
    };
    let tag = format!("\"{}\"", hash(bytes));
    if request.header("if-none-match") == Some(tag.as_str()) {
        return Ok((StatusCode::NOT_MODIFIED, [("etag", tag)]).into_response());
    }
    let headers = [
        ("content-type", kind.to_owned()),
        // The address changes with the content.
        ("cache-control", "public, max-age=31536000, immutable".to_owned()),
        ("etag", tag),
    ];

    Ok((headers, bytes).into_response())
}

pub(super) fn url(file: &str) -> laravel::Result<String> {
    let version = hash(PUBLIC.get(file).unwrap_or_default());

    Ok(format!("{}?v={version}", route!(show, file)?))
}

fn hash(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);

    format!("{:016x}", hasher.finish())
}
