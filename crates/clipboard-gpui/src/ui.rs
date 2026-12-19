mod category_tabs;
mod confirmation;
mod content;
mod content_editor;
mod copy_flash;
mod data_import;
mod desktop_notice;
mod desktop_popup;
mod diagnostics_events;
mod drag;
mod drag_visual;
mod editor_actions;
mod editor_document;
mod editor_window;
mod events;
mod external_drag;
mod favorite_drop;
use favorite_drop::FavoriteDropZone;
mod card_note;
mod file_cards;
mod group_select;
mod groups;
mod history_card;
mod history_events;
mod history_geometry;
mod history_list;
mod history_scroll_top;
mod history_translation;
mod hover_content;
mod hover_curve;
mod hover_information;
mod hover_lifecycle;
mod hover_popup;
mod hover_surface;
mod hover_window;
mod smooth_scroll;
use hover_window::HoverPreviewWindowView;
mod image_assets;
mod key_intercept;
mod legacy_migration;
mod list_surface;
mod menu_host;
mod menu_rows;
mod menu_window;
mod native_health;
mod navigation;
mod onboarding;
mod paste_actions;
mod paste_coordinator;
mod paste_delivery;
mod paste_policy;
mod paste_requests;
mod preference_events;
mod presentation;
mod row_actions;
mod row_menu;
mod search_input;
mod selection;
mod sequence;
mod settings_about;
mod settings_app_filter;
mod settings_audio;
mod settings_capture_formats;
mod settings_common;
mod settings_data;
mod settings_display;
mod settings_fields;
mod settings_fonts;
mod settings_general;
mod settings_hover;
mod settings_kit;
mod settings_layout;
mod settings_notifications;
mod settings_positioning;
mod settings_quick_paste;
mod settings_retention;
mod settings_shortcuts;
mod settings_storage;
mod settings_todos;
mod settings_translation;
mod settings_webdav;
mod settings_window;
mod settings_window_effect;
mod shortcut_events;
mod shortcut_labels;
mod shortcut_registration;
mod shortcuts;
mod source_filter;
mod startup;
pub mod startup_import;
mod storage;
mod theme_color;
mod thumbnail_cache;
mod todo_asset_images;
mod todo_card;
mod todo_checklist;
mod todo_desk;
mod todo_drag;
mod todo_editor;
mod todo_layout;
mod todo_motion;
mod todo_notice;
mod todos;
mod translation_events;
mod translation_window;
mod update_events;
mod view_init;
mod webdav_events;
#[cfg(windows)]
mod win_v;
mod window_lifecycle;
mod window_render;
mod window_show;

pub use startup::run;

use desktop_notice::Notice;
use file_cards::{FileCardInfo, image_file_dimensions, image_file_record, single_file_image_path};
use navigation::{history_top_row, show_history_scroll_to_top};
use presentation::{
    SettingsDangerDialog, apply_theme, dialog_copy, dialog_footer, dialog_shell, dialog_title,
    format_bytes, localize_service_message, open_reset_application_dialog,
    open_settings_danger_dialog, tr, window_shell,
};
use shortcut_labels::{
    hotkey_label, paste_registration_summary, shortcut_binding_display, shortcut_from_keystroke,
    shortcut_kbd,
};
use update_events::UpdateCheck;
use window_lifecycle::update_clipboard_window;

