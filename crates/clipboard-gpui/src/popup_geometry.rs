use clipboard_core::preferences::HoverPreviewPosition;
#[cfg(any(windows, target_os = "linux"))]
use clipboard_core::preferences::WindowPositionPreference;
use gpui_kit::{Bounds, Pixels, Size, point, px, size};
/// 未开启大图预览时的浮窗尺寸。
const DEFAULT_POPUP_SIZE: (f32, f32) = (460., 300.);
/// 大图预览的窗口最多占显示区域的比例。
///
/// 不设上限时，一张 1924×1082 的截图会开出比屏幕还大的窗口，把列表整个盖住——
/// 用户既看不到别的记录，也没法把鼠标移出去切换到别的图片，只能干瞪眼。
/// 留出余量后大图依然明显更大，但屏幕上始终有一块列表可见、可点。
const EXPANDED_MAX_SHARE: f32 = 0.7;
pub(crate) const EDGE_INSET: f32 = 12.;

pub fn hover_popup_bounds(
    owner: Bounds<Pixels>,
    display: Bounds<Pixels>,
    position: HoverPreviewPosition,
    image_dimensions: Option<(i64, i64)>,
    expanded_image: bool,
    anchor_y: Pixels,
) -> Option<Bounds<Pixels>> {
    hover_popup_bounds_with_note(
        owner,
        display,
        position,
        image_dimensions,
        expanded_image,
        anchor_y,
        Size::default(),
    )
}

/// Keep the initial rectangle in image coordinates. The note is fixed-size
/// chrome, not part of the aspect ratio or the wheel zoom step.
pub(crate) fn hover_popup_bounds_with_note(
    owner: Bounds<Pixels>,
    display: Bounds<Pixels>,
    position: HoverPreviewPosition,
    image_dimensions: Option<(i64, i64)>,
    expanded_image: bool,
    anchor_y: Pixels,
    note: Size<Pixels>,
) -> Option<Bounds<Pixels>> {
    let gap = px(18.);
    let inset = px(EDGE_INSET);
    let right = display.right() - inset;
    let bottom = display.bottom() - inset;
    let top = display.top() + inset;
    let left_edge = display.left() + inset;
    if bottom - top < px(16.) || right <= left_edge {
        return None;
    }
    let work_width = right - left_edge;
    let left_space = (owner.left() - gap - left_edge).clamp(px(0.), work_width);
    let right_space = (right - owner.right() - gap).clamp(px(0.), work_width);
    let (desired_width, desired_height) = popup_size(display, image_dimensions, expanded_image);
    let surface_width = desired_width.max(note.width);
    let prefer_left = match position {
        HoverPreviewPosition::Left => true,
        HoverPreviewPosition::Right => false,
        HoverPreviewPosition::Auto => left_space > right_space,
    };
    let left = if prefer_left {
        left_space >= surface_width || left_space >= right_space
    } else {
        !(right_space >= surface_width || right_space >= left_space)
    };
    let available = if left { left_space } else { right_space };
    let max_height = (bottom - top).min(display.size.height * 0.8);
    if max_height < note.height + px(1.) {
        return None;
    }
    let fit = |width: Pixels, height: Pixels| {
        let scale = (width / desired_width)
            .min((height - note.height).max(px(1.)) / desired_height)
            .min(1.);
        size(desired_width * scale, desired_height * scale)
    };
    if available < px(400.).min(surface_width) {
        let above = owner.top() - gap - top;
        let below = bottom - owner.bottom() - gap;
        let full = fit(work_width, max_height);
        let required = full.height.max(px(1.)) + note.height;
        let (min_width, min_height) = if image_dimensions.is_some() {
            let scale = (px(48.) / full.width.max(full.height)).min(1.);
            (
                (full.width * scale).max(px(1.)),
                (full.height * scale).max(px(1.)),
            )
        } else {
            (px(160.), px(48.))
        };
        // Prefer a full preview above, then below. If neither fits, shrink
        // into a usable gap rather than covering the source card.
        let vertical = if above >= required {
            Some(true)
        } else if below >= required {
            Some(false)
        } else if above.max(below) >= note.height + min_height {
            Some(above >= below)
        } else {
            None
        };
        if vertical.is_some() || available < min_width.max(note.width).min(surface_width) {
            let dimensions = match vertical {
                Some(true) => fit(work_width, above.min(max_height)),
                Some(false) => fit(work_width, below.min(max_height)),
                None => full,
            };
            let x = (owner.left() + (owner.size.width - dimensions.width) / 2.)
                .clamp(left_edge, (right - dimensions.width).max(left_edge));
            let y = match vertical {
                Some(true) => owner.top() - gap - dimensions.height,
                Some(false) => owner.bottom() + gap,
                None => (anchor_y - dimensions.height / 2.)
                    .clamp(top, (bottom - dimensions.height).max(top)),
            };
            return Some(Bounds::new(point(x, y), dimensions));
        }
    }
    let dimensions = fit(available, max_height);
    let x = if left {
        owner.left() - gap - dimensions.width
    } else {
        owner.right() + gap
    };
    let y = (anchor_y - dimensions.height / 2.).clamp(top, (bottom - dimensions.height).max(top));
    Some(Bounds::new(point(x, y), dimensions))
}

