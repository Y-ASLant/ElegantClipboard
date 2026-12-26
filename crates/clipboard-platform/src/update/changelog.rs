use super::{GithubRelease, github, parse_version};
use std::{borrow::Cow, fs, io::Write, path::Path, sync::Arc};

const CHANGELOG: &str = include_str!("../../../../docs/CHANGELOG.md");

#[derive(Debug, Clone)]
pub struct ReleaseNote {
    pub version: String,
    pub date: String,
    pub body: Cow<'static, str>,
}

fn heading_date(heading: &str) -> Option<&str> {
    heading
        .split_whitespace()
        .find(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok())
}

impl ReleaseNote {
    pub(super) fn from_release(release: GithubRelease) -> Self {
        let version = release.tag_name.trim_start_matches('v').to_owned();
        let mut date = release
            .published_at
            .as_deref()
            .and_then(|value| value.get(..10))
            .unwrap_or_default()
            .to_owned();
        let body = release.body.unwrap_or_default();
        let mut text = body.trim();
        if github::starts_with_version(text, &version) {
            let (heading, rest) = text.split_once('\n').unwrap_or((text, ""));
            if date.is_empty() {
                date = heading_date(heading).unwrap_or_default().into();
            }
            text = rest.trim_start();
        }
        let body = if text.len() == body.len() {
            body
        } else {
            text.to_owned()
        };
        Self {
            version,
            date,
            body: Cow::Owned(body),
        }
    }
}

/// Always show this build's notes, including before the first network response.
pub fn bundled_history() -> Arc<[ReleaseNote]> {
    history(env!("CARGO_PKG_VERSION"), std::iter::empty())
}

pub(super) fn history(
    current: &str,
    remote: impl Iterator<Item = ReleaseNote>,
) -> Arc<[ReleaseNote]> {
    let mut entries: Vec<_> = remote.collect();
    let installed = parse_version(current);
    for section in CHANGELOG.split("\n## ").skip(1) {
        let Some((heading, body)) = section.split_once('\n') else {
            continue;
        };
        let Some(version) = heading.split_whitespace().next() else {
            continue;
        };
        let version = version.trim_start_matches('v');
        let Some(parsed) = parse_version(version) else {
            continue;
        };
        if Some(parsed) > installed || version.contains('-') != current.contains('-') {
            continue;
        }
        let date = heading_date(heading).unwrap_or_default();
        if let Some(existing) = entries.iter_mut().find(|entry| entry.version == version) {
            if existing.body.is_empty() {
                existing.body = Cow::Borrowed(body.trim());
            }
            if existing.date.is_empty() {
                existing.date = date.into();
            }
        } else {
            entries.push(ReleaseNote {
                version: version.into(),
                date: date.into(),
                body: Cow::Borrowed(body.trim()),
            });
        }
    }
    if !entries.iter().any(|entry| entry.version == current) {
        entries.push(ReleaseNote {
            version: current.into(),
            date: String::new(),
            body: Cow::Borrowed(""),
        });
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(parse_version(&entry.version)));
    entries.dedup_by(|a, b| a.version == b.version);
    entries.into()
}

/// Track the last version actually run in this data directory, not the adjacent release.
pub(crate) fn record_version(root: &Path, current: &str) -> std::io::Result<Option<String>> {
    let directory = root.join("update");
    let path = directory.join("versions");
    let record = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut lines = record.lines();
    let last = lines.next();
    if last == Some(current) {
        return Ok(lines.next().map(str::to_owned));
    }
    let previous = last
        .filter(|last| parse_version(last).is_some_and(|old| Some(old) < parse_version(current)));
    fs::create_dir_all(&directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(file, "{current}")?;
    if let Some(previous) = previous {
        writeln!(file, "{previous}")?;
    }
    file.persist(path)?;
    Ok(previous.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_version_survives_restart_and_skipped_releases_but_not_downgrade()
    -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let start = |v| record_version(root.path(), v);
        assert_eq!(start("2.0.0")?, None);
        assert_eq!(start("2.0.4")?.as_deref(), Some("2.0.0"));
        assert_eq!(start("2.0.4")?.as_deref(), Some("2.0.0"));
        assert_eq!(start("2.0.3")?, None);
        Ok(())
    }
}
