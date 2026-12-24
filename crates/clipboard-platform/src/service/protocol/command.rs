use super::super::{LegacyInstallation, TranslationCommand};
use super::types::{CopyMode, CopyPurpose, ResetApplicationScope};
use crate::source_app;
use crate::update::DownloadTask;
use crate::webdav::{WebDavAction, WebDavConfig};
use clipboard_core::{
    ContentCategory, NativeFormatCapture, TodoStatus,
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
pub enum Command {
    Query {
        search: String,
        favorite_only: bool,
        category: ContentCategory,
        group_id: Option<i64>,
        source_app: Option<String>,
        limit: i64,
        offset: i64,
        generation: u64,
    },
    /// Switch to the group's unfiltered timeline and load the page containing this ID.
    LocateInTimeline {
        id: i64,
        group_id: Option<i64>,
        generation: u64,
    },
    /// 来源列表的请求代次独立于当前历史分页。
    HistorySources {
        search: String,
        favorite_only: bool,
        category: ContentCategory,
        group_id: Option<i64>,
        generation: u64,
    },
    PrepareExternalDrag {
        ids: Vec<i64>,
        files_only: bool,
        token: u64,
    },
    Copy {
        id: i64,
        mode: CopyMode,
        purpose: CopyPurpose,
    },
    /// 对应粘贴输入投递成功后请求恢复；输入投递不代表目标应用已消费内容。
    RestoreStashedClipboard {
        request_id: u64,
        clipboard_sequence: u32,
    },
    /// 取消粘贴时丢弃该请求的快照，不改写剪贴板。
    CancelPaste {
        request_id: u64,
    },
    /// 保存条目备注；空串清空（上限在 core 校验）。
    SetNote {
        id: i64,
        note: String,
    },
    RevealInExplorer(i64),
    SaveAs {
        id: i64,
        destination: PathBuf,
    },
    Merge {
        ids: Vec<i64>,
        purpose: CopyPurpose,
    },
    CreateGroup(String),
    ReorderGroup {
        from: i64,
        to: i64,
        after: bool,
    },
    RenameGroup {
        id: i64,
        name: String,
    },
    DeleteGroup {
        id: i64,
        generation: u64,
    },
    MoveToGroup {
        id: i64,
        source_group_id: Option<i64>,
        target_group_id: Option<i64>,
        generation: u64,
    },
    Preview {
        id: i64,
        generation: u64,
    },
    HoverPreview {
        id: i64,
        generation: u64,
    },
    /// Manual detail has its own generation, independent of hover and editing.
    Detail {
        id: i64,
        generation: u64,
    },
    /// Load the stored plain text for the editing dialog without rendering HTML.
    EditContent {
        id: i64,
        generation: u64,
    },
    EditText {
        id: i64,
        expected_hash: String,
        new_text: String,
        generation: u64,
    },
    Delete(i64),
    DeleteBatch {
        ids: Vec<i64>,
        group_id: Option<i64>,
        generation: u64,
    },
    ClearHistory {
        group_id: Option<i64>,
        generation: u64,
    },
    ClearAllHistory,
    TogglePin {
        id: i64,
        favorite_only: bool,
    },
    ToggleFavorite(i64),
    SetFavorite {
        id: i64,
        favorite: bool,
    },
    Pause(bool),
    SetTheme(ThemePreference),
    SetThemeColor(ThemeColor),
    SetCornerRadius(CornerRadiusPreference),
    SetCardCorner(CardCornerPreference),
    SetFonts(FontPreference),
    SetLanguage(LanguagePreference),
    SetGlobalShortcutsEnabled(bool),
    SetHotkey(HotkeyPreference),
    SetPanelKeyboardCapture(bool),
    SetWindowSize(WindowSizePreference),
    SetPersistWindowSize(bool),
    SetAutoResetState(bool),
    SetDragAutoHide(bool),
    SetSearchAutoFocus(bool),
    SetSearchAutoClear(bool),
    SetPasteCloseWindow(bool),
    SetPasteKey(PasteKeyPreference),
    SetPasteDeliveryMode(PasteDeliveryMode),
    SetPasteMoveToTop(bool),
    SetQuickPasteEnabled(bool),
    SetPasteShortcuts(Box<PasteShortcutConfig>),
    SetWindowPosition(WindowPositionPreference),
    SetHoverPreview(HoverPreviewPreference),
    SetDisplay(DisplayPreference),
    SetAudio(AudioPreference),
    SetNotifications(NotificationPreference),
    SetTodoPreference(TodoPreference),
    SetRetention {
        policy: RetentionPolicy,
        confirmed: bool,
    },
    SetMonitorTypes(MonitorTypesPreference),
    SetCaptureFormats(CaptureFormatPreference),
    SetAppFilter(Box<AppFilterPreference>),
    SetWindowEffect(WindowEffectPreference),
    SetDedupStrategy(DedupStrategy),
    SetRestoreClipboard(bool),
    /// 序列粘贴推进键（决策 0004）；空串停用。校验失败拒绝并回滚。
    SetSequenceHotkey(String),
    /// 多选切换快捷键（窗口内）；空串停用。
    SetBatchHotkey(String),
    ListRunningApps,
    ListTodos,
    AddTodo {
        title: String,
        text: String,
        reminder_at: Option<i64>,
    },
    SetTodoStatus {
        id: i64,
        status: TodoStatus,
    },
    SetTodoPinned {
        id: i64,
        pinned: bool,
    },
    DeleteTodo(i64),
    UpdateTodo {
        id: i64,
        title: String,
        text: String,
        reminder_at: Option<i64>,
    },
    ReorderTodo {
        from: i64,
        to: i64,
        after: bool,
    },
    ListTodoDeskNotes,
    PlaceTodoDeskNote {
        id: i64,
        x: i32,
        y: i32,
    },
    MoveTodoDeskNote {
        id: i64,
        x: i32,
        y: i32,
    },
    RemoveTodoDeskNote(i64),
    CompleteOnboarding,
    CompleteLegacyMigration,
    BumpToTop(i64),
    ResolveQuickPaste {
        request_id: u64,
        slot: u8,
        favorite: bool,
        group_id: Option<i64>,
    },
    SetAutostart(bool),
    QueryDataSize,
    QueryDailyCounts(String),
    OptimizeDatabase,
    CleanLegacyInstallation(LegacyInstallation),
    /// 按勾选范围重置：设置 / 保存位置 / 历史。
    ResetApplication(ResetApplicationScope),
    OpenDataDirectory,
    ExportBackup(PathBuf),
    ConfigureWebDav(Box<WebDavConfig>),
    RunWebDav(WebDavAction),
    Translation(TranslationCommand),
    Reorder {
        from: i64,
        to: i64,
        after: bool,
        favorite_only: bool,
        group_id: Option<i64>,
        generation: u64,
    },
    /// 手动剪贴板注入入口：生产路径不发送，仅供服务测试与
    /// examples/isolated_clipboard_smoke.rs 绕过监视器直接投喂样本。
    Capture(String),
    /// 同 `Capture`：测试/QA 注入口（见上方说明）。
    CaptureRich {
        html: Option<String>,
        rtf: Option<Vec<u8>>,
        text: Option<String>,
    },
    /// 同 `Capture`：测试/QA 注入口（见上方说明）。
    CaptureFiles(Vec<String>),
    /// 同 `Capture`：测试/QA 注入口（见上方说明）。
    CaptureImage {
        png: Vec<u8>,
        width: u32,
        height: u32,
    },
    ObservedCapture {
        sequence: u32,
        content: CapturedClipboard,
        source: Option<source_app::SourceApp>,
        extra: Vec<NativeFormatCapture>,
        /// 实际采集的原生格式名称，与可还原的额外载荷独立。
        formats: Vec<String>,
        /// 真实 watcher 先进 300ms 瞬时确认窗口；测试注入 false 直接入库。
        deferred: bool,
        /// 启动时已有的内容或读取降级的内容仍入库，但不提示复制成功。
        silent: bool,
    },
    /// 会话日志开关；panic.log 不受影响。
    SetDiagnosticsEnabled(bool),
    /// 以管理员身份启动；仅 Windows 生效。
    SetRunAsAdmin(bool),
    SetAutoCheckUpdate(bool),
    /// 检查 GitHub Releases 是否有新版本。
    CheckUpdate,
    /// 下载 `CheckUpdate` 发现的安装包到数据目录。
    DownloadUpdate(Arc<DownloadTask>),
    /// 启动已下载的安装器（仅 Windows）。
    InstallUpdate(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapturedClipboard {
    Text(String),
    Rich {
        html: Option<String>,
        rtf: Option<Vec<u8>>,
        text: Option<String>,
    },
    Files(Vec<String>),
    Image {
        png: Vec<u8>,
        width: u32,
        height: u32,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Query(u64),
    Paste(u64),
    QuickPaste(u64),
    Merge,
    GroupSave,
    GroupDelete,
    GroupMove,
    ClearHistory,
    ClearAllHistory,
    BatchDelete,
    EditText { id: i64, generation: u64 },
    Todo,
    TodoDeskNote,
    SaveAs(i64),
    DataSize,
    DatabaseMaintenance,
    ResetSettings,
    Pause,
    Update,
    Other,
}

impl Command {
    pub(crate) fn failure_kind(&self) -> Option<FailureKind> {
        match self {
            Self::PrepareExternalDrag { .. }
            | Self::Capture(_)
            | Self::CaptureRich { .. }
            | Self::CaptureFiles(_)
            | Self::CaptureImage { .. }
            | Self::ObservedCapture { .. } => None,
            Self::Query { generation, .. } | Self::LocateInTimeline { generation, .. } => {
                Some(FailureKind::Query(*generation))
            }
            Self::Copy {
                purpose: CopyPurpose::Paste { request_id },
                ..
            }
            | Self::Merge {
                purpose: CopyPurpose::Paste { request_id },
                ..
            } => Some(FailureKind::Paste(*request_id)),
            Self::ResolveQuickPaste { request_id, .. } => {
                Some(FailureKind::QuickPaste(*request_id))
            }
            Self::SaveAs { id, .. } => Some(FailureKind::SaveAs(*id)),
            Self::RestoreStashedClipboard { .. } | Self::CancelPaste { .. } => None,
            Self::SetNote { .. } => Some(FailureKind::Other),
            Self::Merge { .. } => Some(FailureKind::Merge),
            Self::CreateGroup(_) | Self::RenameGroup { .. } => Some(FailureKind::GroupSave),
            Self::ReorderGroup { .. } => Some(FailureKind::Other),
            Self::DeleteGroup { .. } => Some(FailureKind::GroupDelete),
            Self::MoveToGroup { .. } => Some(FailureKind::GroupMove),
            Self::ClearHistory { .. } => Some(FailureKind::ClearHistory),
            Self::ClearAllHistory => Some(FailureKind::ClearAllHistory),
            Self::DeleteBatch { .. } => Some(FailureKind::BatchDelete),
            Self::EditText { id, generation, .. } => Some(FailureKind::EditText {
                id: *id,
                generation: *generation,
            }),
            Self::ListTodos
            | Self::AddTodo { .. }
            | Self::SetTodoStatus { .. }
            | Self::SetTodoPinned { .. }
            | Self::DeleteTodo(_)
            | Self::UpdateTodo { .. }
            | Self::ReorderTodo { .. } => Some(FailureKind::Todo),
            Self::ListTodoDeskNotes
            | Self::PlaceTodoDeskNote { .. }
            | Self::MoveTodoDeskNote { .. }
            | Self::RemoveTodoDeskNote(_) => Some(FailureKind::TodoDeskNote),
            Self::Pause(_) => Some(FailureKind::Pause),
            Self::QueryDataSize => Some(FailureKind::DataSize),
            Self::QueryDailyCounts(_) => Some(FailureKind::Other),
            Self::OptimizeDatabase | Self::CleanLegacyInstallation(_) => {
                Some(FailureKind::DatabaseMaintenance)
            }
            Self::ResetApplication(_) => Some(FailureKind::ResetSettings),
            Self::CheckUpdate | Self::DownloadUpdate(_) | Self::InstallUpdate(_) => {
                Some(FailureKind::Update)
            }
            // 其余命令（各种复制、设置项、预览、删除等）失败时统一归为 Other。
            _ => Some(FailureKind::Other),
        }
    }
}
