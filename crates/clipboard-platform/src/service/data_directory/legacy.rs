use super::{PROFILE_ENTRIES, inside_profile_entry, lock_instance, regular_metadata, same_path};
use anyhow::{Context, Result, ensure};
use clipboard_core::database::Database;
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::SystemTime,
};

// 1.2.10 kept these beside the executable. Never follow config.json's data_path.
const LEGACY_EXE: &str = "elegant-clipboard.exe";
const MEDIA: [&str; 3] = ["images", "icons", "staged"];
const SIDECARS: [&str; 3] = [
    "clipboard.db-wal",
    "clipboard.db-shm",
    "clipboard.db-journal",
];

/// Only a successful inspection can supply a cleanup request to the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyInstallation {
    directory: PathBuf,
    database_modified: Option<SystemTime>,
    executable_stamp: Option<(u64, SystemTime)>,
}

impl LegacyInstallation {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn has_database(&self) -> bool {
        self.database_modified.is_some()
    }

    pub fn executable_name(&self) -> Option<&'static str> {
        self.executable_stamp.map(|_| LEGACY_EXE)
    }

    pub(in crate::service) fn find(active: &Path) -> Result<Option<Self>> {
        let exe = std::env::current_exe()?;
        Self::inspect(exe.parent().context("无法确定安装目录")?, active)
    }

    fn inspect(directory: &Path, active: &Path) -> Result<Option<Self>> {
        let has_database = directory.join("clipboard.db").try_exists()?;
        if (!has_database && !directory.join(LEGACY_EXE).try_exists()?)
            || same_path(directory, active)
        {
            return Ok(None);
        }
        regular_metadata(directory)?;
        let directory = directory.canonicalize()?;
        let active = active.canonicalize()?;
        // A custom profile may live in a subfolder, but not in a tree we remove.
        if inside_profile_entry(&directory, &active) || inside_profile_entry(&active, &directory) {
            return Ok(None);
        }
        // A portable copy of the current app may have been renamed to the 1.x name.
        let exe = directory.join(LEGACY_EXE);
        let executable_stamp = match regular_metadata(&exe) {
            Ok(meta) if meta.is_file() && !same_path(&exe, &std::env::current_exe()?) => {
                Some((meta.len(), meta.modified()?))
            }
            Ok(_) => None,
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        // Without a legacy database, no sibling files or folders are known to be ours.
        if !has_database {
            return Ok(executable_stamp.map(|stamp| Self {
                directory,
                database_modified: None,
                executable_stamp: Some(stamp),
            }));
        }
        let database = directory.join("clipboard.db");
        let metadata = regular_metadata(&database)?;
        ensure!(metadata.is_file(), "旧版数据库不是普通文件");
        // SQLite may open the sidecars even when the main connection is read-only.
        for name in SIDECARS {
            check_entry(&directory.join(name), false)?;
        }
        if !Database::is_legacy_database(&database)? {
            return Ok(None);
        }
        for name in MEDIA {
            check_entry(&directory.join(name), true)?;
        }
        for name in ["app.log", "config.json", "instance.lock"] {
            check_entry(&directory.join(name), false)?;
        }
        // Also protect an active images/ or other profile entry linked back into the old tree.
        for name in PROFILE_ENTRIES {
            match active.join(name).canonicalize() {
                Ok(path) => ensure!(
                    path != directory && !inside_profile_entry(&directory, &path),
                    "当前数据仍在使用安装目录中的 {name}"
                ),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Some(Self {
            directory,
            database_modified: Some(metadata.modified()?),
            executable_stamp,
        }))
    }

    fn remove_executable(&self) -> Result<()> {
        if let Some(name) = self.executable_name() {
            fs::remove_file(self.directory.join(name))
                .with_context(|| format!("无法删除 {name}，请退出旧版程序后重试"))?;
        }
        Ok(())
    }

    pub(in crate::service) fn cleanup(self, active: &Path) -> Result<()> {
        let directory = &self.directory;
        let _instance =
            if self.has_database() && check_entry(&directory.join("instance.lock"), false)? {
                Some(lock_instance(directory)?)
            } else {
                None
            };
        ensure!(
            Self::inspect(directory, active)?.as_ref() == Some(&self),
            "安装目录中的文件已更改，请重新整理"
        );
        if !self.has_database() {
            return self.remove_executable();
        }
        // 1.x does not take the GPUI instance lock. Keep the database closed to
        // other readers and writers until its files have been removed.
        let database = directory.join("clipboard.db");
        let mut options = File::options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(4); // FILE_SHARE_DELETE
        }
        let guard = options
            .read(true)
            .open(&database)
            .context("无法独占旧版数据库，请退出旧版后重试")?;
        guard.try_lock().context("旧版数据库正在使用中")?;

        // An in-use executable must fail before any of its data is removed.
        self.remove_executable()?;
        // Leave the database as the ownership marker until media cleanup succeeds.
        for name in MEDIA {
            let path = directory.join(name);
            if check_entry(&path, true)? {
                fs::remove_dir_all(&path).with_context(|| format!("无法清理旧版 {name}"))?;
            }
        }
        let config = directory.join("config.json");
        if check_entry(&config, false)? && is_legacy_config(&config)? {
            fs::remove_file(config)?;
        }
        for name in ["app.log"].into_iter().chain(SIDECARS) {
            let path = directory.join(name);
            if check_entry(&path, false)? {
                fs::remove_file(path).with_context(|| format!("无法删除 {name}"))?;
            }
        }
        fs::remove_file(database).context("无法删除旧版数据库")
    }
}

