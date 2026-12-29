use clipboard_core::TextTransform;
/// 按格式粘贴的目标格式（富文本条目）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyFormat {
    Html,
    Rtf,
}

/// 选择写入剪贴板的内容集合；各平台负责实际写入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMode {
    Original,
    /// 默认粘贴偏好：仅在有可用文本时去除格式，图片、文件等仍用原格式。
    PreferPlainText,
    PlainText,
    Paths,
    Files,
    /// 单一富文本格式；缺少该格式时报错，不降级。
    Html,
    Rtf,
    Transform(TextTransform),
}

impl CopyMode {
    pub(in crate::service) fn is_default_paste(self) -> bool {
        matches!(self, Self::Original | Self::PreferPlainText)
    }
}

impl From<CopyFormat> for CopyMode {
    fn from(format: CopyFormat) -> Self {
        match format {
            CopyFormat::Html => Self::Html,
            CopyFormat::Rtf => Self::Rtf,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyPurpose {
    Copy,
    Paste { request_id: u64 },
}

impl CopyPurpose {
    pub fn request_id(self) -> Option<u64> {
        match self {
            Self::Copy => None,
            Self::Paste { request_id } => Some(request_id),
        }
    }
}

/// 重置应用弹窗勾选项。默认勾选设置与保存位置，历史需用户显式勾选。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetApplicationScope {
    pub settings: bool,
    pub data_location: bool,
    pub history: bool,
}

impl Default for ResetApplicationScope {
    fn default() -> Self {
        Self::recommended()
    }
}

impl ResetApplicationScope {
    pub const fn recommended() -> Self {
        Self {
            settings: true,
            data_location: true,
            history: false,
        }
    }

    pub const fn any(self) -> bool {
        self.settings || self.data_location || self.history
    }

    pub const fn needs_restart(self) -> bool {
        self.settings || self.data_location
    }
}
