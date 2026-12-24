use super::super::{DataSizeInfo, LegacyInstallation, TranslationEvent};
use super::command::FailureKind;
use super::types::{CopyPurpose, ResetApplicationScope};
use crate::source_app;
use crate::update::{DownloadEvent, DownloadTask, UpdateStatus};
use crate::webdav::{WebDavAction, WebDavConfig, WebDavReport};
use anyhow::Result;
use clipboard_core::{
    DeletionOutcome, PreviewContent, Todo, TodoDeskNote, TodoReminder,
    backup::BackupReport,
    database::{ClipboardItem, Group},
    legacy_migration::LegacyMigrationReport,
    preferences::{
        AppFilterPreference, AudioPreference, CaptureFormatPreference, CardCornerPreference,
        CornerRadiusPreference, DedupStrategy, DisplayPreference, FontPreference, HotkeyPreference,
        HoverPreviewPreference, LanguagePreference, MonitorTypesPreference, NotificationPreference,
        PasteDeliveryMode, PasteKeyPreference, PasteShortcutConfig, ThemeColor, ThemePreference,
        TodoPreference, WindowEffectPreference, WindowPositionPreference, WindowSizePreference,
    },
    retention::RetentionPolicy,
};
use std::{path::PathBuf, sync::Arc};
pub enum Event {
    ExternalDragPrepared {
        token: u64,
        result: Result<crate::external_drag::PreparedExternalDrag, String>,
    },
    ShowWindow,
    Groups(Vec<Group>),
    GroupCreated(Result<Group, String>),
    GroupReordered {
        from: i64,
        result: Result<(), String>,
    },
    GroupRenamed(Result<Group, String>),
    GroupDeleted(Result<usize, String>),
    ItemMoved {
        id: i64,
        result: Result<(), String>,
    },
    Snapshot {
        items: Vec<ClipboardItem>,
        total: i64,
        offset: i64,
        structural: bool,
        all_page: Option<(Vec<ClipboardItem>, i64)>,
        generation: u64,
    },
    HistorySources {
        generation: u64,
        result: Result<Vec<clipboard_core::HistorySource>, String>,
    },
    Status(String),
    ClipboardCaptured,
    Copied {
        id: i64,
        purpose: CopyPurpose,
        clipboard_sequence: u32,
        warning: Option<String>,
    },
    Merged {
        purpose: CopyPurpose,
        clipboard_sequence: u32,
        item_count: usize,
    },
    Reordered {
        from: i64,
        generation: u64,
        result: Result<(), String>,
    },
    Preview {
        id: i64,
        generation: u64,
        result: Result<PreviewContent, String>,
    },
    HoverPreview {
        id: i64,
        generation: u64,
        result: Result<PreviewContent, String>,
    },
    Detail {
        id: i64,
        generation: u64,
        result: Result<Option<Box<clipboard_core::HistoryDetail>>, String>,
    },
    TextEdited {
        id: i64,
        generation: u64,
        result: Result<Option<String>, String>,
    },
    SavedAs {
        id: i64,
        result: Result<PathBuf, String>,
    },
    ItemDeleted {
        id: i64,
        outcome: DeletionOutcome,
    },
    HistoryCleared(Result<DeletionOutcome, String>),
    AllHistoryCleared(Result<DeletionOutcome, String>),
    BatchDeleted(Result<DeletionOutcome, String>),
    Paused(bool),
    ThemeSaved(Result<ThemePreference, String>),
    ThemeColorSaved(Result<ThemeColor, String>),
    CornerRadiusSaved(Result<CornerRadiusPreference, String>),
    CardCornerSaved(Result<CardCornerPreference, String>),
    FontsSaved(Result<FontPreference, String>),
    DiagnosticsEnabledSaved(Result<bool, String>),
    RunAsAdminSaved(Result<bool, String>),
    AutoCheckUpdateSaved(Result<bool, String>),
    UpdateChecked(Result<UpdateStatus, String>),
    UpdateDownload(Arc<DownloadTask>, DownloadEvent),
    UpdateInstallStarted(Result<(), String>),
    LanguageSaved(Result<LanguagePreference, String>),
    GlobalShortcutsEnabledSaved(Result<bool, String>),
    HotkeySaved(Result<HotkeyPreference, String>),
    PanelKeyboardCaptureSaved(Result<bool, String>),
    WindowSizeSaved(Result<WindowSizePreference, String>),
    PersistWindowSizeSaved(Result<bool, String>),
    AutoResetStateSaved(Result<bool, String>),
    DragAutoHideSaved(Result<bool, String>),
    SearchAutoFocusSaved(Result<bool, String>),
    SearchAutoClearSaved(Result<bool, String>),
    PasteCloseWindowSaved(Result<bool, String>),
    PasteKeySaved(Result<PasteKeyPreference, String>),
    PasteDeliveryModeSaved(Result<PasteDeliveryMode, String>),
    PasteMoveToTopSaved(Result<bool, String>),
    QuickPasteEnabledSaved(Result<bool, String>),
    PasteShortcutsSaved(Result<Box<PasteShortcutConfig>, String>),
    QuickPasteResolved {
        request_id: u64,
        result: Result<i64, String>,
    },
    WindowPositionSaved(Result<WindowPositionPreference, String>),
    HoverPreviewSaved(Result<HoverPreviewPreference, String>),
    DisplaySaved(Result<DisplayPreference, String>),
    AudioSaved(Result<AudioPreference, String>),
    NotificationsSaved(Result<NotificationPreference, String>),
    TodoPreferenceSaved(Result<TodoPreference, String>),
    RetentionSaved(Result<(RetentionPolicy, DeletionOutcome), String>),
    MonitorTypesSaved(Result<MonitorTypesPreference, String>),
    CaptureFormatsSaved(Result<CaptureFormatPreference, String>),
    AppFilterSaved(Result<Box<AppFilterPreference>, String>),
    WindowEffectSaved(Result<WindowEffectPreference, String>),
    DedupStrategySaved(Result<DedupStrategy, String>),
    RestoreClipboardSaved(Result<bool, String>),
    SequenceHotkeySaved(Result<String, String>),
    BatchHotkeySaved(Result<String, String>),
    NoteSaved(Result<i64, String>),
    /// 恢复完成；Ok(false) 包括无匹配快照、已取消或剪贴板已改变。
    ClipboardRestored(Result<bool, String>),
    RunningApps(Vec<source_app::RunningApp>),
    Todos(Vec<Todo>),
    /// 按待办 ID 排序的便签位置。`placed` 标记刚保存的显式摆放。
    TodoDeskNotes {
        notes: Vec<TodoDeskNote>,
        placed: Option<i64>,
    },
    /// 已写入的待办 ID；列表刷新另发 `Todos`。
    TodoSaved(i64),
    TodoDayChanged,
    TodoReminders(Vec<TodoReminder>),
    OnboardingCompleted(Result<(), String>),
    LegacyMigrationCompleted(Result<LegacyMigrationReport, String>),
    AutostartSaved(Result<bool, String>),
    DataSize(Result<DataSizeInfo, String>),
    DailyCounts(Result<Vec<(String, i64)>, String>),
    DatabaseOptimized(DataSizeInfo, Result<Option<LegacyInstallation>, String>),
    LegacyInstallationCleaned,
    ApplicationSettingsReset(Result<ResetApplicationScope, String>),
    BackupExported(Result<BackupReport, String>),
    WebDavConfigured(Result<Box<WebDavConfig>, String>),
    WebDavRejected {
        action: WebDavAction,
        automatic: bool,
        message: String,
    },
    WebDavStarted {
        action: WebDavAction,
        automatic: bool,
    },
    WebDavFinished {
        action: WebDavAction,
        automatic: bool,
        last_sync: Option<String>,
        result: Result<WebDavReport, String>,
    },
    Translation(TranslationEvent),
    BackgroundError(String),
    CommandFailed {
        kind: FailureKind,
        message: String,
    },
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyMigrationStatus {
    pub pending: bool,
    pub staged_bytes: u64,
    pub staged_count: u64,
    pub residual_payloads: u64,
}
