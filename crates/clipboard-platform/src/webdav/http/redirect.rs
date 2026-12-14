//! Signed downloads may leave the DAV origin. Keep their transport anonymous and
//! validate the actual socket addresses, not a separate, racy DNS preflight.
use anyhow::{Result, anyhow, ensure};
use std::{
    net::{IpAddr, SocketAddr},
    sync::OnceLock,
};
use ureq::{
    Agent, Body, Error, Proxy,
    config::Config,
    http::{Response, Uri, header::LOCATION},
    unversioned::{
        resolver::Resolver,
        transport::{
            ConnectProxyConnector, ConnectionDetails, Connector, RustlsConnector, SocksConnector,
            TcpConnector, Transport,
        },
    },
};
use url::Url;

pub(super) fn target(current: &Url, response: &Response<Body>) -> Result<Url> {
    let invalid = || {
        anyhow!(
            "WebDAV GET HTTP {}: invalid or unsafe redirect",
            response.status().as_u16()
        )
    };
    let mut locations = response.headers().get_all(LOCATION).iter();
    let raw = locations
        .next()
        .and_then(|v| v.to_str().ok())
        .ok_or_else(invalid)?;
    ensure!(
        locations.next().is_none()
            && !raw.is_empty()
            && !raw.contains(['\\', '#'])
            && !raw.bytes().any(|b| b.is_ascii_whitespace()),
        invalid()
    );
    // URL parsing normalizes away an empty userinfo and extra slashes.
    let reference = if raw
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("https:"))
    {
        ensure!(raw[6..].starts_with("//"), invalid());
        &raw[6..]
    } else {
        raw
    };
    if let Some(rest) = reference.strip_prefix("//") {
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        ensure!(!authority.is_empty() && !authority.contains('@'), invalid());
    }
    // Resolve relative references against the previous hop. Never decode/rebuild
    // query pairs: their order and escaping may be covered by the CDN signature.
    let url = current.join(raw).map_err(|_| invalid())?;
    ensure!(
        url.scheme() == "https"
            && url.has_host()
            && url.port() != Some(0)
            && url.username().is_empty()
            && url.password().is_none(),
        invalid()
    );
    Ok(url)
}

pub(super) fn get(agent: &Agent, url: &Url) -> Result<Response<Body>> {
    // Build a fresh GET. No DAV headers, auth negotiation, referrer or error URLs.
    agent.get(url.as_str()).call().map_err(|error| match error {
        Error::RedirectFailed => anyhow!("WebDAV GET blocked a non-public redirect target"),
        Error::Timeout(_) => anyhow!("WebDAV GET redirect timed out"),
        _ => {
            anyhow!("WebDAV GET redirect failed; check the download server, proxy and TLS settings")
        }
    })
}

pub(super) fn agent(config: &Config, resolver: impl Resolver) -> Agent {
    let route = PublicRoute {
        proxy: config.proxy().cloned(),
        fake_ip_probe: OnceLock::new(),
    };
    Agent::with_parts(
        config.clone(),
        route
            .chain(TcpConnector::default())
            .chain(RustlsConnector::default()),
        resolver,
    )
}

#[derive(Debug)]
struct PublicRoute {
    proxy: Option<Proxy>,
    fake_ip_probe: OnceLock<Option<IpAddr>>,
}

impl PublicRoute {
    // Some local DNS tunnels give each hostname a virtual address in 198.18/15.
    // A single answer in that range is not evidence: require a distinct mapping
    // for a reserved, non-resolving name using the same resolver. Never dial it.
    fn is_fake_ip_mapping(&self, details: &ConnectionDetails<'_>, addrs: &[SocketAddr]) -> bool {
        if !addrs.iter().all(|addr| fake_ip(addr.ip())) {
            return false;
        }
        let host = details.uri.host().unwrap_or_default().trim_end_matches('.');
        let Some((_, suffix)) = host.rsplit_once('.') else {
            return false;
        };
        // URL parsing already canonicalized numeric IPv4 forms and IPv6 literals.
        if !suffix.starts_with(|c: char| c.is_ascii_alphabetic())
            || matches!(
                suffix,
                "localhost" | "local" | "lan" | "internal" | "localdomain" | "arpa" | "invalid"
            )
        {
            return false;
        }
        let probe = self.fake_ip_probe.get_or_init(|| {
            let probe = Uri::from_static("https://webdav-fake-ip.invalid/");
            let answers = details
                .resolver
                .resolve(&probe, details.config, details.timeout)
                .ok()?;
            match &answers[..] {
                [addr] if fake_ip(addr.ip()) => Some(addr.ip()),
                _ => None,
            }
        });
        probe.is_some_and(|probe| addrs.iter().all(|addr| addr.ip() != probe))
    }
}

fn fake_ip(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if matches!(v4.octets(), [198, 18..=19, ..]))
}

impl Connector for PublicRoute {
    type Out = Box<dyn Transport>;

    fn connect(
        &self,
        details: &ConnectionDetails<'_>,
        _: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        // CONNECT recursively opens the configured proxy itself without a proxy.
        // That trusted socket may be local; the server-selected destination may not.
        if details.config.proxy().is_none()
            && self
                .proxy
                .as_ref()
                .is_some_and(|proxy| proxy.uri() == details.uri)
        {
            return Ok(None);
        }

        let resolved = details
            .addrs
            .is_empty()
            .then(|| {
                details
                    .resolver
                    .resolve(details.uri, details.config, details.timeout)
            })
            .transpose()?;
        let addrs = resolved.as_ref().unwrap_or(&details.addrs);
        let synthetic = addrs.iter().any(|addr| !public_address(addr.ip()));
        if synthetic && !self.is_fake_ip_mapping(details, addrs) {
            return Err(Error::RedirectFailed);
        }
        let Some(proxy) = details
            .config
            .proxy()
            .filter(|p| !p.is_no_proxy(details.uri))
        else {
            // TcpConnector uses the checked addresses, including a TUN's own mapping.
            return Ok(None);
        };
        // Only the local proxy can interpret its synthetic DNS mappings. A
        // name-resolving proxy needs the original hostname, not a virtual IP.
        if synthetic && !local_proxy(proxy) {
            return Err(Error::RedirectFailed);
        }
        let pinned;
        let uri;
        let route = if let Some(addrs) = resolved
            && !synthetic
        {
            // Pin ordinary proxy connections to a checked public address.
            // The next TLS stage still verifies the original name.
            let addr = addrs.first().ok_or(Error::HostNotFound)?;
            uri = format!("https://{addr}/")
                .parse()
                .map_err(|_| Error::ConnectionFailed)?;
            pinned = ConnectionDetails {
                uri: &uri,
                addrs,
                current_time: details.current_time.clone(),
                run_connector: details.run_connector.clone(),
                register_shutdown: details.register_shutdown.clone(),
                ..*details
            };
            &pinned
        } else {
            details
        };
        let tunnel =
            ().chain(SocksConnector::default())
                .chain(ConnectProxyConnector::default())
                .connect(route, None)?
                .ok_or(Error::ConnectionFailed)?;
        Ok(Some(tunnel.boxed()))
    }
}

fn local_proxy(proxy: &Proxy) -> bool {
    let host = proxy.host().trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

fn public_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            !ip.is_loopback()
                && !ip.is_private()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    ip.octets(),
                    [0 | 224.., ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18..=19, ..]
                )
        }
        IpAddr::V6(ip) => {
            // Global unicast only, excluding protocol, documentation and 6to4 ranges.
            let [prefix, next, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&prefix)
                && !matches!(
                    (prefix, next),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}