fn check_entry(path: &Path, directory: bool) -> Result<bool> {
    match regular_metadata(path) {
        Ok(meta) => {
            ensure!(
                meta.is_dir() == directory,
                "文件类型异常：{}",
                path.display()
            );
            Ok(true)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn is_legacy_config(path: &Path) -> Result<bool> {
    let bytes = fs::read(path)?;
    Ok(
        serde_json::from_slice::<serde_json::Value>(&bytes).is_ok_and(|value| {
            value.get("data_path").is_some()
                && (value.get("log_to_file").is_some() || value.get("run_as_admin").is_some())
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipboard_core::History;
    use rusqlite::Connection;

    fn create_legacy(root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        Connection::open(root.join("clipboard.db"))?.execute_batch(include_str!(
            "../../../../clipboard-core/src/database/v1_2_10.sql"
        ))?;
        for name in MEDIA {
            fs::create_dir_all(root.join(name))?;
            fs::write(root.join(name).join("legacy.png"), b"old")?;
        }
        Ok(())
    }

    #[test]
    fn cleanup_removes_only_legacy_data_after_confirmation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = install.join("current");
        let history = History::open(active.join("clipboard.db"))?;
        let id = history.capture("current history")?.unwrap();
        fs::create_dir(active.join("images"))?;
        fs::write(active.join("images/current.png"), b"current")?;
        create_legacy(&install)?;
        // Preserve the files of an uncheckpointed 1.x session with no open handles.
        let source = temp.path().join("source");
        create_legacy(&source)?;
        let writer = Connection::open(source.join("clipboard.db"))?;
        writer.execute_batch(
            "PRAGMA journal_mode=WAL;
             INSERT INTO settings (key, value) VALUES ('sample', 'pending');",
        )?;
        for name in ["clipboard.db", "clipboard.db-wal", "clipboard.db-shm"] {
            fs::copy(source.join(name), install.join(name))?;
        }
        drop(writer);
        fs::write(install.join("app.log"), b"log")?;
        fs::write(
            install.join("config.json"),
            serde_json::to_vec(&serde_json::json!({"data_path": active, "log_to_file": true}))?,
        )?;
        fs::create_dir(install.join("staged/hash"))?;
        fs::write(install.join("staged/hash/copy"), b"copy")?;
        let old_exe = install.join("elegant-clipboard.exe");
        fs::write(&old_exe, b"old executable")?;
        let keep = [
            "ElegantClipboard.exe",
            "elegant-clipboard-backup.exe",
            "uninstall.exe",
            "data-location",
            "backup.zip",
            "personal.txt",
        ];
        for name in keep {
            fs::write(install.join(name), b"keep")?;
        }
        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        assert!(install.join("clipboard.db").is_file());
        assert!(install.join("clipboard.db-wal").is_file());
        assert!(install.join("clipboard.db-shm").is_file());
        assert_eq!(fs::read(install.join("staged/hash/copy"))?, b"copy");
        assert!(old_exe.is_file());

        pending.cleanup(&active)?;
        assert!(!old_exe.exists());

        for name in
            MEDIA
                .into_iter()
                .chain(SIDECARS)
                .chain(["clipboard.db", "app.log", "config.json"])
        {
            assert!(!install.join(name).exists(), "{name}");
        }
        for name in keep {
            assert_eq!(fs::read(install.join(name))?, b"keep");
        }
        assert_eq!(history.text(id)?, "current history");
        assert_eq!(fs::read(active.join("images/current.png"))?, b"current");
        assert!(LegacyInstallation::inspect(&install, &active)?.is_none());
        Ok(())
    }

    #[test]
    fn upgraded_legacy_installation_is_recognized_without_rewriting_it() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let active = temp.path().join("active");
        let history = History::open(active.join("clipboard.db"))?;
        let id = history.capture("keep current history")?.unwrap();
        for (name, extra) in [
            (
                "columns",
                "ALTER TABLE clipboard_items ADD COLUMN files_valid INTEGER DEFAULT 1;",
            ),
            (
                "retired",
                "CREATE TABLE item_groups (item_id INTEGER, group_id INTEGER);",
            ),
            (
                "both",
                "ALTER TABLE clipboard_items ADD COLUMN note TEXT;
                      ALTER TABLE clipboard_items ADD COLUMN is_favorite_pinned INTEGER DEFAULT 0;
                      CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT);
                      CREATE TABLE item_tags (item_id INTEGER, tag_id INTEGER);",
            ),
        ] {
            let install = temp.path().join(name);
            create_legacy(&install)?;
            let db = install.join("clipboard.db");
            let exe = install.join(LEGACY_EXE);
            fs::write(&exe, b"old executable")?;
            let conn = Connection::open(&db)?;
            conn.execute_batch(extra)?;
            conn.execute_batch(
                "INSERT INTO clipboard_items (content_type, text_content, content_hash, semantic_hash)
                 VALUES ('text', 'not imported', 'a', 'a');",
            )?;
            drop(conn);
            let before = fs::read(&db)?;
            // Declining cleanup leaves even an upgraded 1.x database byte-for-byte intact.
            let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
            assert!(pending.has_database());
            assert_eq!(fs::read(&db)?, before);
            assert!(exe.is_file());
            assert_eq!(fs::read(install.join("images/legacy.png"))?, b"old");
            pending.cleanup(&active)?;
            assert!(!db.exists() && !exe.exists());
            for dir in MEDIA {
                assert!(!install.join(dir).exists());
            }
            assert_eq!(history.text(id)?, "keep current history");
        }
        Ok(())
    }

    #[test]
    fn extra_columns_cannot_authorize_cleanup_of_an_unrecognized_profile() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        for (name, incompatible) in [
            (
                "current",
                "ALTER TABLE clipboard_items ADD COLUMN note TEXT;
                         ALTER TABLE clipboard_items ADD COLUMN categories INTEGER;
                         ALTER TABLE clipboard_items ADD COLUMN is_favorite_pinned INTEGER;",
            ),
            ("partial", "CREATE TABLE native_formats (item_id INTEGER);"),
            ("unknown", "CREATE TABLE unrelated (id INTEGER);"),
            (
                "missing",
                "ALTER TABLE clipboard_items DROP COLUMN file_payload;",
            ),
            ("groups", "ALTER TABLE groups DROP COLUMN color;"),
            ("settings", "ALTER TABLE settings DROP COLUMN updated_at;"),
        ] {
            let install = temp.path().join(name);
            create_legacy(&install)?;
            let db = install.join("clipboard.db");
            let exe = install.join(LEGACY_EXE);
            fs::write(&exe, b"old executable")?;
            let conn = Connection::open(&db)?;
            conn.execute_batch("ALTER TABLE clipboard_items ADD COLUMN files_valid INTEGER;")?;
            drop(conn);
            let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
            Connection::open(&db)?.execute_batch(incompatible)?;
            assert!(
                LegacyInstallation::inspect(&install, &active)?.is_none(),
                "{name}"
            );
            assert!(pending.cleanup(&active).is_err(), "{name}");
            assert!(db.is_file() && exe.is_file());
            assert_eq!(fs::read(install.join("images/legacy.png"))?, b"old");
        }
        Ok(())
    }

    #[test]
    fn executable_alone_never_authorizes_removing_other_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        fs::create_dir_all(install.join("images"))?;
        let exe = install.join("elegant-clipboard.exe");
        fs::write(&exe, b"old app")?;
        for name in [
            "images/photo.png",
            "app.log",
            "config.json",
            "uninstall.exe",
        ] {
            fs::write(install.join(name), b"keep")?;
        }
        assert!(LegacyInstallation::inspect(&install, &install)?.is_none());
        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        assert!(!pending.has_database());
        assert!(exe.is_file());
        pending.cleanup(&active)?;
        assert!(!exe.exists());
        for name in [
            "images/photo.png",
            "app.log",
            "config.json",
            "uninstall.exe",
        ] {
            assert_eq!(fs::read(install.join(name))?, b"keep");
        }
        assert!(LegacyInstallation::inspect(&install, &active)?.is_none());
        Ok(())
    }

    #[test]
    fn executable_only_confirmation_cannot_expand_to_a_new_database() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        fs::create_dir(&install)?;
        let exe = install.join(LEGACY_EXE);
        fs::write(&exe, b"old app")?;
        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        create_legacy(&install)?;
        assert!(pending.cleanup(&active).is_err());
        assert!(exe.is_file());
        assert!(install.join("clipboard.db").is_file());
        assert_eq!(fs::read(install.join("images/legacy.png"))?, b"old");
        Ok(())
    }

    #[test]
    fn active_and_unrelated_profiles_are_not_cleanup_candidates() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        fs::create_dir_all(install.join("images"))?;
        fs::write(install.join("images/family.png"), b"photo")?;
        assert!(LegacyInstallation::inspect(&install, &active)?.is_none());
        create_legacy(&install)?;
        assert!(LegacyInstallation::inspect(&install, &install.join("."))?.is_none());
        let nested = install.join("images/current");
        fs::create_dir(&nested)?;
        assert!(LegacyInstallation::inspect(&install, &nested)?.is_none());

        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        let other = History::open(install.join("clipboard.db"))?;
        let id = other.capture("newer profile")?.unwrap();
        assert!(LegacyInstallation::inspect(&install, &active)?.is_none());
        assert!(pending.cleanup(&active).is_err());
        assert_eq!(other.text(id)?, "newer profile");
        assert_eq!(fs::read(install.join("images/family.png"))?, b"photo");
        Ok(())
    }

    #[test]
    fn busy_installation_is_preserved_and_cleanup_can_be_retried() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        create_legacy(&install)?;
        fs::write(install.join("config.json"), br#"{"unrelated":true}"#)?;
        let old_exe = install.join(LEGACY_EXE);
        fs::write(&old_exe, b"old executable")?;
        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        let lock = lock_instance(&install)?;
        assert!(pending.clone().cleanup(&active).is_err());
        drop(lock);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let legacy = Connection::open(install.join("clipboard.db"))?;
            assert!(pending.clone().cleanup(&active).is_err());
            drop(legacy);
            let running = File::options().read(true).share_mode(1).open(&old_exe)?;
            assert!(pending.clone().cleanup(&active).is_err());
            drop(running);
        }
        assert_eq!(fs::read(&old_exe)?, b"old executable");
        assert_eq!(fs::read(install.join("images/legacy.png"))?, b"old");
        pending.cleanup(&active)?;
        assert!(!old_exe.exists());
        assert!(!install.join("clipboard.db").exists());
        assert_eq!(
            fs::read(install.join("config.json"))?,
            br#"{"unrelated":true}"#
        );
        Ok(())
    }

    #[test]
    fn cleanup_does_not_delete_an_executable_added_after_inspection() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        create_legacy(&install)?;
        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        let exe = install.join(LEGACY_EXE);
        fs::write(&exe, b"new installation")?;
        assert!(pending.cleanup(&active).is_err());
        assert_eq!(fs::read(exe)?, b"new installation");
        assert!(install.join("clipboard.db").is_file());
        Ok(())
    }

    #[test]
    fn media_link_swapped_in_after_inspection_is_not_followed() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("install");
        let active = temp.path().join("active");
        fs::create_dir(&active)?;
        fs::write(active.join("clipboard.db"), b"active")?;
        create_legacy(&install)?;
        let pending = LegacyInstallation::inspect(&install, &active)?.unwrap();
        let link = install.join("staged");
        fs::remove_dir_all(&link)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&active, &link)?;
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&active)
                .output()?
                .status
                .success()
        );
        assert!(pending.cleanup(&active).is_err());
        assert_eq!(fs::read(active.join("clipboard.db"))?, b"active");
        assert_eq!(fs::read(install.join("images/legacy.png"))?, b"old");
        Ok(())
    }
}
