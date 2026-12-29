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
mod history_masonry;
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
mod settings_controller;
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
mod update_window;
mod view_init;
mod view_state;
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
use settings_controller::SettingsController;
use shortcut_labels::{
    hotkey_label, hover_zoom_modifier, paste_registration_summary, shortcut_binding_display,
    shortcut_from_keystroke, shortcut_kbd,
};
use update_events::{UpdateCheck, UpdateController};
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
    PasteOriginal,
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

use view_state::*;
