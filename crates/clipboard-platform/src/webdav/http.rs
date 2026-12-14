use std::{
    cell::{OnceCell, RefCell},
    io::{self, Cursor, Read, Seek},
    time::Duration,
};

use anyhow::{Result, anyhow, ensure};
use ureq::{Agent, Body, SendBody, http, unversioned::resolver::DefaultResolver};
use url::Url;

use super::{
    LEGACY_ARCHIVE, LEGACY_INDEX, LEGACY_MEDIA, WebDavConnection,
    media::{valid_extension, valid_hash},
};
use crate::http_proxy;
use auth::Auth;
use properties::Resource;

mod auth;
mod lan;
mod properties;
mod redirect;

const PROPERTIES: &[u8] =
    br#"<propfind xmlns="DAV:"><prop><resourcetype/><getetag/></prop></propfind>"#;

pub fn validate_server_url(raw: &str) -> Result<()> {
    server_url(raw, false).map(drop)
}

/// Whether the settings form can offer an exception, not permission to connect.
pub fn is_lan_http_url(raw: &str) -> bool {
    raw.trim()
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        && server_url(raw, true).is_ok()
}

impl WebDavConnection {
    fn checked_url(&self) -> Result<Url> {
        server_url(
            &self.url,
            self.confirmed_http_url.as_deref() == Some(self.url.as_str()),
        )
    }

    pub fn validate_server(&self) -> Result<()> {
        self.checked_url().map(drop)
    }
}

fn server_url(raw: &str, allow_lan_http: bool) -> Result<Url> {
    let raw = raw.trim();
    let authority = raw
        .split_once("://")
        .filter(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("https")
                || (allow_lan_http && scheme.eq_ignore_ascii_case("http"))
        })
        .and_then(|(_, tail)| tail.split(['/', '?', '#']).next())
        .unwrap_or_default();
    let base = Url::parse(raw).map_err(|_| anyhow!("Invalid WebDAV server URL"))?;
    ensure!(
        !authority.is_empty()
            && !authority.contains('@')
            && !raw.contains('\\')
            && !raw.chars().any(char::is_control)
            && base.host().is_some()
            && base.username().is_empty()
            && base.password().is_none()
            && base.query().is_none()
            && base.fragment().is_none(),
        "WebDAV requires HTTPS or a confirmed LAN HTTP URL without credentials, a query, or a fragment"
    );
    ensure!(
        base.scheme() == "https" || (allow_lan_http && lan::eligible(&base, authority)),
        "HTTP is only allowed for a confirmed local WebDAV address"
    );
    Ok(base)
}

pub(super) struct DavClient<'a> {
    agent: Agent,
    download_agent: OnceCell<Agent>,
    base: Url,
    remote_dir: &'a str,
    connection: &'a WebDavConnection,
    auth: RefCell<Auth>,
}

// Keep the file type, URL and strong validator from a single inspection.
// In particular, never refresh a manifest's validator after parsing its contents.
pub(super) struct LegacyFile<'a> {
    client: &'a DavClient<'a>,
    url: Url,
    etag: http::HeaderValue,
}

impl LegacyFile<'_> {
    pub(super) fn download(&self) -> Result<Body> {
        let get = || request("GET", &self.url).header(http::header::IF_MATCH, &self.etag);
        let response = self.client.send(get, io::empty(), None)?;
        match response.status() {
            http::StatusCode::OK => Ok(response.into_body()),
            status => Err(status_error("GET", status)),
        }
    }

    pub(super) fn delete(self) -> Result<bool> {
        let delete = || request("DELETE", &self.url).header(http::header::IF_MATCH, &self.etag);
        match self.client.send(delete, io::empty(), None)?.status() {
            http::StatusCode::OK | http::StatusCode::NO_CONTENT => Ok(true),
            http::StatusCode::NOT_FOUND => Ok(false),
            status => Err(status_error("DELETE", status)),
        }
    }
}

impl<'a> DavClient<'a> {
    pub(super) fn new(connection: &'a WebDavConnection) -> Result<Self> {
        let base = connection.checked_url()?;
        let remote_dir = connection.remote_dir.trim().trim_matches('/');
        for segment in remote_dir.split_terminator('/') {
            validate_segment(segment)?;
        }
        ensure!(
            !connection.username.contains(':'),
            "WebDAV usernames cannot contain a colon"
        );

        let https = base.scheme() == "https";
        let proxy = if https {
            http_proxy::configure(connection.proxy, &connection.proxy_url, &base)?
        } else {
            // A remote proxy could resolve the hostname elsewhere or see the login.
            None
        };
        let builder = Agent::config_builder();
        #[cfg(test)]
        let builder = builder.tls_config(fixture::tls_config(&base));
        let config = builder
            .proxy(proxy)
            .https_only(https)
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .http_status_as_error(false)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .timeout_per_write(Some(Duration::from_secs(60)))
            .timeout_per_call(Some(Duration::from_secs(300)))
            .build();
        let agent = if https {
            config.new_agent()
        } else {
            lan::agent(config)
        };
        Ok(Self {
            agent,
            download_agent: OnceCell::new(),
            base,
            remote_dir,
            connection,
            auth: RefCell::new(Auth::Pending),
        })
    }

