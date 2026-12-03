//! The hub's stylesheet, scripts, fonts and images, built into mixtaped from
//! `crates/mixtape-web/static/` so Local Mixtape looks exactly like the hub: one copy, two
//! builds.

use axum::extract::Path;
use axum::http::header;
use axum::response::{IntoResponse, Response};

macro_rules! hub {
    ($file:literal) => {
        include_bytes!(concat!("../../../mixtape-web/static/", $file))
    };
}

const FILES: &[(&str, &str, &[u8])] = &[
    (
        "mixtape.css",
        "text/css; charset=utf-8",
        hub!("mixtape.css"),
    ),
    (
        "mixtape.js",
        "text/javascript; charset=utf-8",
        hub!("mixtape.js"),
    ),
    (
        "htmx.min.js",
        "text/javascript; charset=utf-8",
        hub!("htmx.min.js"),
    ),
    ("mark.svg", "image/svg+xml", hub!("mark.svg")),
    ("emblem.svg", "image/svg+xml", hub!("emblem.svg")),
    ("logo.png", "image/png", hub!("logo.png")),
    ("favicon.png", "image/png", hub!("favicon.png")),
    ("fonts/inter.woff2", "font/woff2", hub!("fonts/inter.woff2")),
    (
        "fonts/alfa-slab-one.woff2",
        "font/woff2",
        hub!("fonts/alfa-slab-one.woff2"),
    ),
    (
        "fonts/ibm-plex-mono-400.woff2",
        "font/woff2",
        hub!("fonts/ibm-plex-mono-400.woff2"),
    ),
    (
        "fonts/ibm-plex-mono-500.woff2",
        "font/woff2",
        hub!("fonts/ibm-plex-mono-500.woff2"),
    ),
];

pub(crate) async fn serve(Path(path): Path<String>) -> Response {
    match FILES.iter().find(|(p, ..)| *p == path) {
        Some((_, mime, bytes)) => ([(header::CONTENT_TYPE, *mime)], *bytes).into_response(),
        None => super::gate::not_found().await,
    }
}
