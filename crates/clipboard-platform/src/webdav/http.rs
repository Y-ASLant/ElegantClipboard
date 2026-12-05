use std::{
    io::{self, Read},
    time::Duration,
};

use anyhow::{Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ureq::{Agent, Body, Proxy, SendBody, http, tls::TlsConfig};
use url::Url;

use super::{ProxyMode, WebDavConnection};

const RESOURCE_TYPE: &[u8] = b"<propfind xmlns=\"DAV:\"><prop><resourcetype/></prop></propfind>";

pub(super) struct DavClient {
    agent: Agent,
    base: Url,
    remote_dir: Vec<String>,
    authorization: http::HeaderValue,
}

impl DavClient {
    pub(super) fn new(connection: &WebDavConnection) -> Result<Self> {
        let raw = connection.url.trim();
        let authority = raw
            .split_once("://")
            .map(|(_, tail)| tail.split(['/', '?', '#']).next().unwrap_or_default())
            .unwrap_or_default();
        let base = Url::parse(raw).map_err(|_| anyhow!("Invalid WebDAV server URL"))?;
        ensure!(
            matches!(base.scheme(), "http" | "https")
                && !authority.is_empty()
                && !authority.contains('@')
                && !raw.contains('\\')
                && !raw.chars().any(char::is_control)
                && base.host().is_some()
                && base.username().is_empty()
                && base.password().is_none()
                && base.query().is_none()
                && base.fragment().is_none(),
            "WebDAV requires an HTTP(S) URL without credentials, a query, or a fragment"
        );
        let dir = connection.remote_dir.trim().trim_matches('/');
        let mut remote_dir = Vec::new();
        if !dir.is_empty() {
            for segment in dir.split('/') {
                validate_segment(segment)?;
                remote_dir.push(segment.to_owned());
            }
        }
        ensure!(
            !connection.username.contains(':'),
            "WebDAV Basic authentication usernames cannot contain a colon"
        );
        let encoded = STANDARD.encode(format!("{}:{}", connection.username, connection.password));
        let mut authorization = http::HeaderValue::from_str(&format!("Basic {encoded}"))
            .map_err(|_| anyhow!("Invalid WebDAV credentials"))?;
        authorization.set_sensitive(true);

        let proxy = match connection.proxy {
            ProxyMode::System => system_proxy(&base),
            ProxyMode::None => None,
            ProxyMode::Custom => {
                let address = connection.proxy_url.trim();
                ensure!(!address.is_empty(), "Enter a custom WebDAV proxy address");
                Some(Proxy::new(address).map_err(|_| anyhow!("Invalid WebDAV proxy address"))?)
            }
        };
        let agent = Agent::config_builder()
            .proxy(proxy)
            .tls_config(
                TlsConfig::builder()
                    .disable_verification(connection.accept_invalid_certs)
                    .build(),
            )
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .http_status_as_error(false)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .timeout_per_write(Some(Duration::from_secs(60)))
            .timeout_per_call(Some(Duration::from_secs(300)))
            .build()
            .new_agent();
        Ok(Self {
            agent,
            base,
            remote_dir,
            authorization,
        })
    }

    pub(super) fn test(&self) -> Result<()> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("validated HTTP(S) URL")
            .pop_if_empty()
            .push("");
        if !self.probe_collection(&url)? {
            return Err(status_error("PROPFIND", http::StatusCode::NOT_FOUND));
        }
        Ok(())
    }

    pub(super) fn ensure_collections(&self, extra: &[&str]) -> Result<()> {
        for &segment in extra {
            validate_segment(segment)?;
        }
        let mut url = self.base.clone();
        if self.remote_dir.is_empty() && extra.is_empty() {
            return self.test();
        }
        for segment in self
            .remote_dir
            .iter()
            .map(String::as_str)
            .chain(extra.iter().copied())
        {
            url.path_segments_mut()
                .expect("validated HTTP(S) URL")
                .pop_if_empty()
                .push(segment)
                .push("");
            let response = self.send(self.request("MKCOL", &url), ())?;
            let status = response.status();
            drop(response);
            if status == http::StatusCode::METHOD_NOT_ALLOWED {
                ensure!(
                    self.probe_collection(&url)?,
                    "WebDAV MKCOL returned HTTP 405, but the collection does not exist"
                );
            } else if !status.is_success() {
                return Err(status_error("MKCOL", status));
            }
        }
        Ok(())
    }

    pub(super) fn download(&self, path: &[&str]) -> Result<Option<Body>> {
        let url = self.url(path)?;
        let response = self.send(self.request("GET", &url), ())?;
        match response.status() {
            http::StatusCode::OK => Ok(Some(response.into_body())),
            http::StatusCode::NOT_FOUND => Ok(None),
            status => Err(status_error("GET", status)),
        }
    }

    pub(super) fn exists(&self, path: &[&str]) -> Result<bool> {
        let url = self.url(path)?;
        let response = self.send(self.request("HEAD", &url), ())?;
        match response.status() {
            status if status.is_success() => Ok(true),
            http::StatusCode::NOT_FOUND => Ok(false),
            status => Err(status_error("HEAD", status)),
        }
    }

    pub(super) fn upload(
        &self,
        path: &[&str],
        content_type: &str,
        len: u64,
        body: impl Read,
    ) -> Result<()> {
        let url = self.url(path)?;
        let mut body = UploadBody(body.take(len));
        let request = self
            .request("PUT", &url)
            .header(http::header::CONTENT_TYPE, content_type)
            .header(http::header::CONTENT_LENGTH, len);
        let response = self.send(request, SendBody::from_reader(&mut body))?;
        if !response.status().is_success() {
            return Err(status_error("PUT", response.status()));
        }
        ensure!(
            body.0.limit() == 0,
            "WebDAV upload did not send the complete body"
        );
        Ok(())
    }

    fn probe_collection(&self, url: &Url) -> Result<bool> {
        let request = self
            .request("PROPFIND", url)
            .header("Depth", "0")
            .header(http::header::CONTENT_TYPE, "application/xml; charset=utf-8");
        let mut response = self.send(request, RESOURCE_TYPE)?;
        match response.status() {
            http::StatusCode::MULTI_STATUS => {
                let xml = response
                    .body_mut()
                    .with_config()
                    .limit(256 * 1024)
                    .read_to_string()
                    .map_err(|_| anyhow!("Unable to read the WebDAV PROPFIND response"))?;
                let document = roxmltree::Document::parse(&xml)
                    .map_err(|_| anyhow!("Invalid WebDAV PROPFIND XML response"))?;
                let root = document.root_element();
                let dav = |node: roxmltree::Node<'_, '_>, tag| node.has_tag_name(("DAV:", tag));
                ensure!(
                    dav(root, "multistatus"),
                    "Invalid WebDAV PROPFIND multistatus response"
                );
                let mut resources = root.children().filter(|node| dav(*node, "response"));
                let resource = resources
                    .next()
                    .filter(|_| resources.next().is_none())
                    .ok_or_else(|| anyhow!("Expected one resource in WebDAV Depth 0 response"))?;
                let collection = resource
                    .children()
                    .filter(|node| dav(*node, "propstat"))
                    .any(|propstat| {
                        let status = propstat
                            .children()
                            .find(|node| dav(*node, "status"))
                            .and_then(|node| node.text())
                            .and_then(|line| line.split_ascii_whitespace().nth(1))
                            .and_then(|code| code.parse::<http::StatusCode>().ok());
                        status.is_some_and(|status| status.is_success())
                            && propstat
                                .children()
                                .filter(|node| dav(*node, "prop"))
                                .flat_map(|node| node.children())
                                .filter(|node| dav(*node, "resourcetype"))
                                .any(|node| node.children().any(|child| dav(child, "collection")))
                    });
                ensure!(collection, "WebDAV PROPFIND did not confirm a collection");
                Ok(true)
            }
            http::StatusCode::NOT_FOUND => Ok(false),
            status => Err(status_error("PROPFIND", status)),
        }
    }

    fn url(&self, path: &[&str]) -> Result<Url> {
        let mut url = self.base.clone();
        {
            let mut segments = url.path_segments_mut().expect("validated HTTP(S) URL");
            segments.pop_if_empty();
            for segment in &self.remote_dir {
                segments.push(segment);
            }
            for &segment in path {
                validate_segment(segment)?;
                segments.push(segment);
            }
        }
        Ok(url)
    }

    fn request(&self, method: &'static str, url: &Url) -> http::request::Builder {
        http::Request::builder()
            .method(method)
            .uri(url.as_str())
            .header(http::header::AUTHORIZATION, self.authorization.clone())
    }

    fn send(
        &self,
        request: http::request::Builder,
        body: impl ureq::AsSendBody,
    ) -> Result<http::Response<Body>> {
        let request = request
            .body(body)
            .map_err(|_| anyhow!("Invalid WebDAV request"))?;
        let method = request.method().clone();
        // Do not surface errors that may include a proxy URI or server-supplied data.
        self.agent.run(request).map_err(|error| match error {
            ureq::Error::Timeout(_) => anyhow!("WebDAV {method} timed out"),
            _ => {
                anyhow!("WebDAV {method} request failed; check the server, proxy and TLS settings")
            }
        })
    }
}

