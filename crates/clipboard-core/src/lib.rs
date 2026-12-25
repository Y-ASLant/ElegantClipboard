//! Shared clipboard-history use cases. No dependency on a desktop UI or platform API.
pub mod backup;
pub(crate) mod backup_common;
mod blob_store;
mod captured_formats;
pub(crate) mod clipboard;
pub mod database;
mod editing;
pub(crate) mod file_copy_cleanup;
mod files;
mod groups;
pub mod html_text;
mod image;
pub mod import;
pub mod legacy_backup;
pub mod legacy_migration;
mod merge;
pub(crate) mod native_format;
pub mod preferences;
pub(crate) mod preview;
mod reorder;
pub mod retention;
pub mod rich;
pub(crate) mod same_text;
pub mod search;
pub mod text_transform;
pub mod todo_assets;
mod todos;
pub mod webdav;
pub use blob_store::sweep_pending_at;
pub use files::{
    IMAGE_FILE_EXTENSIONS, MAX_FILE_PATHS, MAX_PATH_LIST_BYTES, image_file_paths,
    is_image_file_path, parse_file_paths_for_display,
};
pub use image::{DeletionOutcome, MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, SavedImage, save_png};
pub use merge::MergedContent;
pub use native_format::{
    MAX_NATIVE_FORMAT_BYTES, MAX_NATIVE_FORMAT_TOTAL_BYTES, NativeFormatCapture,
};
pub use preview::{FilePreviewEntry, PreviewContent};
pub use text_transform::TextTransform;
pub use todos::{Todo, TodoDeskNote, TodoReminder, TodoStatus};

use anyhow::{Context, Result, bail};
use database::{
    ClipboardItem, ClipboardRepository, ContentType, Database, Group, GroupRepository,
    NewClipboardItem, QueryOptions,
};
use preferences::{DedupStrategy, Preferences};
use std::path::{Path, PathBuf};

pub const MAX_TEXT_BYTES: usize = 1024 * 1024;
pub const HISTORY_LIMIT: i64 = 10_000;
pub const PAGE_SIZE: i64 = 100;
/// Number of history rows fetched together by the desktop list and its startup snapshot.
pub const HISTORY_PAGE_ROWS: usize = 256;
/// 条目备注上限（字符数）。
pub const MAX_NOTE_CHARS: usize = 2_000;