#[derive(Clone, Copy)]
pub(crate) enum PopupSide {
    Left,
    Right,
    Top,
    Bottom,
    Overlay,
}

#[derive(Clone, Copy)]
pub struct PopupZoomGeometry {
    pub initial: Bounds<Pixels>,
    pub owner: Bounds<Pixels>,
    pub display: Bounds<Pixels>,
    pub anchor_y: Pixels,
    /// Geometry is normalized to this source scale, including the desktop origin.
    pub scale_factor: f32,
}

impl PopupZoomGeometry {
    pub(crate) fn side(self) -> PopupSide {
        if self.initial.right() <= self.owner.left() {
            PopupSide::Left
        } else if self.initial.left() >= self.owner.right() {
            PopupSide::Right
        } else if self.initial.bottom() <= self.owner.top() {
            PopupSide::Top
        } else if self.initial.top() >= self.owner.bottom() {
            PopupSide::Bottom
        } else {
            PopupSide::Overlay
        }
    }

    pub(crate) fn available_size(self) -> Size<Pixels> {
        let inset = px(EDGE_INSET);
        let mut available = size(
            self.display.size.width - inset * 2.,
            self.display.size.height - inset * 2.,
        );
        match self.side() {
            PopupSide::Left => available.width = self.initial.right() - self.display.left() - inset,
            PopupSide::Right => {
                available.width = self.display.right() - inset - self.initial.left()
            }
            PopupSide::Top => available.height = self.initial.bottom() - self.display.top() - inset,
            PopupSide::Bottom => {
                available.height = self.display.bottom() - inset - self.initial.top()
            }
            PopupSide::Overlay => {}
        }
        size(
            available
                .width
                .min(self.display.size.width - inset * 2.)
                .max(px(1.)),
            available
                .height
                .min(self.display.size.height * 0.8)
                .max(px(1.)),
        )
    }

    pub(crate) fn fitted_bounds(self, dimensions: Size<Pixels>) -> Bounds<Pixels> {
        let side = self.side();
        let x = match side {
            PopupSide::Left => self.initial.right() - dimensions.width,
            PopupSide::Right => self.initial.left(),
            _ => self.initial.left() + (self.initial.size.width - dimensions.width) / 2.,
        };
        let y = match side {
            PopupSide::Top => self.initial.bottom() - dimensions.height,
            PopupSide::Bottom => self.initial.top(),
            _ => self.anchor_y - dimensions.height / 2.,
        };
        let inset = px(EDGE_INSET);
        let left = self.display.left() + inset;
        let top = self.display.top() + inset;
        Bounds::new(
            point(
                x.clamp(
                    left,
                    (self.display.right() - inset - dimensions.width).max(left),
                ),
                y.clamp(
                    top,
                    (self.display.bottom() - inset - dimensions.height).max(top),
                ),
            ),
            dimensions,
        )
    }

    pub(crate) fn image_size(self, requested: f32, note_height: Pixels) -> (Size<Pixels>, f32) {
        let available = self.available_size();
        let image = self.initial.size;
        let longest = image.width.max(image.height).max(px(1.));
        let maximum = (available.width / image.width)
            .min((available.height - note_height).max(px(1.)) / image.height)
            .min(px(2400.) / longest);
        let zoom = requested.max((px(48.) / longest).min(1.)).min(maximum);
        (size(image.width * zoom, image.height * zoom), zoom)
    }