use crate::links_core::ProjectLink;
use crate::native::{
    acrylic, input, links, paste, position,
    sound::{self, Sound},
    window as native_window,
};
use crate::tray::{self, TrayCommand};
use crate::visual::{self, PAGE_PADDING};
use crate::window_effect;
use crate::{
    options::Options,
    state::{
        HistoryReload, HistoryState, PreviewState, drag_edge_target_index, format_card_time,
        next_drag_scroll_index, source_app_parts, source_app_visible_name, toggle_batch_mark,
    },
};
use clipboard_core::{
    ContentCategory, FilePreviewEntry, PreviewContent, TextTransform, Todo, TodoStatus,
    backup::BackupReport,
    database::{ClipboardItem as DbClipboardItem, Group},
    preferences::{
        AppFilterMode, AppFilterPreference, AudioPreference, CaptureFormatPreference, CardDensity,
        CornerRadiusPreference, DedupStrategy, DisplayPreference, FontPreference, HotkeyPreference,
        HoverPreviewDetails, HoverPreviewPosition, HoverPreviewPreference, LanguagePreference,
        MAX_HOVER_DELAY_MS, MAX_HOVER_ZOOM_STEP, MAX_WINDOW_EFFECT_OPACITY, MIN_HOVER_DELAY_MS,
        MIN_HOVER_ZOOM_STEP, MIN_WINDOW_EFFECT_OPACITY, MonitorTypesPreference, PasteDeliveryMode,
        PasteKeyPreference, PasteShortcutConfig, SoundTiming, SourceAppDisplay, ThemeColor,
        ThemePreference, TimeFormat, TodoDensity, TodoPreference, WindowEffect,
        WindowEffectPreference, WindowPositionPreference, WindowSizePreference,
    },
};
use clipboard_platform::hotkey::{
    Hotkey, PasteHotkeyEvent, PasteHotkeys, PasteRegistrationWarning, SequenceAdvanceEvent,
    normalize_paste_shortcut, validate_paste_shortcuts,
};
#[cfg(not(target_os = "macos"))]
use clipboard_platform::key_intercept::KeyInterceptor;
use clipboard_platform::outside_click::OutsideClickMonitor;
use clipboard_platform::source_app::RunningApp;
use clipboard_platform::{
    Command, CopyFormat, CopyMode, CopyPurpose, DataSizeInfo, Event, FailureKind,
    LegacyMigrationStatus, ReleaseInfo, ResetApplicationScope, Service, UpdateStatus,
};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        button::*,
        input::{
            EditorState, Input, InputEvent, InputState, NumberInputEvent, Rope, StepAction,
            Textarea, TextareaState,
        },
        *,
    },
    *,
};
use group_select::GroupChoice;
use indexmap::IndexSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};
use tray_icon::TrayIcon;

gpui_kit::actions!(
    history,
    [
        Next,
        Previous,
        PreviousCategory,
        NextCategory,
        PreviousGroup,
        NextGroup,
        First,
        Last,
        PageUp,
        PageDown,
        ActivateSelected,
        PastePlainTextSelected,
        PasteSelected,
        DeleteSelected,
        NextTodo,
        PreviousTodo,
        EditSelectedTodo,
        RemoveSelectedTodo,
        FocusSearch,
        FocusFirstHistoryItem,
        DismissOrHide
    ]
);

#[cfg(any(windows, target_os = "linux"))]
gpui_kit::actions!(history, [ActivateSearchInput]);

struct StartupMode {
    monitoring: bool,
    hidden: bool,
    show_onboarding: bool,
    diagnostics: Option<std::sync::Arc<crate::diagnostics::Diagnostics>>,
}

