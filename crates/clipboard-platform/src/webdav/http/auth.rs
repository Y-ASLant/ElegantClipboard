use std::io::{Read, Seek};

use anyhow::{Result, anyhow, bail};
use http_auth::{
    DigestClient, PasswordClient, PasswordParams,
    digest::{Algorithm, Qop},
};
use sha2::Digest;
use ureq::http::{HeaderMap, HeaderValue, header::WWW_AUTHENTICATE};

use super::WebDavConnection;

pub(super) enum Auth {
    Pending,
    Basic(HeaderValue),
    Digest(DigestClient),
}

impl Auth {
    pub(super) fn challenge(
        &mut self,
        headers: &HeaderMap,
        credentials: &WebDavConnection,
    ) -> Result<bool> {
        // Consider every challenge before sending credentials, even if Basic came first.
        let challenge = PasswordClient::try_from(headers.get_all(WWW_AUTHENTICATE));
        *self = match challenge {
            Ok(PasswordClient::Digest(next)) => {
                if let Self::Digest(previous) = self
                    && (!next.stale() || next.nonce() == previous.nonce())
                {
                    return Ok(false);
                }
                Self::Digest(next)
            }
            Ok(PasswordClient::Basic(client)) if matches!(self, Self::Pending) => {
                let value = client.respond(&credentials.username, &credentials.password);
                Self::Basic(sensitive(value)?)
            }
            Err(_) if headers.contains_key(WWW_AUTHENTICATE) => {
                bail!("WebDAV HTTP 401: unsupported or invalid authentication challenge")
            }
            // Wrong credentials or an attempted downgrade: let the caller report the 401.
            _ => return Ok(false),
        };
        Ok(true)
    }

    pub(super) fn header(
        &mut self,
        credentials: &WebDavConnection,
        method: &str,
        uri: &str,
        body: &mut (impl Read + Seek),
        len: u64,
    ) -> Result<Option<HeaderValue>> {
        let client = match self {
            Self::Pending => return Ok(None),
            Self::Basic(header) => return Ok(Some(header.clone())),
            Self::Digest(client) => client,
        };
        // Prefer auth for streaming. For auth-int, http-auth 0.1.10 appends this field
        // directly to A2, so supply the hexadecimal H(entity-body) from RFC 7616 §3.4.3.
        let entity_hash = if client.qop() & Qop::Auth {
            None
        } else {
            let input = (&mut *body).take(len);
            let hash = match client.algorithm() {
                Algorithm::Md5 => hash_body::<md5::Md5>(input)?,
                Algorithm::Sha256 => hash_body::<sha2::Sha256>(input)?,
                Algorithm::Sha512Trunc256 => hash_body::<sha2::Sha512_256>(input)?,
                _ => bail!("Unsupported WebDAV Digest algorithm"),
            };
            body.rewind()?;
            Some(hash)
        };
        let value = client
            .respond(&PasswordParams {
                username: &credentials.username,
                password: &credentials.password,
                method,
                uri,
                body: entity_hash.as_deref().map(str::as_bytes),
            })
            .map_err(|_| anyhow!("Unable to generate WebDAV Digest credentials"))?;
        Ok(Some(sensitive(value)?))
    }
}

fn sensitive(value: String) -> Result<HeaderValue> {
    let mut header =
        HeaderValue::try_from(value).map_err(|_| anyhow!("Invalid WebDAV credentials"))?;
    header.set_sensitive(true);
    Ok(header)
}

fn hash_body<D: Digest>(mut input: impl Read) -> Result<String> {
    let mut hash = D::new();
    let mut buf = [0; 16 * 1024];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(hex::encode(hash.finalize()));
        }
        hash.update(&buf[..n]);
    }
}