    pub(super) fn test(&self) -> Result<()> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("validated WebDAV URL")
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
            .split_terminator('/')
            .chain(extra.iter().copied())
        {
            url.path_segments_mut()
                .expect("validated WebDAV URL")
                .pop_if_empty()
                .push(segment)
                .push("");
            let response = self.send(|| request("MKCOL", &url), io::empty(), None)?;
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

    // Only ordinary reads can follow a signed download URL. Legacy cleanup must
    // read the exact resource whose strong ETag will authorize DELETE.
    pub(super) fn download(&self, path: &[&str]) -> Result<Option<Body>> {
        let mut url = self.url(path)?;
        let mut offsite = false;
        let mut redirects = 0;
        loop {
            let response = if offsite {
                // Never answer a CDN's authentication challenge with WebDAV credentials.
                let agent = self.download_agent.get_or_init(|| {
                    redirect::agent(self.agent.config(), DefaultResolver::default())
                });
                redirect::get(agent, &url)?
            } else {
                self.send(|| request("GET", &url), io::empty(), None)?
            };
            let status = response.status();
            match status.as_u16() {
                200 => return Ok(Some(response.into_body())),
                // A missing CDN object does not authorize creating a new vault.
                404 if redirects == 0 => return Ok(None),
                301 | 302 | 303 | 307 | 308 if self.base.scheme() == "https" => {
                    ensure!(redirects < 5, "WebDAV GET exceeded 5 redirects");
                    let next = redirect::target(&url, &response)?;
                    // Both URLs are normalized HTTPS URLs. Once offsite, stay anonymous.
                    offsite |= next.host() != url.host() || next.port() != url.port();
                    url = next;
                    redirects += 1;
                }
                code if offsite => anyhow::bail!("WebDAV download target returned HTTP {code}"),
                _ => return Err(status_error("GET", status)),
            }
        }
    }

    pub(super) fn exists(&self, path: &[&str]) -> Result<bool> {
        let url = self.url(path)?;
        let response = self.send(|| request("HEAD", &url), io::empty(), None)?;
        match response.status() {
            status if status.is_success() => Ok(true),
            http::StatusCode::NOT_FOUND => Ok(false),
            status => Err(status_error("HEAD", status)),
        }
    }

    pub(super) fn create(&self, path: &[&str], data: &[u8]) -> Result<bool> {
        let url = self.url(path)?;
        let create = || {
            request("PUT", &url)
                .header(http::header::IF_NONE_MATCH, "*")
                .header(http::header::CONTENT_TYPE, "application/octet-stream")
        };
        let response = self.send(create, Cursor::new(data), Some(data.len() as u64))?;
        match response.status() {
            http::StatusCode::CREATED | http::StatusCode::OK | http::StatusCode::NO_CONTENT => {
                Ok(true)
            }
            http::StatusCode::PRECONDITION_FAILED => Ok(false),
            status => Err(status_error("PUT", status)),
        }
    }

    pub(super) fn legacy_file(&self, path: &[&str]) -> Result<Option<LegacyFile<'_>>> {
        let legacy_file = match path {
            [LEGACY_ARCHIVE | LEGACY_INDEX] => true,
            [LEGACY_MEDIA, name] => name
                .split_once('.')
                .is_some_and(|(hash, ext)| valid_hash(hash) && valid_extension(ext)),
            _ => false,
        };
        ensure!(legacy_file, "Invalid legacy WebDAV file path");
        let url = self.url(path)?;
        // WebDAV DELETE is recursive for collections. Bind the deletion to the
        // exact regular file we inspected; a bare DELETE could race a replacement.
        let etag = match self.probe(&url)? {
            None => return Ok(None),
            Some(Resource::File(Some(etag))) => etag,
            Some(Resource::File(None)) => {
                anyhow::bail!("Cannot safely remove a WebDAV file without a strong ETag")
            }
            Some(Resource::Collection) => anyhow::bail!("Refusing to delete a WebDAV collection"),
        };
        Ok(Some(LegacyFile {
            client: self,
            url,
            etag,
        }))
    }

    pub(super) fn upload(
        &self,
        path: &[&str],
        content_type: &str,
        len: u64,
        body: impl Read + Seek,
    ) -> Result<()> {
        let url = self.url(path)?;
        let put = || request("PUT", &url).header(http::header::CONTENT_TYPE, content_type);
        let response = self.send(put, body, Some(len))?;
        if !response.status().is_success() {
            return Err(status_error("PUT", response.status()));
        }
        Ok(())
    }