// ureq's fixed-length sender needs an error, not a zero-byte read, on early EOF.
struct UploadBody<R>(io::Take<R>);

impl<R: Read> Read for UploadBody<R> {
    fn read(&mut self, dest: &mut [u8]) -> io::Result<usize> {
        let read = self.0.read(dest)?;
        if read == 0 && !dest.is_empty() && self.0.limit() != 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(read)
    }
}

fn validate_segment(segment: &str) -> Result<()> {
    ensure!(
        !matches!(segment, "" | "." | "..")
            && !segment.contains(['/', '\\'])
            && !segment.chars().any(char::is_control),
        "Invalid WebDAV path segment"
    );
    Ok(())
}

fn status_error(method: &str, status: http::StatusCode) -> anyhow::Error {
    let code = status.as_u16();
    match code {
        401 => anyhow!("WebDAV {method} returned HTTP 401: check the username and password"),
        403 => anyhow!("WebDAV {method} returned HTTP 403: access denied"),
        407 => anyhow!("WebDAV {method} returned HTTP 407: proxy authentication required"),
        300..=399 => anyhow!(
            "WebDAV {method} returned HTTP {code}: redirects are disabled; use the final server URL"
        ),
        _ => anyhow!("WebDAV {method} returned HTTP {code}"),
    }
}

