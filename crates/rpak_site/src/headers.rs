//! The headers that files are sent with.

use crate::Settings;

/// Inline scripts, `eval` and compiling wasm are allowed, since exports use them.
macro_rules! policy {
    ($sites:literal) => {
        concat!(
            "default-src 'self' blob: data: 'unsafe-inline' 'unsafe-eval'",
            $sites,
            "; form-action 'self'",
            $sites,
        )
    };
}

/// What a page can only use after asking the user, and no game can ask for yet.
const DENIED: &str = "camera=(), display-capture=(), geolocation=(), hid=(), \
                      microphone=(), midi=(), payment=(), serial=(), usb=()";

/// Those of every answer, whatever it is.
pub fn of_all(settings: &Settings) -> Vec<(&'static str, &'static str)> {
    let policy = if settings.network {
        policy!(" https: wss:")
    } else {
        policy!("")
    };
    let mut headers = vec![
        ("Content-Security-Policy", policy),
        ("Permissions-Policy", DENIED),
    ];
    if settings.cross_origin_isolated {
        headers.push(("Cross-Origin-Opener-Policy", "same-origin"));
        headers.push(("Cross-Origin-Embedder-Policy", "require-corp"));
    }
    headers
}

/// The `Content-Type` and the `Content-Encoding` of the file at `path`, by its extensions.
pub fn of_file(path: &str) -> (&'static str, Option<&'static str>) {
    let name = path.rsplit('/').next().unwrap_or(path);
    let split = |name: &str| {
        name.rsplit_once('.')
            .map(|(stem, extension)| (stem.to_owned(), extension.to_ascii_lowercase()))
    };
    let Some((stem, extension)) = split(name) else {
        return (UNKNOWN, None);
    };
    let encoding = match extension.as_str() {
        "br" => "br",
        "gz" => "gzip",
        _ => return (content_type(&extension), None),
    };
    let inner = split(&stem).map_or(UNKNOWN, |(_, extension)| content_type(&extension));
    (inner, Some(encoding))
}

const UNKNOWN: &str = "application/octet-stream";

fn content_type(extension: &str) -> &'static str {
    match extension {
        "html" | "htm" => "text/html",
        "js" | "mjs" => "text/javascript",
        // Browsers compile it while it downloads only if it is of this type.
        "wasm" => "application/wasm",
        "css" => "text/css",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain",
        "xml" => "text/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_go_by_the_extension() {
        for (path, expected) in [
            ("index.html", ("text/html", None)),
            ("a.b/GAME.WASM", ("application/wasm", None)),
            ("game.wasm.br", ("application/wasm", Some("br"))),
            ("game.framework.js.gz", ("text/javascript", Some("gzip"))),
            ("game.data.gz", (UNKNOWN, Some("gzip"))),
            ("game.gz", (UNKNOWN, Some("gzip"))),
            ("game.data.unityweb", (UNKNOWN, None)),
            ("a.js/game", (UNKNOWN, None)),
            ("game.pck", (UNKNOWN, None)),
        ] {
            assert_eq!(of_file(path), expected, "{path}");
        }
    }
}
