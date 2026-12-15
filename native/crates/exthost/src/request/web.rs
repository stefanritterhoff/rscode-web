//! request.rs in a browser: there is no `curl`, no `NSURLSession` and no Kerberos, and the proxy is
//! the browser's own - a page cannot read it and must not set it.
//!
//! The one thing a browser *can* do is the request itself, through `fetch`, and that needs the host
//! seam the port has not written yet. So `send` answers "unsupported" rather than pretending: a
//! gallery query reports the failure it would report for an unreachable server, which is what a
//! browser editor with no extension install should say.

use anyhow::bail;

use super::{Request, Response, SessionProxy};

/// Chromium resolves proxies from the profile, which a page cannot override; the PAC result is
/// therefore "no proxy" and the fetch goes wherever the browser would send it.
pub(super) fn resolve_proxy_with(_url: &str, _proxy: Option<&SessionProxy>) -> Option<String> {
    Some("DIRECT".to_owned())
}

pub(super) fn lookup_kerberos_authorization(_spn: &str) -> anyhow::Result<String> {
    bail!("Kerberos is not available in a browser")
}

pub(super) fn send(_options: &Request, _proxy: Option<&SessionProxy>, _proxy_authorization: Option<&str>) -> anyhow::Result<Response> {
    bail!("the web build has no HTTP sender yet: `fetch` needs the host seam")
}
