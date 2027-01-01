use anyhow::{Context, Result, ensure};
use update_manifest::{MAX_MANIFEST_BYTES, Manifest, parse_version};

/// GitHub's /latest excludes prereleases. Atom is only a locator for beta
/// assets; it supplies neither trusted update metadata nor download links.
fn beta_tag(feed: &str, releases: &str) -> Result<Option<String>> {
    let doc = roxmltree::Document::parse(feed).context("无法解析测试版发布列表")?;
    let root = doc.root_element();
    ensure!(root.has_tag_name("feed"), "测试版发布列表格式无效");
    let prefix = format!("{releases}/tag/v");
    let newest = root
        .children()
        .filter(|entry| entry.has_tag_name("entry"))
        .flat_map(|entry| entry.children())
        .filter(|link| link.has_tag_name("link") && link.attribute("rel") == Some("alternate"))
        .filter_map(|link| link.attribute("href")?.strip_prefix(&prefix))
        .filter_map(parse_version)
        .filter(|version| !version.pre.is_empty())
        .max();
    Ok(newest.map(|version| version.to_string()))
}

fn get(agent: &ureq::Agent, url: &str, limit: usize, name: &str) -> Result<Vec<u8>> {
    let response = agent
        .get(url)
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .with_context(|| format!("无法连接 GitHub 获取{name}，请检查网络或代理设置"))?;
    let status = response.status();
    ensure!(status.as_u16() != 404, "未找到{name}，请稍后重试");
    ensure!(status.as_u16() == 200, "无法获取{name}（HTTP {status}）");
    response
        .into_body()
        .into_with_config()
        .limit(limit as u64)
        .read_to_vec()
        .with_context(|| format!("读取{name}失败或内容过大"))
}

pub(super) fn latest(
    agent: &ureq::Agent,
    releases: &str,
    beta: bool,
    public_key: &str,
) -> Result<Option<Manifest>> {
    let tag = if beta {
        let feed = get(
            agent,
            &format!("{releases}.atom"),
            4 * 1024 * 1024,
            "测试版发布列表",
        )?;
        let Some(tag) = beta_tag(std::str::from_utf8(&feed)?, releases)? else {
            return Ok(None);
        };
        Some(tag)
    } else {
        None
    };
    let url = match &tag {
        Some(version) => format!("{releases}/download/v{version}/latest.json"),
        None => format!("{releases}/latest/download/latest.json"),
    };
    let raw = get(agent, &url, MAX_MANIFEST_BYTES, "更新清单")?;
    let signature = get(agent, &format!("{url}.sig"), 64, "更新清单签名")?;
    let manifest = update_manifest::verify(&raw, &signature, public_key)?;
    if let Some(tag) = tag {
        ensure!(manifest.version == tag, "签名清单与测试版标签不符");
    }
    Ok(Some(manifest))
}