    pub fn scaled(self, requested: f32) -> (Bounds<Pixels>, f32) {
        let (dimensions, zoom) = self.image_size(requested, px(0.));
        (self.fitted_bounds(dimensions), zoom)
    }
}

/// Image surfaces follow the exact source aspect ratio; text keeps a readable fixed size.
fn popup_size(
    display: Bounds<Pixels>,
    image_dimensions: Option<(i64, i64)>,
    expanded_image: bool,
) -> (Pixels, Pixels) {
    let (default_width, default_height) = DEFAULT_POPUP_SIZE;
    let floor = (
        px(default_width).min(display.size.width),
        px(default_height).min(display.size.height),
    );
    let Some((image_width, image_height)) = image_dimensions
        .filter(|(width, height)| (1..=50_000).contains(width) && (1..=50_000).contains(height))
    else {
        return floor;
    };
    let width = image_width as f32;
    let height = image_height as f32;
    let (max_width, max_height) = if expanded_image {
        (
            f32::from(display.size.width) * EXPANDED_MAX_SHARE,
            f32::from(display.size.height) * EXPANDED_MAX_SHARE,
        )
    } else {
        (480., 480.)
    };
    let scale = (max_width.max(1.) / width).min(max_height.max(1.) / height);
    (px(width * scale), px(height * scale))
}

/// FollowCursor 模式下窗口边缘与光标的间距，Windows / X11 原实现均为 12。
#[cfg(any(windows, target_os = "linux"))]
const CURSOR_GAP: i32 = 12;

/// Shrink width/height so the frame can lie entirely inside the work area.
/// Physical/screen pixels; never grows. Degenerate work areas still yield at least 1×1.
#[cfg(any(windows, target_os = "linux"))]
pub fn fit_window_size(work: (i32, i32, i32, i32), width: i32, height: i32) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let max_w = (right - left).max(1);
    let max_h = (bottom - top).max(1);
    (width.max(1).min(max_w), height.max(1).min(max_h))
}

/// 主窗口摆放：top-left 原点整数像素坐标（x 向右、y 向下，Windows 与 X11 均如此）下的纯运算。
///
/// - `FollowCursor`：先放光标右下方、偏移 `CURSOR_GAP`；右侧放不下整体翻到左侧；x/y 都夹进工作区。
/// - `ScreenCenter`：在工作区内居中。
/// - `FixedPosition`：不在此处理（`position_window` 已提前返回）。
///
/// `work` 为 `(left, top, right, bottom)`，`cursor` 为指针位置，返回夹取后的左上角坐标。
/// 调用方须先用 [`fit_window_size`] 把宽高限制在工作区内，否则夹取只能保住顶边，底边仍可能溢出。
/// macOS 的 Cocoa 坐标系 y 轴向上且光标坐标带小数，纵向运算与这里是镜像关系，
/// 不经由此函数（见 `unix/position.rs`）。
#[cfg(any(windows, target_os = "linux"))]
pub fn placement(
    mode: WindowPositionPreference,
    cursor: (i32, i32),
    work: (i32, i32, i32, i32),
    width: i32,
    height: i32,
) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let max_x = (right - width).max(left);
    let max_y = (bottom - height).max(top);
    match mode {
        WindowPositionPreference::FollowCursor => {
            let right_x = cursor.0 + CURSOR_GAP;
            let x = if right_x + width > right {
                cursor.0 - width - CURSOR_GAP
            } else {
                right_x
            };
            (
                x.clamp(left, max_x),
                (cursor.1 + CURSOR_GAP).clamp(top, max_y),
            )
        }
        WindowPositionPreference::ScreenCenter => (
            (left + (right - left - width) / 2).clamp(left, max_x),
            (top + (bottom - top - height) / 2).clamp(top, max_y),
        ),
        WindowPositionPreference::FixedPosition => {
            unreachable!("fixed mode keeps the current position")
        }
    }
}

#[cfg(test)]
mod tests;
