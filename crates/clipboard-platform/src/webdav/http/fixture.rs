use std::{
    cell::RefCell,
    net::TcpStream,
    sync::{Arc, LazyLock},
};

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair};
use rustls::{ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer};
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use url::Url;

use super::WebDavConnection;

struct TestPki {
    ca: rcgen::Certificate,
    server: Arc<ServerConfig>,
    wrong_name: Arc<ServerConfig>,
}

static PKI: LazyLock<TestPki> = LazyLock::new(|| {
    let ca_key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(DnType::CommonName, "WebDAV fixture CA");
    let ca = params.self_signed(&ca_key).unwrap();
    let server = |names| {
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::new(names)
            .unwrap()
            .signed_by(&key, &ca, &ca_key)
            .unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
        Arc::new(config)
    };
    TestPki {
        server: server(vec!["127.0.0.1".into(), "cdn.example.test".into()]),
        wrong_name: server(vec!["wrong.invalid".into()]),
        ca,
    }
});

pub(in crate::webdav) fn tls_stream(
    stream: TcpStream,
) -> Result<StreamOwned<ServerConnection, TcpStream>, rustls::Error> {
    Ok(StreamOwned::new(
        ServerConnection::new(PKI.server.clone())?,
        stream,
    ))
}

pub(super) fn wrong_name_stream(stream: TcpStream) -> StreamOwned<ServerConnection, TcpStream> {
    StreamOwned::new(
        ServerConnection::new(PKI.wrong_name.clone()).unwrap(),
        stream,
    )
}

thread_local! {
    static TRUSTED: RefCell<Option<Url>> = const { RefCell::new(None) };
}

// Scope trust to clients constructed by this test on this thread, even on panic.
pub(in crate::webdav) fn trust_server<T>(
    connection: &WebDavConnection,
    f: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Url>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TRUSTED.set(self.0.take());
        }
    }
    let url = Url::parse(&connection.url).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let _restore = Restore(TRUSTED.replace(Some(url)));
    f()
}

pub(super) fn tls_config(url: &Url) -> TlsConfig {
    if !TRUSTED.with_borrow(|trusted| trusted.as_ref() == Some(url)) {
        return TlsConfig::default();
    }
    let ca = Certificate::from_der(PKI.ca.der().as_ref());
    TlsConfig::builder()
        .root_certs(RootCerts::new_with_certs(&[ca]))
        .build()
}