#[cfg(windows)]
fn windows_proxy_settings() -> Option<(String, String)> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .ok()?;
    if key.get_value::<u32, _>("ProxyEnable").ok()? == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    if server.trim().is_empty() {
        return None;
    }
    let exclusions = key.get_value("ProxyOverride").unwrap_or_default();
    Some((server, exclusions))
}

#[cfg(windows)]
fn windows_proxy(base: &Url, servers: &str, exclusions: &str) -> Option<Proxy> {
    let host = base.host_str()?;
    let local = matches!(base.host(), Some(url::Host::Domain(domain)) if !domain.contains('.'));
    if exclusions.split([';', ',']).any(|rule| {
        let rule = rule.trim().to_ascii_lowercase();
        (rule == "<local>" && local)
            || rule == host
            || (rule.starts_with('.') && host.ends_with(&rule))
            || rule.split_once('*').is_some_and(|(prefix, suffix)| {
                host.len() >= prefix.len() + suffix.len()
                    && host.starts_with(prefix)
                    && host.ends_with(suffix)
            })
    }) {
        return None;
    }
    let servers = servers.trim();
    if !servers.contains('=') {
        return Proxy::new(servers).ok();
    }
    let entries = || {
        servers.split(';').filter_map(|part| {
            let (protocol, address) = part.split_once('=')?;
            let address = address.trim();
            (!address.is_empty()).then(|| (protocol.trim(), address))
        })
    };
    if let Some((_, address)) =
        entries().find(|(scheme, _)| scheme.eq_ignore_ascii_case(base.scheme()))
    {
        return Proxy::new(address).ok();
    }
    let (_, address) = entries().find(|(scheme, _)| scheme.eq_ignore_ascii_case("socks"))?;
    if address.contains("://") {
        Proxy::new(address).ok()
    } else {
        Proxy::new(&format!("socks5://{address}")).ok()
    }
}

fn system_proxy(_base: &Url) -> Option<Proxy> {
    #[cfg(windows)]
    if let Some((servers, exclusions)) = windows_proxy_settings() {
        let environment = std::env::var("NO_PROXY")
            .or_else(|_| std::env::var("no_proxy"))
            .unwrap_or_default();
        return windows_proxy(_base, &servers, &format!("{exclusions};{environment}"));
    }
    Proxy::try_from_env()
}

#[cfg(test)]
mod tests;