#[derive(Clone)]
struct HistoryDrag {
    id: i64,
    /// Zero for the normal reorder/favorite gesture; otherwise export selected rows only.
    batch_count: usize,
    files_only: Cell<bool>,
    #[cfg(target_os = "linux")]
    wayland_files: std::cell::OnceCell<Rc<clipboard_platform::drag_types::WaylandFiles>>,
    pinned: bool,
    favorite_only: bool,
    group_id: Option<i64>,
    generation: u64,
    card: drag_visual::HistoryCardSnapshot,
    size: Rc<Cell<gpui_kit::Size<Pixels>>>,
    favorite_drop: Rc<FavoriteDropZone>,
    native_preview: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DropTarget {
    id: i64,
    after: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DragPlacement {
    source: usize,
    insertion: usize,
}

#[derive(Default)]
struct DragMotionState {
    request: Option<(i64, DropTarget)>,
    hovered: Option<i64>,
    started: Option<std::time::Instant>,
    from_offsets: HashMap<usize, f32>,
    from_offset_bounds: [(usize, f32); 2],
    to: Option<DragPlacement>,
    progress: Rc<visual::DragProgress>,
}

enum HistoryMenuAction {
    Paste,
    PastePlainText,
    /// 富文本条目按单一格式复制/粘贴。
    PasteAsFormat(CopyFormat),
    /// 文本转换后的复制/粘贴。
    PasteTransformed(TextTransform),
    Copy,
    CopyPath,
    CopyAsFile,
    Edit,
    Translate,
    EditNote,
    Reveal,
    SaveAs(String),
    ToggleFavorite,
    TogglePin {
        favorite_only: bool,
    },
    MoveToGroup,
    /// 进入多选并勾选本条（非整表全选）。
    Select,
    /// 清空搜索与分类筛选，回到完整列表并定位到该条目。
    Locate,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryConfirmation {
    /// Remove a named group (items move to default).
    Group(i64),
    /// Delete the current multi-selection.
    Selection,
    /// Single history row; id must still be in the loaded list.
    Item(i64),
}

struct ClipboardView {
    service: Service,
    webdav: webdav_events::WebDavState,
    translation: translation_events::TranslationUi,
    main_window: AnyWindowHandle,
    _tray: Option<TrayIcon>,
    tray_sender: async_channel::Sender<TrayCommand>,
    tray_enabled: Rc<Cell<bool>>,
    _tray_events: Task<()>,
    hotkey: Option<Hotkey>,
    #[cfg(windows)]
    win_v_replacement: bool,
    #[cfg(windows)]
    win_v_change: Option<Task<()>>,
    hotkey_sender: async_channel::Sender<(isize, u32)>,
    _hotkey_events: Task<()>,
    paste_hotkeys: Option<PasteHotkeys>,
    paste_hotkey_sender: async_channel::Sender<PasteHotkeyEvent>,
    _paste_hotkey_events: Task<()>,
    sequence_hotkey_sender: async_channel::Sender<SequenceAdvanceEvent>,
    _sequence_hotkey_events: Task<()>,
    _outside_click_monitor: Option<OutsideClickMonitor>,
    _outside_click_events: Task<()>,
    #[cfg(not(target_os = "macos"))]
    key_interceptor: Option<KeyInterceptor>,
    #[cfg(not(target_os = "macos"))]
    _key_intercept_events: Task<()>,
    exiting: Rc<Cell<bool>>,
    history: HistoryState,
    source_picker: source_filter::SourcePicker,
    file_card_info: HashMap<i64, FileCardInfo>,
    file_card_checked: HashMap<i64, String>,
    groups: Vec<Group>,
    search: Entity<InputState>,
    todos_open: bool,
    selected_todo: Option<i64>,
    todos: Vec<Todo>,
    todos_pending: bool,
    todo_revision: u64,
    memo_preview: Option<i64>,
    todo_draft: Option<todo_editor::TodoDraft>,
    todo_details_dirty: bool,
    todo_edit_saving: bool,
    todo_layout: Rc<RefCell<todo_layout::TodoListLayout>>,
    list_surface: Entity<list_surface::ListSurface>,
    list_chrome: Entity<list_surface::ListChrome>,
    todo_move_offsets: HashMap<i64, f32>,
    todo_motion_revision: u64,
    todo_motion_task: Option<Task<()>>,
    todo_scroll: VirtualListScrollHandle,
    todo_reorder_pending: bool,
    todo_drop_target: Option<DropTarget>,
    todo_desk: todo_desk::TodoDesk,
    group_name_input: Entity<InputState>,
    group_editor_open: bool,
    group_rename_id: Option<i64>,
    /// 编辑弹窗内嵌的删除确认态：true 时弹窗内容切为确认删除。
    group_editor_confirming_delete: bool,
    group_save_pending: bool,
    group_edit_error: Option<String>,
    group_reorder_pending: bool,
    group_delete_pending: bool,
    clear_all_error: Option<String>,
    clear_all_pending: bool,
    batch_mode: bool,
    selected_ids: IndexSet<i64>,
    selection_anchor: Option<i64>,
    batch_pending: bool,
    confirmation: Option<HistoryConfirmation>,
    confirmation_error: Option<String>,
    group_move_id: Option<i64>,
    group_move_pending: bool,
    /// 「定位到时间线」等待重新加载的条目；列表返回后滚动到它。
    locate_id: Option<i64>,
    /// 已定位的条目：卡片保持标记，搜索框文字保留但暂不参与筛选。
    located: Option<i64>,
    /// 定位时筛选结果里的全部条目，供「上一个/下一个」在时间线中跳转。
    located_matches: HashSet<i64>,
    editor: PreviewState,
    /// 正文编辑的独立窗口。备注仍用主窗口对话框。
    editor_window: Option<AnyWindowHandle>,
    editor_main_level: Option<native_window::MainWindowLevel>,
    editor_input: Option<Entity<editor_document::EditorDocument>>,
    editor_discard_open: bool,
    note_input: Entity<InputState>,
    note_original: Option<Rope>,
    note_save_pending: Option<Rope>,
    editor_source_hash: Option<String>,
    editor_save_pending: Option<Rope>,
    editor_error: Option<String>,
    /// 可见区及预取区的图片路径，另保留拖动和悬停预览使用的资源。
    rendered_images: HashSet<PathBuf>,
    image_visible_range: std::ops::Range<usize>,
    image_sync_pending: bool,
    image_release_task: Option<Task<()>>,
    window_show_task: Option<Task<()>>,
    #[cfg(windows)]
    initial_window_bounds: Option<Bounds<Pixels>>,
    thumbnails: thumbnail_cache::ThumbnailCache,
    thumbnail_scale: f32,
    pending_pages: std::collections::HashSet<usize>,
    paging_generation: u64,
    _thumbnail_maintenance: Task<()>,
    hover_preview: PreviewState,
    hover_popup: Option<AnyWindowHandle>,
    hover_popup_opening: Option<(i64, u64)>,
    hover_source_active: bool,
    hover_task: Option<Task<()>>,
    hover_preference: PendingPref<HoverPreviewPreference>,
    save_as_pending: Option<i64>,
    list_focus: FocusHandle,
    /// Set when direction keys move the history row. Pointer activation clears it.
    keyboard_row_actions: bool,
    scroll: VirtualListScrollHandle,
    list_smooth_scroll: smooth_scroll::SmoothScroll,
    scroll_to_top_task: Option<Task<()>>,
    scroll_to_top_generation: Option<u64>,
    scroll_top_position: history_scroll_top::ScrollTopPosition,
    // A new query can be pending while the previous snapshot is still drawable.
    history_search: SharedString,
    row_search: SharedString,
    history_layout: history_geometry::HistoryLayout,
    row_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    row_offsets: Vec<Pixels>,
    monitoring: bool,
    onboarding_step: onboarding::OnboardingStep,
    onboarding_revision: usize,
    onboarding_pending: bool,
    onboarding_mode: Option<onboarding::OnboardingMode>,
    onboarding_hotkey_used: bool,
    onboarding_error: Option<String>,
    onboarding_shortcut: Option<Entity<onboarding::shortcut::OnboardingShortcut>>,
    onboarding_practice: Option<Entity<onboarding::practice::OnboardingPractice>>,
    onboarding_favorites: Option<Entity<onboarding::favorites::OnboardingFavorites>>,
    legacy_migration: Option<LegacyMigrationStatus>,
    legacy_migration_pending: bool,
    legacy_migration_error: Option<String>,
    settings_window: Option<AnyWindowHandle>,
    pending_history_menu: Option<menu_window::PendingMenu>,
    history_menu_window: Option<WindowHandle<menu_window::HistoryMenuWindow>>,
    settings_window_opening: bool,
    theme: ThemePreference,
    theme_pending: bool,
    theme_color: ThemeColor,
    theme_color_pending: bool,
    corner_radius: PendingPref<CornerRadiusPreference>,
    card_corner: PendingPref<clipboard_core::preferences::CardCornerPreference>,
    fonts: PendingPref<clipboard_core::preferences::FontPreference>,
    window_effect: PendingPref<WindowEffectPreference>,
    language: LanguagePreference,
    language_pending: bool,
    global_shortcuts: PendingPref<bool>,
    shortcuts: shortcut_registration::ShortcutConfig,
    shortcut_change: Option<shortcut_registration::ShortcutChange>,
    paste_shortcut_status: Option<(String, bool)>,
    autostart: PendingPref<bool>,
    data_size: Option<DataSizeInfo>,
    daily_counts: Option<Vec<(String, i64)>>,
    data_size_pending: bool,
    database_maintenance_pending: bool,
    export_pending: bool,
    reset_settings_pending: bool,
    reset_settings_error: Option<String>,
    data_import_phase: Option<data_import::ImportPhase>,
    data_import_result: Option<data_import::ImportOutcome>,
    window_position: PendingPref<WindowPositionPreference>,
    persist_window_size: bool,
    persist_window_size_pending: bool,
    /// Skip saving size after an automatic work-area fit on show.
    suppress_window_size_persist: bool,
    auto_reset_state: PendingPref<bool>,
    drag_auto_hide: PendingPref<bool>,
    search_auto_focus: PendingPref<bool>,
    search_auto_clear: PendingPref<bool>,
    panel_keyboard_capture: PendingPref<bool>,
    paste_close_window: PendingPref<bool>,
    paste_key: PendingPref<PasteKeyPreference>,
    paste_delivery_mode: PendingPref<PasteDeliveryMode>,
    paste_move_to_top: PendingPref<bool>,
    dedup_strategy: PendingPref<DedupStrategy>,
    restore_clipboard: PendingPref<bool>,
    display: PendingPref<DisplayPreference>,
    todo_preference: PendingPref<TodoPreference>,
    audio: PendingPref<AudioPreference>,
    notifications: PendingPref<clipboard_core::preferences::NotificationPreference>,
    notification_error: Option<String>,
    retention: PendingPref<clipboard_core::retention::RetentionPolicy>,
    retention_saved: bool,
    diagnostics_enabled: PendingPref<bool>,
    diagnostics: Option<std::sync::Arc<crate::diagnostics::Diagnostics>>,
    run_as_admin: PendingPref<bool>,
    auto_check_update: PendingPref<bool>,
    #[cfg(windows)]
    is_admin: bool,
    update_check: UpdateCheck,
    monitor_types: PendingPref<MonitorTypesPreference>,
    capture_formats: PendingPref<CaptureFormatPreference>,
    app_filter: PendingPref<AppFilterPreference>,
    running_apps: Vec<RunningApp>,
    running_apps_pending: bool,
    last_window_size: Option<WindowSizePreference>,
    paste_state: paste_coordinator::PasteCoordinator,
    paste_delivery_task: Option<Task<()>>,
    /// 多选切换快捷键；空串停用。
    batch_hotkey: PendingPref<String>,
    reorder_pending: bool,
    drop_target: Option<DropTarget>,
    drag_motion: DragMotionState,
    reorder_before: HashMap<i64, f32>,
    reorder_offsets: HashMap<i64, f32>,
    feedback_revision: usize,
    copy_flash: Option<copy_flash::CopyFlash>,
    copy_flash_token: u64,
    copy_flash_task: Option<Task<()>>,
    card_drag_direction: i8,
    external_drag: Option<external_drag::CardDragSession>,
    drag_preview_window: Option<WindowHandle<external_drag::DragPreview>>,
    drag_snapshots: history_events::DeferredSnapshots,
    drag_deleted_ids: HashSet<i64>,
    drag_viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
    favorite_drop: Rc<FavoriteDropZone>,
    history_drag_uses_gpui: bool,
    drag_release_pending: bool,
    drag_token: u64,
    paused: bool,
    pause_pending: bool,
    message: String,
    is_error: bool,
    /// The history query for this generation produced neither a snapshot nor a failure.
    history_reply_missed: bool,
    feedback_pending: bool,
    _subscriptions: Vec<Subscription>,
    _events: Task<()>,
    history_load_task: Option<Task<()>>,
    feedback_task: Option<Task<()>>,
    card_drag_scroll_task: Option<Task<()>>,
    window_size_task: Option<Task<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsPage {
    General,
    Shortcuts,
    Translation,
    Notifications,
    Appearance,
    List,
    Capture,
    Storage,
    Sync,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShortcutTarget {
    Main,
    Paste(bool, u8),
    /// 序列粘贴推进键（决策 0004）。
    Sequence,
    /// 多选切换快捷键。
    BatchMode,
    /// 划词翻译快捷键；只写入翻译设置草稿，随「保存翻译设置」提交。
    Translation,
}

struct SettingsWindowView {
    owner: WeakEntity<ClipboardView>,
    _owner_subscription: Subscription,
    _owner_release_subscription: Subscription,
    language: LanguagePreference,
    navigation: Entity<gpui_kit::component::setting::SettingsState>,
    _navigation_subscription: Subscription,
    webdav: settings_webdav::WebDavForm,
    translation: settings_translation::TranslationForm,
    shortcut_input: Option<Entity<InputState>>,
    shortcut_editing: Option<ShortcutTarget>,
    shortcut_edit_focus: Option<FocusHandle>,
    shortcut_capture_focus: FocusHandle,
    shortcut_recording: bool,
    shortcut_capture_error: Option<String>,
    app_filter_input: Entity<InputState>,
    _app_filter_input_subscription: Subscription,
    retention_days_input: Entity<InputState>,
    retention_count_input: Entity<InputState>,
    retention_error: Option<String>,
    preview_lines: settings_window::NumberSlider,
    window_opacity: settings_window::opacity::OpacitySlider,
    ui_font_size: settings_window::BoundedNumberInput,
    card_font_size: settings_window::BoundedNumberInput,
    preview_font_size: settings_window::BoundedNumberInput,
    ui_font_select: Entity<settings_fonts::FontSelectState>,
    card_font_select: Entity<settings_fonts::FontSelectState>,
    preview_font_select: Entity<settings_fonts::FontSelectState>,
    _font_select_subscriptions: (Subscription, Subscription, Subscription),
    hover_delay: settings_window::NumberSlider,
    hover_zoom: settings_window::NumberSlider,
    accent: theme_color::AccentPicker,
    hover_choices: settings_hover::HoverChoices,
    shortcut_tables: settings_shortcuts::ShortcutTables,
    filter_controls: settings_app_filter::FilterControls,
    app_filter_error: bool,
    capture_format_input: Entity<InputState>,
    _capture_format_input_subscription: Subscription,
    capture_format_error: Option<settings_capture_formats::CaptureFormatInputError>,
    link_error: Option<String>,
}

/// 单值偏好及其在途保存标记：`value` 是当前生效值，`pending` 表示保存已发出但尚未确认。
#[derive(Debug, Clone, Copy)]
struct PendingPref<T> {
    value: T,
    pending: bool,
}

/// 主窗口上可被 Esc 逐层关闭的覆盖层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overlay {
    Editor,
    Confirmation(HistoryConfirmation),
    GroupMove,
    GroupEditor,
    BatchMode,
}
