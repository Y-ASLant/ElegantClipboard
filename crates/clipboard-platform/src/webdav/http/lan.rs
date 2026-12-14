//! An HTTP exception is for a specific LAN endpoint, never a TLS downgrade.
use std::net::{IpAddr, SocketAddr};
use ureq::{
    Agent, Error,
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{NextTimeout, TcpConnector},
    },
};
use url::{Host, Url};

pub(super) fn eligible(url: &Url, authority: &str) -> bool {
    if url.scheme() != "http" || url.port() == Some(0) || authority.ends_with(':') {
        return false;
    }
    match url.host() {
        // Reject abbreviated, octal and encoded IPs rather than presenting a
        // different destination in the risk confirmation than the one we dial.
        Some(Host::Ipv4(ip)) => authority.split(':').next() == url.host_str() && local(ip.into()),
        Some(Host::Ipv6(ip)) => local(ip.into()),
        Some(Host::Domain(host)) => {
            let name = host.strip_suffix('.').unwrap_or(host);
            authority
                .split(':')
                .next()
                .is_some_and(|raw| raw.eq_ignore_ascii_case(host))
                && name.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                && (!name.contains('.')
                    || name.ends_with(".local")
                    || name.ends_with(".lan")
                    || name.ends_with(".home.arpa"))
        }
        None => false,
    }
}

fn local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback(),
    }
}

fn permitted(host: &str, addresses: &[SocketAddr]) -> bool {
    let localhost = host.trim_end_matches('.').eq_ignore_ascii_case("localhost");
    !addresses.is_empty()
        && addresses.iter().all(|addr| {
            if localhost {
                addr.ip().to_canonical().is_loopback()
            } else {
                local(addr.ip())
            }
        })
}

#[derive(Debug)]
struct LanResolver;

impl Resolver for LanResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        // Validate the exact set handed to TCP, including fallback addresses,
        // on every request. A LAN-looking name alone must not grant access.
        if !permitted(uri.host().ok_or(Error::HostNotFound)?, &addresses) {
            return Err(Error::HostNotFound);
        }
        Ok(addresses)
    }
}

pub(super) fn agent(config: Config) -> Agent {
    Agent::with_parts(config, TcpConnector::default(), LanResolver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_names_cannot_fall_back_to_public_or_link_local_addresses() {
        let lan = "192.168.1.10:80".parse().unwrap();
        assert!(permitted(
            "nas.local",
            &[lan, "[fd00::1]:80".parse().unwrap()]
        ));
        assert!(!permitted("localhost", &[lan]));
        for address in [
            "8.8.8.8:80",
            "169.254.169.254:80",
            "198.18.0.5:80",
            "[::ffff:8.8.8.8]:80",
            "[fe80::1]:80",
        ] {
            assert!(!permitted("nas.local", &[lan, address.parse().unwrap()]));
        }
    }
}
