//! platform/webview/common/mimeTypes.ts `getWebviewContentMimeType`: the MIME type a webview serves a resource
//! with. It is a table of extensions, so it is the same in a page as on the desktop, and the parts of the app
//! that are not webviews - a paste of copied files, a media preview's canOpenExternally - read it here.

use std::path::Path;

/// platform/webview/common/mimeTypes.ts `getWebviewContentMimeType`.
pub fn mime_type(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    match extension.as_str() {
        "svg" => "image/svg+xml",
        "txt" => "text/plain",
        "css" => "text/css",
        "js" | "cjs" | "mjs" => "application/javascript",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "xhtml" => "application/xhtml+xml",
        "oft" | "otf" => "font/otf",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        // base/common/mime.ts `mapExtToMediaMimes`.
        "aac" => "audio/x-aac",
        "avi" => "video/x-msvideo",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "flv" => "video/x-flv",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "jpe" | "jpeg" | "jpg" => "image/jpg",
        "m1v" | "m2v" | "mpe" | "mpeg" | "mpg" => "video/mpeg",
        "m2a" | "m3a" | "mp2" | "mp2a" | "mp3" | "mpga" => "audio/mpeg",
        "mid" | "midi" => "audio/midi",
        "mk3d" | "mks" | "mkv" => "video/x-matroska",
        "mov" | "qt" => "video/quicktime",
        "movie" => "video/x-sgi-movie",
        "mp4" | "mp4v" | "mpg4" => "video/mp4",
        "mp4a" => "audio/mp4",
        "oga" | "ogg" | "spx" => "audio/ogg",
        "opus" => "audio/opus",
        "ogv" => "video/ogg",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "psd" => "image/vnd.adobe.photoshop",
        "tga" => "image/x-tga",
        "tif" | "tiff" => "image/tiff",
        "ttf" => "font/ttf",
        "wav" => "audio/x-wav",
        "webm" => "video/webm",
        "webp" => "image/webp",
        "wma" => "audio/x-ms-wma",
        "wmv" => "video/x-ms-wmv",
        "woff" => "application/font-woff",
        "woff2" => "font/woff2",
        _ => "application/unknown",
    }
}
