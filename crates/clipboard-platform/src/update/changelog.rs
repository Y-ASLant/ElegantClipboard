use super::{Manifest, parse_version};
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

/// Always show this build's notes, including before the first network response.
pub fn bundled_history() -> Arc<[ReleaseNote]> {
    history(env!("CARGO_PKG_VERSION"), None)
}

fn sections<'a>(
    document: &'a str,
    through: &str,
) -> impl Iterator<Item = (&'a str, &'a str, &'a str)> {
    let limit = parse_version(through);
    document
        .split("\n## ")
        .enumerate()
        .filter_map(move |(index, section)| {
            let section = if index == 0 {
                section.strip_prefix("## ")?
            } else {
                section
            };
            let (heading, body) = section.split_once('\n')?;
            let version = heading.split_whitespace().next()?.trim_start_matches('v');
            let parsed = parse_version(version)?;
            let limit = limit.as_ref()?;
            if parsed.pre.is_empty() != limit.pre.is_empty()
                || &parsed > limit
                || body.trim().is_empty()
            {
                return None;
            }
            Some((
                version,
                heading_date(heading).unwrap_or_default(),
                body.trim(),
            ))
        })
}

pub(super) fn history(current: &str, remote: Option<&Manifest>) -> Arc<[ReleaseNote]> {
    let mut entries = Vec::new();
    if let Some(manifest) = remote {
        for (version, date, body) in sections(&manifest.changelog, &manifest.version) {
            entries.push(ReleaseNote {
                version: version.into(),
                date: date.into(),
                body: Cow::Owned(body.to_owned()),
            });
        }
    }
    for (version, date, body) in sections(CHANGELOG, current) {
        if let Some(entry) = entries.iter_mut().find(|entry| entry.version == version) {
            if entry.date.is_empty() {
                entry.date = date.into();
            }
        } else {
            entries.push(ReleaseNote {
                version: version.into(),
                date: date.into(),
                body: Cow::Borrowed(body),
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
