use anyhow::{Result, anyhow, ensure};
use ureq::Proxy;
use url::Url;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyMode {
    #[default]
    System,
    None,
    Custom,
}

impl ProxyMode {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::None => "none",
            Self::Custom => "custom",
        }
    }

    pub(crate) fn from_key(value: &str) -> Self {
        match value {
            "none" => Self::None,
            "custom" => Self::Custom,
            _ => Self::System,
        }
    }
}

pub(crate) fn configure(mode: ProxyMode, proxy_url: &str, endpoint: &Url) -> Result<Option<Proxy>> {
    match mode {
        ProxyMode::System => Ok(system_proxy(endpoint)),
        ProxyMode::None => Ok(None),
        ProxyMode::Custom => {
            let address = proxy_url.trim();
            ensure!(!address.is_empty(), "Enter a custom proxy address");
            Ok(Some(
                Proxy::new(address).map_err(|_| anyhow!("Invalid proxy address"))?,
            ))
        }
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

#[cfg(windows)]
#[test]
fn windows_system_proxy_routes_by_scheme_and_bypasses_local_servers() {
    let proxy = "http=plain.proxy.test:8080;https=secure.proxy.test:8443";
    let exclusions = "<local>;127.*;*.internal.test";
    let http = Url::parse("http://dav.example.test/").unwrap();
    let https = Url::parse("https://dav.example.test/").unwrap();
    assert_eq!(
        windows_proxy(&http, proxy, exclusions).unwrap().host(),
        "plain.proxy.test"
    );
    assert_eq!(
        windows_proxy(&https, proxy, exclusions).unwrap().host(),
        "secure.proxy.test"
    );
    assert!(windows_proxy(&http, "https=secure.proxy.test:8443", exclusions).is_none());
    for url in [
        "http://localhost/",
        "http://127.0.0.1:8800/",
        "https://dav.internal.test/",
    ] {
        assert!(windows_proxy(&Url::parse(url).unwrap(), proxy, exclusions).is_none());
    }
}
