use super::{GithubRelease, UpdateStatus, parse_version, update_status};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local};
use std::time::Duration;
use ureq::http::{HeaderMap, HeaderValue, Response, header::AUTHORIZATION};

const LATEST: &str = "https://github.com/Y-ASLant/ElegantClipboard/releases/latest";
const TAG_PREFIX: &str = "https://github.com/Y-ASLant/ElegantClipboard/releases/tag/v";

// Keep credentials on the API request only, never on the shared download agent.
pub(super) fn releases(
    agent: &ureq::Agent,
    url: &str,
    token: Option<&str>,
) -> Result<Response<ureq::Body>, ureq::Error> {
    let request = || {
        agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .config()
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
    };
    if let Some(token) = token.map(str::trim).filter(|token| !token.is_empty())
        && let Ok(mut auth) = HeaderValue::from_str(&format!("Bearer {token}"))
    {
        auth.set_sensitive(true);
        let response = request().header(AUTHORIZATION, auth).call()?;
        if !matches!(response.status().as_u16(), 401 | 403 | 429) {
            return Ok(response);
        }
        // A token can be revoked or exhaust its quota after the build ships.
    }
    request().call()
}

// GitHub's latest redirect excludes prereleases. Never use it to answer a beta check.
pub(super) fn can_use_latest(current: &str, status: u16) -> bool {
    !current.contains('-') && matches!(status, 403 | 429 | 500..=599)
}

pub(super) fn api_error(status: u16, headers: &HeaderMap) -> String {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    if status == 429
        || (status == 403
            && (header("x-ratelimit-remaining") == Some("0") || header("retry-after").is_some()))
    {
        let retry = if let Some(seconds) = header("retry-after").and_then(|s| s.parse::<u64>().ok())
        {
            format!("请在 {seconds} 秒后重试")
        } else if let Some(reset) = header("x-ratelimit-reset")
            .and_then(|s| s.parse().ok())
            .and_then(|secs| DateTime::from_timestamp(secs, 0))
        {
            format!(
                "请在 {} 后重试",
                reset.with_timezone(&Local).format("%m-%d %H:%M:%S")
            )
        } else {
            "请稍后重试".into()
        };
        return format!("GitHub API 请求已限流（HTTP {status}），{retry}");
    }
    format!("GitHub 更新接口返回 HTTP {status}")
}

pub(super) fn stable_release(agent: &ureq::Agent, current: &str) -> Result<UpdateStatus> {
    let response = agent
        .head(LATEST)
        .config()
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .build()
        .call()?;
    ensure!(response.status().is_redirection(), "未找到稳定版跳转");
    let location = response
        .headers()
        .get("location")
        .context("缺少发布页地址")?
        .to_str()?;
    let Some(version) = newer_stable(current, location)? else {
        return Ok(update_status(current, Vec::new()));
    };
    // The redirect confirms the version, not the attachment names or checksums.
    // Keep the release page usable even when raw.githubusercontent.com is blocked.
    Ok(update_status(
        current,
        vec![GithubRelease {
            tag_name: version.into(),
            body: tagged_notes(agent, version).ok(),
            published_at: None,
            draft: false,
            prerelease: false,
            assets: Vec::new(),
        }],
    ))
}

fn newer_stable<'a>(current: &str, location: &'a str) -> Result<Option<&'a str>> {
    let version = location
        .strip_prefix(TAG_PREFIX)
        .context("发布页地址不匹配")?;
    ensure!(
        version.split('.').count() == 3 && version.bytes().all(|c| c.is_ascii_digit() || c == b'.'),
        "无效的稳定版标签"
    );
    let latest = parse_version(version).context("无效的稳定版版本号")?;
    Ok((latest > parse_version(current).context("无效的本地版本号")?).then_some(version))
}

