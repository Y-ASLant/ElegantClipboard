use anyhow::{Result, anyhow, ensure};
use roxmltree::Node;
use ureq::http::{HeaderValue, StatusCode};
use url::Url;

pub(super) enum Resource {
    Collection,
    File(Option<HeaderValue>),
}

fn dav(node: Node<'_, '_>, tag: &str) -> bool {
    node.has_tag_name(("DAV:", tag))
}

pub(super) fn parse(xml: &str, url: &Url) -> Result<Resource> {
    let document = roxmltree::Document::parse(xml)
        .map_err(|_| anyhow!("Invalid WebDAV PROPFIND XML response"))?;
    let root = document.root_element();
    ensure!(
        dav(root, "multistatus"),
        "Invalid WebDAV PROPFIND multistatus response"
    );
    let mut resources = root.children().filter(|node| dav(*node, "response"));
    let resource = resources
        .next()
        .filter(|_| resources.next().is_none())
        .ok_or_else(|| anyhow!("Expected one resource in WebDAV Depth 0 response"))?;
    let mut kind = None;
    let mut etag = None;
    for propstat in resource.children().filter(|node| dav(*node, "propstat")) {
        let status = propstat
            .children()
            .find(|node| dav(*node, "status"))
            .and_then(|node| node.text())
            .and_then(|line| line.split_ascii_whitespace().nth(1))
            .and_then(|code| code.parse::<StatusCode>().ok());
        if status != Some(StatusCode::OK) {
            continue;
        }
        for property in propstat
            .children()
            .filter(|node| dav(*node, "prop"))
            .flat_map(|node| node.children())
        {
            if dav(property, "resourcetype") {
                ensure!(kind.is_none(), "Ambiguous WebDAV resource type");
                kind = Some(property);
            } else if dav(property, "getetag") {
                ensure!(etag.is_none(), "Ambiguous WebDAV ETag");
                etag = Some(property);
            }
        }
    }
    let kind = kind.ok_or_else(|| anyhow!("Missing WebDAV resource type"))?;
    if kind.children().any(|child| dav(child, "collection")) {
        return Ok(Resource::Collection);
    }
    // Only the empty DAV:resourcetype identifies an ordinary file. Never
    // follow a server-provided href or authorize deletion of a different URL.
    ensure!(
        kind.children()
            .all(|node| !node.is_element() && node.text().is_none_or(|s| s.trim().is_empty())),
        "Unrecognized WebDAV resource type"
    );
    for href in resource.children().filter(|node| dav(*node, "href")) {
        ensure!(
            href.text().and_then(|s| url.join(s).ok()).as_ref() == Some(url),
            "WebDAV PROPFIND returned a different file"
        );
    }
    Ok(Resource::File(etag.and_then(strong_etag)))
}

fn strong_etag(node: Node<'_, '_>) -> Option<HeaderValue> {
    // RFC 9110 entity-tag: reject weak validators, wildcards and lists. In
    // particular, do not forward an arbitrary server string as If-Match.
    if node.children().count() != 1 {
        return None;
    }
    let value = node.text()?.trim();
    let opaque = value.strip_prefix('"')?.strip_suffix('"')?;
    if !opaque
        .bytes()
        .all(|b| matches!(b, 0x21 | 0x23..=0x7e | 0x80..=0xff))
    {
        return None;
    }
    HeaderValue::from_str(value).ok()
}