pub fn is_url_text(text: &str) -> bool {
    clipboard::is_url(text)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ContentCategory {
    #[default]
    All,
    Text,
    Image,
    Url,
    Other,
}

pub const CATEGORY_TEXT: u32 = 1;
pub const CATEGORY_IMAGE: u32 = 2;
pub const CATEGORY_URL: u32 = 4;
pub const CATEGORY_FILES: u32 = 8;

impl ContentCategory {
    /// 分类页读取的归属位。全部不筛选。
    pub fn mask(self) -> Option<u32> {
        match self {
            Self::All => None,
            Self::Text => Some(CATEGORY_TEXT),
            Self::Image => Some(CATEGORY_IMAGE),
            Self::Url => Some(CATEGORY_URL),
            Self::Other => Some(CATEGORY_IMAGE | CATEGORY_FILES | CATEGORY_URL),
        }
    }

    /// 一条记录可以同时属于多个分类。采集和编辑都写这个结果，查询只读它。
    pub fn membership(kind: Option<ContentType>, text: Option<&str>, paths: &[String]) -> u32 {
        let mut categories = match kind {
            Some(ContentType::Text | ContentType::Html | ContentType::Rtf) => CATEGORY_TEXT,
            Some(ContentType::Url) => CATEGORY_TEXT | CATEGORY_URL,
            Some(ContentType::Image) => CATEGORY_IMAGE,
            Some(ContentType::Files) => CATEGORY_FILES,
            None => 0,
        };
        if image_file_paths(paths) {
            categories |= CATEGORY_IMAGE;
        }
        if matches!(
            kind,
            Some(ContentType::Text | ContentType::Html | ContentType::Rtf)
        ) && text.is_some_and(clipboard::is_url)
        {
            categories |= CATEGORY_URL;
        }
        categories
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryScope<'a> {
    pub search: &'a str,
    pub favorite_only: bool,
    pub category: ContentCategory,
    pub group_id: Option<i64>,
    pub source_app: Option<&'a str>,
}

impl HistoryScope<'_> {
    fn options(self) -> QueryOptions {
        QueryOptions {
            search: (!self.search.is_empty()).then(|| self.search.to_owned()),
            favorite_only: self.favorite_only,
            category_mask: self.category.mask(),
            group_id: self.group_id,
            source_app: self.source_app.map(str::to_owned),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistorySource {
    pub name: String,
    pub icon: Option<String>,
    pub count: i64,
}

#[derive(Clone)]
pub struct History {
    repo: ClipboardRepository,
    db: Database,
}

/// 条目预览文本统一截断上限；所有写入路径共用，避免各路径长度漂移。
pub(crate) const PREVIEW_MAX_CHARS: usize = 240;

pub(crate) fn truncate_preview(text: &str) -> String {
    text.chars().take(PREVIEW_MAX_CHARS).collect()
}

impl History {
    pub fn open(path: PathBuf) -> Result<Self> {
        let db = Database::new(path)?;
        Ok(Self::new(&db))
    }

    pub fn new(db: &Database) -> Self {
        Self {
            repo: ClipboardRepository::new(db),
            db: db.clone(),
        }
    }

    /// 跨置顶分区时返回新的置顶状态，单纯排序返回 `None`。
    pub fn reorder(
        &self,
        from: i64,
        to: i64,
        after: bool,
        favorite_only: bool,
    ) -> Result<Option<bool>> {
        self.reorder_in_group(from, to, after, favorite_only, None)
    }

    pub fn reorder_in_group(
        &self,
        from: i64,
        to: i64,
        after: bool,
        favorite_only: bool,
        group_id: Option<i64>,
    ) -> Result<Option<bool>> {
        reorder::move_item(&self.db, from, to, after, favorite_only, group_id)
    }

    pub fn groups(&self) -> Result<Vec<Group>> {
        Ok(GroupRepository::new(&self.db).list_with_count()?)
    }

    pub fn reorder_group(&self, from: i64, to: i64, after: bool) -> Result<()> {
        groups::reorder(&self.db, from, to, after)
    }

    pub fn create_group(&self, name: &str) -> Result<Group> {
        let name = Self::checked_group_name(name)?;
        if self.groups()?.iter().any(|group| group.name == name) {
            bail!("分组名称已存在");
        }
        Ok(GroupRepository::new(&self.db).create(name)?)
    }

    pub fn rename_group(&self, id: i64, name: &str) -> Result<Group> {
        let name = Self::checked_group_name(name)?;
        let groups = self.groups()?;
        let current = groups
            .iter()
            .find(|group| group.id == id)
            .ok_or_else(|| anyhow::anyhow!("分组已不存在"))?;
        if groups
            .iter()
            .any(|group| group.id != id && group.name == name)
        {
            bail!("分组名称已存在");
        }
        if current.name == name {
            return Ok(current.clone());
        }
        GroupRepository::new(&self.db).rename(id, name)?;
        Ok(Group {
            name: name.to_owned(),
            ..current.clone()
        })
    }

    pub fn delete_group_preserving_items(&self, id: i64) -> Result<usize> {
        groups::delete_preserving_items(&self.db, id)
    }

    fn checked_group_name(name: &str) -> Result<&str> {
        let name = name.trim();
        if name.is_empty() {
            bail!("请输入分组名称");
        }
        if name.chars().count() > 40 || name.len() > 160 {
            bail!("分组名称不能超过 40 个字符或 160 字节");
        }
        Ok(name)
    }

    pub fn move_to_group(
        &self,
        id: i64,
        source_group_id: Option<i64>,
        target_group_id: Option<i64>,
    ) -> Result<()> {
        let item = self.item(id)?;
        if item.group_id != source_group_id {
            bail!("记录已经移动，请刷新列表后重试");
        }
        if source_group_id == target_group_id {
            return Ok(());
        }
        if let Some(target) = target_group_id
            && !self.groups()?.iter().any(|group| group.id == target)
        {
            bail!("目标分组已不存在");
        }
        GroupRepository::new(&self.db).move_item_to_group(id, target_group_id)?;
        Ok(())
    }

    pub fn capture(&self, text: &str) -> Result<Option<i64>> {
        self.capture_inner(text, None)
    }

    pub fn capture_with_media(&self, text: &str, images_dir: &Path) -> Result<Option<i64>> {
        self.capture_inner(text, Some(images_dir))
    }

    pub fn set_source_app(&self, id: i64, name: &str, icon: Option<&str>) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 128 {
            bail!("来源应用名称无效");
        }
        if !self.repo.set_source_app(id, name, icon)? {
            bail!("历史记录已不存在");
        }
        Ok(())
    }

    pub fn bump_to_top(&self, id: i64) -> Result<()> {
        self.repo.bump_to_top(id)?;
        Ok(())
    }

    pub fn quick_paste_item_id(
        &self,
        slot: u8,
        favorite: bool,
        group_id: Option<i64>,
    ) -> Result<Option<i64>> {
        if !(1..=10).contains(&slot) {
            bail!("快速粘贴槽位必须在 1 到 10 之间");
        }
        let index = usize::from(slot - 1);
        Ok(if favorite {
            self.repo.get_favorite_id_by_position(index, group_id)?
        } else {
            self.repo.get_id_by_position(index, group_id)?
        })
    }

    fn capture_inner(&self, text: &str, images_dir: Option<&Path>) -> Result<Option<i64>> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        if text.len() > MAX_TEXT_BYTES {
            bail!("文本超过 1 MiB，未保存");
        }
        let (content_type, text, hash_prefix) =
            if let Some(url) = clipboard::canonical_url_text(text) {
                (ContentType::Url, url, b"url:".as_slice())
            } else {
                (ContentType::Text, text, b"text:".as_slice())
            };
        let hash = clipboard::hash_with_prefix(hash_prefix, text.as_bytes());
        // always_new 跳过哈希触碰与同文合并（两者都是去重形态），直接各存一条。
        if self.dedup_allows_reuse() {
            if let Some(id) = self.repo.touch_by_hash(&hash, None, Some(text))? {
                return Ok(Some(id));
            }
            // 同文合并：默认分组内已有相同纯文本的条目时并入而不新建。
            if let Some(target) = self.find_same_text_item(text)? {
                let input = same_text::MergeInput {
                    content_type,
                    html: None,
                    rtf: None,
                    text,
                    hash,
                };
                return Ok(Some(self.merge_same_text(&target, &input, images_dir)?));
            }
        }
        let id = self.repo.insert(NewClipboardItem {
            content_type,
            text_content: Some(text.to_owned()),
            content_hash: hash.clone(),
            semantic_hash: clipboard::semantic_hash_from_text(text).unwrap_or(hash),
            preview: Some(truncate_preview(text)),
            byte_size: text.len() as i64,
            char_count: Some(text.chars().count() as i64),
            ..Default::default()
        })?;
        self.enforce_history_limit(images_dir)?;
        Ok(Some(id))
    }

    pub fn list(
        &self,
        search: &str,
        limit: i64,
        favorite_only: bool,
    ) -> Result<Vec<ClipboardItem>> {
        self.list_in_group(search, limit, favorite_only, None)
    }

    pub fn list_in_group(
        &self,
        search: &str,
        limit: i64,
        favorite_only: bool,
        group_id: Option<i64>,
    ) -> Result<Vec<ClipboardItem>> {
        self.list_filtered_in_group(search, limit, favorite_only, group_id, ContentCategory::All)
    }

    pub fn list_filtered_in_group(
        &self,
        search: &str,
        limit: i64,
        favorite_only: bool,
        group_id: Option<i64>,
        category: ContentCategory,
    ) -> Result<Vec<ClipboardItem>> {
        self.list_page(
            HistoryScope {
                search,
                favorite_only,
                category,
                group_id,
                source_app: None,
            },
            limit,
            0,
        )
    }

    /// Start of the timeline page containing `id`, or the first page if it left the group.
    pub fn timeline_page_offset(&self, id: i64, group_id: Option<i64>) -> Result<i64> {
        let index = self.repo.timeline_index(id, group_id)?.unwrap_or(0);
        let page = HISTORY_PAGE_ROWS as i64;
        Ok(index - index % page)
    }

    /// Paged variant: `offset` applies only when `limit` is positive.
    pub fn list_page(
        &self,
        scope: HistoryScope<'_>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ClipboardItem>> {
        // `limit <= 0` is the whole filtered result. A positive limit stays
        // inside the old page bounds so existing callers keep a bounded query.
        let limit = if limit <= 0 {
            None
        } else {
            Some(limit.clamp(PAGE_SIZE, HISTORY_LIMIT))
        };
        Ok(self.repo.list(QueryOptions {
            limit,
            offset: limit.map(|_| offset.max(0)),
            omit_text: true,
            ..scope.options()
        })?)
    }

    pub fn count(&self, search: &str, favorite_only: bool) -> Result<i64> {
        self.count_in_group(search, favorite_only, None)
    }

    pub fn count_in_group(
        &self,
        search: &str,
        favorite_only: bool,
        group_id: Option<i64>,
    ) -> Result<i64> {
        self.count_filtered(HistoryScope {
            search,
            favorite_only,
            group_id,
            ..Default::default()
        })
    }

    pub fn count_filtered(&self, scope: HistoryScope<'_>) -> Result<i64> {
        Ok(self.repo.count(scope.options())?)
    }

    /// Enumerate alternatives on demand, independently of the selected application.
    pub fn sources(&self, mut scope: HistoryScope<'_>) -> Result<Vec<HistorySource>> {
        scope.source_app = None;
        Ok(self.repo.sources(scope.options())?)
    }

    /// Daily counts of retained history items across all groups from a local date onward.
    pub fn daily_counts(&self, start_date: &str) -> Result<Vec<(String, i64)>> {
        Ok(self.repo.daily_counts(start_date)?)
    }

    pub fn text(&self, id: i64) -> Result<String> {
        self.repo
            .get_by_id(id)?
            .and_then(|item| item.text_content)
            .ok_or_else(|| anyhow::anyhow!("记录已不存在"))
    }

    pub fn item(&self, id: i64) -> Result<ClipboardItem> {
        self.repo
            .get_by_id(id)?
            .ok_or_else(|| anyhow::anyhow!("记录已不存在"))
    }

    /// Clear stored preferences only; history rows and media stay.
    pub fn reset_application_settings(&self) -> Result<()> {
        Preferences::new(&self.db).reset_application_settings()
    }

    pub fn optimize_storage(&self) -> Result<()> {
        self.db.optimize().context("更新数据库统计失败")?;
        self.db.vacuum().context("回收数据库空闲空间失败")?;
        Ok(())
    }

    /// 删除单条记录并回收其无引用 blob。带图片/文件载荷时请用 [`Self::delete_with_media`]。
    pub fn delete(&self, id: i64) -> Result<()> {
        let Some(item) = self.repo.get_by_id(id)? else {
            return Ok(());
        };
        let connection = self.db.write_connection();
        let mut connection = connection.lock();
        let tx = connection.transaction()?;
        let blobs = crate::native_format::detach_rows_in_transaction(&tx, &[id])?;
        crate::native_format::delete_aliases_in_transaction(&tx, &[item.content_hash])?;
        tx.execute("DELETE FROM clipboard_items WHERE id = ?1", [id])?;
        tx.commit()?;
        drop(connection);
        let _ = self.cleanup_blobs(blobs);
        Ok(())
    }

    /// 启动清扫：pending 临时文件 + 库中已无引用的正式 blob。
    pub fn sweep_blob_store(&self) -> Result<()> {
        let root = self.blob_root()?;
        crate::blob_store::BlobStore::new(root.clone()).sweep_pending()?;
        let used = self.referenced_blob_hashes()?;
        crate::blob_store::BlobStore::new(root).collect_garbage(&used)?;
        Ok(())
    }

    pub fn toggle_favorite(&self, id: i64) -> Result<bool> {
        Ok(self.repo.toggle_favorite(id)?)
    }

    /// 设置收藏状态；仅当状态发生变化时返回 `true`。
    pub fn set_favorite(&self, id: i64, favorite: bool) -> Result<bool> {
        Ok(self.repo.set_favorite(id, favorite)?)
    }

    /// 仅切换当前列表的置顶状态；记录已移出收藏时拒绝收藏列表的操作。
    pub fn toggle_pin(&self, id: i64, favorite_only: bool) -> Result<bool> {
        Ok(self.repo.toggle_pin(id, favorite_only)?)
    }

    /// 保存条目备注；空串清空备注。
    pub fn set_note(&self, id: i64, note: &str) -> Result<()> {
        let trimmed = note.trim();
        if trimmed.chars().count() > MAX_NOTE_CHARS {
            bail!("备注不能超过 {MAX_NOTE_CHARS} 个字符");
        }
        let note = (!trimmed.is_empty()).then_some(trimmed);
        if !self.repo.set_note(id, note)? {
            bail!("记录已不存在");
        }
        Ok(())
    }

    /// 当前去重策略是否允许复用既有条目（false = always_new，各存一条）。
    /// 读取失败按默认策略处理（复用），与首次运行的种子值一致。
    fn dedup_allows_reuse(&self) -> bool {
        Preferences::new(&self.db)
            .dedup_strategy()
            .map(|strategy| strategy == DedupStrategy::MoveToTop)
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests;