fn tagged_notes(agent: &ureq::Agent, version: &str) -> Result<String> {
    let url = format!(
        "https://raw.githubusercontent.com/Y-ASLant/ElegantClipboard/v{version}/docs/CHANGELOG.md"
    );
    let text = agent
        .get(&url)
        .config()
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .call()?
        .into_body()
        .into_with_config()
        .limit(1024 * 1024)
        .read_to_string()?;
    Ok(release_section(&text, version))
}

fn release_section(text: &str, version: &str) -> String {
    let mut lines = text.split_inclusive('\n');
    let Some(heading) = lines.find(|line| starts_with_version(line, version)) else {
        return String::new();
    };
    let mut notes = heading.to_owned();
    notes.extend(lines.take_while(|line| !line.starts_with("## ")));
    notes
}

pub(super) fn starts_with_version(body: &str, version: &str) -> bool {
    body.strip_prefix("## ")
        .and_then(|text| text.split_whitespace().next())
        .is_some_and(|heading| heading.strip_prefix('v').unwrap_or(heading) == version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authentication_is_request_scoped_and_rejected_tokens_retry_once_anonymously() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::thread;
        use std::time::Instant;

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/releases", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            for (status, expect_auth) in [
                (200, true),
                (200, false),
                (200, false),
                (401, true),
                (200, false),
                (403, true),
                (200, false),
                (429, true),
                (429, false),
                (302, true),
            ] {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(2))
                        }
                        Err(error) => panic!("loopback accept: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut authenticated = false;
                for line in BufReader::new(&stream).lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("authorization")
                    {
                        assert!(value.trim() == "Bearer fixture");
                        authenticated = true;
                    }
                }
                assert_eq!(authenticated, expect_auth, "response status: {status}");
                write!(stream, "HTTP/1.1 {status} Test\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            }
        });
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .into();
        let check = |token| releases(&agent, &url, token).unwrap().status().as_u16();
        assert_eq!(check(Some(" fixture ")), 200);
        assert_eq!(check(None), 200);
        assert_eq!(check(Some(" ")), 200);
        for expected in [200, 200, 429, 302] {
            assert_eq!(check(Some("fixture")), expected);
        }
        server.join().unwrap();
    }

    #[test]
    fn rate_limit_fallback_is_stable_only_and_preserves_retry_time() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "1798215092".parse().unwrap());
        let local = DateTime::from_timestamp(1798215092, 0)
            .unwrap()
            .with_timezone(&Local);
        assert!(api_error(403, &headers).contains(&local.format("%H:%M:%S").to_string()));
        headers.insert("retry-after", "120".parse().unwrap());
        assert!(api_error(429, &headers).contains("120"));
        for code in [403, 429, 503] {
            assert!(can_use_latest("2.0.0", code));
            assert!(!can_use_latest("2.0.0-beta.28", code));
        }
        assert!(!can_use_latest("2.0.0", 404));
    }

    #[test]
    fn tagged_changelog_excludes_beta_and_other_releases() {
        let markdown =
            "# Changes\n## 2.0.1-beta.1\nbeta\n## 2.0.1 · Stable\n### Notes\nnew\n## 2.0.0\nold";
        assert_eq!(
            release_section(markdown, "2.0.1"),
            "## 2.0.1 · Stable\n### Notes\nnew\n"
        );
        assert!(release_section(markdown, "2.0.2").is_empty());
    }

    #[test]
    fn only_an_official_newer_stable_tag_can_offer_an_update() {
        let check = |url: &str| newer_stable("2.0.9", url).map(|v| v.map(str::to_owned));
        assert_eq!(
            check(&format!("{TAG_PREFIX}2.0.10")).unwrap().as_deref(),
            Some("2.0.10")
        );
        for version in ["1.2.10", "2.0.9"] {
            assert_eq!(check(&format!("{TAG_PREFIX}{version}")).unwrap(), None);
        }
        for suffix in ["3.0.0-beta.1", "3.0.0/other", "3.0.0.1", "3.0", "3..1"] {
            assert!(check(&format!("{TAG_PREFIX}{suffix}")).is_err());
        }
        assert!(check("https://example.org/releases/tag/v3.0.0").is_err());
    }
}