    fn probe_collection(&self, url: &Url) -> Result<bool> {
        match self.probe(url)? {
            Some(Resource::Collection) => Ok(true),
            Some(Resource::File(_)) => {
                anyhow::bail!("WebDAV PROPFIND did not confirm a collection")
            }
            None => Ok(false),
        }
    }

    fn probe(&self, url: &Url) -> Result<Option<Resource>> {
        let probe = || {
            request("PROPFIND", url)
                .header("Depth", "0")
                .header(http::header::CONTENT_TYPE, "application/xml; charset=utf-8")
        };
        let mut response = self.send(
            probe,
            Cursor::new(PROPERTIES),
            Some(PROPERTIES.len() as u64),
        )?;
        match response.status() {
            http::StatusCode::MULTI_STATUS => {
                let xml = response
                    .body_mut()
                    .with_config()
                    .limit(256 * 1024)
                    .read_to_string()
                    .map_err(|_| anyhow!("Unable to read the WebDAV PROPFIND response"))?;
                properties::parse(&xml, url).map(Some)
            }
            http::StatusCode::NOT_FOUND => Ok(None),
            status => Err(status_error("PROPFIND", status)),
        }
    }

    fn url(&self, path: &[&str]) -> Result<Url> {
        let mut url = self.base.clone();
        {
            let mut segments = url.path_segments_mut().expect("validated WebDAV URL");
            segments.pop_if_empty();
            segments.extend(self.remote_dir.split_terminator('/'));
            for &segment in path {
                validate_segment(segment)?;
                segments.push(segment);
            }
        }
        Ok(url)
    }

    fn send(
        &self,
        build: impl Fn() -> http::request::Builder,
        mut body: impl Read + Seek,
        len: Option<u64>,
    ) -> Result<http::Response<Body>> {
        let mut auth = self.auth.borrow_mut();
        // One initial challenge, then at most one refresh of an expired nonce.
        let mut retries = if matches!(*auth, Auth::Pending) { 2 } else { 1 };
        loop {
            let mut request = build()
                .body(())
                .map_err(|_| anyhow!("Invalid WebDAV request"))?;
            let method = request.method().clone();
            // Digest signs the actual request-target, including the redirect's query.
            let uri = request
                .uri()
                .path_and_query()
                .map_or("/", |value| value.as_str());
            if let Some(header) = auth.header(
                self.connection,
                method.as_str(),
                uri,
                &mut body,
                len.unwrap_or(0),
            )? {
                request
                    .headers_mut()
                    .insert(http::header::AUTHORIZATION, header);
            }
            let (result, remaining) = if let Some(len) = len {
                let headers = request.headers_mut();
                headers.insert(http::header::CONTENT_LENGTH, len.into());
                if method == http::Method::PUT
                    && len != 0
                    && !self.connection.username.is_empty()
                    && !matches!(*auth, Auth::Basic(_))
                {
                    // Receive an early 401 before the server closes a large upload.
                    headers.insert(
                        http::header::EXPECT,
                        http::HeaderValue::from_static("100-continue"),
                    );
                }
                let mut limited = UploadBody((&mut body).take(len));
                let request = request.map(|_| SendBody::from_reader(&mut limited));
                (self.agent.run(request), limited.0.limit())
            } else {
                (self.agent.run(request), 0)
            };
            // Do not surface errors that may include a proxy URI or server-supplied data.
            let response = result.map_err(|error| match error {
                ureq::Error::Timeout(_) => anyhow!("WebDAV {method} timed out"),
                ureq::Error::HostNotFound if self.base.scheme() == "http" => {
                    anyhow!(
                        "WebDAV HTTP requires a host resolving only to LAN or loopback addresses"
                    )
                }
                _ if self.base.scheme() == "http" => {
                    anyhow!("WebDAV {method} failed; check the local HTTP server")
                }
                _ => anyhow!(
                    "WebDAV {method} request failed; check the server, proxy and TLS settings"
                ),
            })?;
            if response.status().is_success() {
                ensure!(
                    remaining == 0,
                    "WebDAV {method} did not send the complete body"
                );
            }
            if response.status() != http::StatusCode::UNAUTHORIZED
                || retries == 0
                || !auth.challenge(response.headers(), self.connection)?
            {
                return Ok(response);
            }
            retries -= 1;
            body.rewind()?;
        }
    }
}

fn request(method: &'static str, url: &Url) -> http::request::Builder {
    http::Request::builder().method(method).uri(url.as_str())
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

#[cfg(test)]
pub(super) mod fixture;
#[cfg(test)]
mod tests;
