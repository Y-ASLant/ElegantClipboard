use super::CardDensity;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryLayoutMode {
    #[default]
    List,
    Masonry,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeFormat {
    #[default]
    Absolute,
    Relative,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceAppDisplay {
    #[default]
    Both,
    Name,
    Icon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinMarkerStyle {
    #[default]
    Swallowtail,
    FoldedCorner,
    SideBars,
}

/// Where the history card shows its hover and keyboard actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardActionBarPosition {
    #[default]
    Bottom,
    TopRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CategoryTabVisibility {
    pub all: bool,
    pub favorites: bool,
    pub text: bool,
    pub image: bool,
    pub url: bool,
    pub other: bool,
}

impl Default for CategoryTabVisibility {
    fn default() -> Self {
        Self {
            all: true,
            favorites: true,
            text: false,
            image: false,
            url: false,
            other: false,
        }
    }
}

impl CategoryTabVisibility {
    /// 「全部」and「收藏」must stay on for the always-visible filter bar.
    pub fn valid_for_filter_bar(self) -> bool {
        self.all && self.favorites
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayPreference {
    pub category_tabs: CategoryTabVisibility,
    pub groups_enabled: bool,
    pub show_paste_target: bool,
    pub show_item_count: bool,
    pub layout_mode: HistoryLayoutMode,
    pub masonry_columns: u8,
    pub card_density: CardDensity,
    pub card_max_lines: u8,
    pub large_image: bool,
    pub pin_marker_style: PinMarkerStyle,
    pub action_bar_position: CardActionBarPosition,
    pub show_time: bool,
    pub time_format: TimeFormat,
    pub show_char_count: bool,
    pub show_byte_size: bool,
    pub show_source_app: bool,
    pub source_app_display: SourceAppDisplay,
    pub show_card_number: bool,
    pub show_content_type: bool,
    pub show_image_filename: bool,
}

impl Default for DisplayPreference {
    fn default() -> Self {
        Self {
            category_tabs: CategoryTabVisibility::default(),
            groups_enabled: true,
            show_paste_target: true,
            show_item_count: true,
            layout_mode: HistoryLayoutMode::List,
            masonry_columns: 2,
            card_density: CardDensity::Standard,
            card_max_lines: 2,
            large_image: false,
            pin_marker_style: PinMarkerStyle::default(),
            action_bar_position: CardActionBarPosition::default(),
            show_time: true,
            time_format: TimeFormat::Absolute,
            show_char_count: true,
            show_byte_size: true,
            show_source_app: true,
            source_app_display: SourceAppDisplay::Both,
            show_card_number: true,
            show_content_type: true,
            show_image_filename: true,
        }
    }
}

impl DisplayPreference {
    /// 「全部」and「收藏」stay on for the always-visible filter bar.
    pub fn with_locked_category_tabs(mut self) -> Self {
        self.category_tabs.all = true;
        self.category_tabs.favorites = true;
        self
    }

    pub fn valid(self) -> bool {
        (1..=10).contains(&self.card_max_lines)
            && (2..=3).contains(&self.masonry_columns)
            && self.category_tabs.valid_for_filter_bar()
    }
}
