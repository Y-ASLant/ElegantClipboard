mod motion;

use super::*;

use clipboard_core::preferences::PinMarkerStyle;

enum PinMarker {
    Swallowtail {
        inset: Pixels,
        size: gpui_kit::Size<Pixels>,
    },
    FoldedCorner {
        side: Pixels,
    },
    SideBars,
}

impl PinMarker {
    fn new(style: PinMarkerStyle, cx: &App) -> Self {
        match style {
            PinMarkerStyle::Swallowtail => {
                let em = cx.theme().font_size;
                Self::Swallowtail {
                    inset: (em * 0.875).max(crate::card_radius::card_radius(cx)),
                    size: size(em * 0.8, em * 1.45),
                }
            }
            PinMarkerStyle::FoldedCorner => Self::FoldedCorner {
                // Both ends of the fold meet the straight edges, even at a large radius.
                side: (cx.theme().font_size * 1.125).max(crate::card_radius::card_radius(cx)),
            },
            PinMarkerStyle::SideBars => Self::SideBars,
        }
    }

    fn clearance(&self, cx: &App) -> Pixels {
        let width = match self {
            Self::Swallowtail { inset, size } => *inset + size.width,
            Self::FoldedCorner { side } => *side,
            Self::SideBars => return px(0.),
        };
        width + cx.theme().font_size * 0.25
    }

    fn decorate(&self, card: Div, language: LanguagePreference, cx: &App) -> Div {
        let marker = div()
            .id("pin-marker")
            .aria_label(tr(language, "置顶", "Pinned"))
            .absolute();
        let marker = match self {
            Self::SideBars => {
                let width = px(3.);
                let border = px(visual::BORDER_WIDTH);
                let offset = (border - width) * 0.5;
                let bar = || {
                    div()
                        .w(width)
                        .h(relative(0.9))
                        .rounded_full()
                        .bg(cx.theme().primary)
                };
                let bars = marker
                    .left(offset)
                    .right(offset)
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(bar())
                    .child(bar());
                // GPUI paints a border after its children. Bars must overlay the stroke.
                return div().relative().h_full().child(card).child(bars);
            }
            Self::FoldedCorner { side } => {
                return card.child(
                    marker
                        .top_0()
                        .right_0()
                        .size(*side)
                        .child(folded_corner(cx)),
                );
            }
            Self::Swallowtail { inset, size } => {
                marker.top_0().right(*inset).w(size.width).h(size.height)
            }
        };
        let theme = cx.theme();
        let shadow_offset = theme.font_size * 0.09;
        let (shadow, ribbon) = if theme.is_dark() {
            (
                theme.popover.opacity(0.65),
                theme.accent_foreground.opacity(0.86),
            )
        } else {
            (theme.foreground.opacity(0.22), theme.primary)
        };
        let bookmark = || svg().path(startup::PIN_BOOKMARK_ASSET).size_full();
        card.child(
            marker
                .child(
                    bookmark()
                        .absolute()
                        .top(shadow_offset)
                        .left(-shadow_offset)
                        .text_color(shadow),
                )
                .child(bookmark().text_color(ribbon)),
        )
    }
}

fn folded_corner(cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    // Match the card's inner arc on both the outer edge and the folded tip.
    let radius = (crate::card_radius::card_radius(cx) - px(visual::BORDER_WIDTH)).max(px(0.));
    let (crease, light) = if theme.is_dark() {
        (theme.primary, theme.accent_foreground.opacity(0.74))
    } else {
        (theme.primary_hover, theme.primary_foreground.opacity(0.46))
    };
    let corner = theme.primary.opacity(0.16);
    let face = linear_gradient(
        225.,
        linear_color_stop(crease, 0.5),
        linear_color_stop(crease.blend(light), 0.82),
    );
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let side = bounds.size.width;
            let zero = px(0.);
            let finish = |path: &mut PathBuilder| {
                path.line_to(point(side, side));
                path.line_to(point(radius, side));
                if radius > zero {
                    path.arc_to(
                        point(radius, radius),
                        zero,
                        false,
                        true,
                        point(zero, side - radius),
                    );
                }
                path.close();
                path.translate(bounds.origin);
            };

            let mut backing = PathBuilder::fill();
            backing.move_to(point(zero, zero));
            backing.line_to(point(side - radius, zero));
            if radius > zero {
                backing.arc_to(
                    point(radius, radius),
                    zero,
                    false,
                    true,
                    point(side, radius),
                );
            }
            finish(&mut backing);
            if let Ok(path) = backing.build() {
                window.paint_path(path, corner);
            }

            let mut flap = PathBuilder::fill();
            flap.move_to(point(zero, zero));
            finish(&mut flap);
            if let Ok(path) = flap.build() {
                window.paint_path(path, face);
            }
        },
    )
    .size_full()
}

pub(super) fn pin_marker_clearance(style: PinMarkerStyle, cx: &App) -> Pixels {
    PinMarker::new(style, cx).clearance(cx)
}

#[derive(Clone)]
pub(super) struct CardText {
    text: SharedString,
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
}

impl CardText {
    pub(super) fn plain(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            highlights: Vec::new(),
        }
    }

    pub(super) fn searched(text: impl Into<SharedString>, search: &str, cx: &App) -> Self {
        let mut label = Self::plain(text);
        label.highlights = clipboard_core::search::search_highlight_ranges(&label.text, search)
            .into_iter()
            .map(|range| {
                (
                    range,
                    HighlightStyle {
                        color: Some(cx.theme().blue),
                        background_color: Some(cx.theme().primary.opacity(0.18)),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )
            })
            .collect();
        label
    }

    fn styled(&self) -> StyledText {
        StyledText::new(self.text.clone()).with_highlights(self.highlights.clone())
    }
}

#[derive(Clone)]
pub(super) struct HistoryCardSnapshot {
    pub(super) is_image: bool,
    pub(super) is_files: bool,
    pub(super) is_pinned: bool,
    pub(super) card_index: usize,
    pub(super) source_app_name: Option<String>,
    pub(super) source_app_icon: Option<SharedString>,
    pub(super) display: DisplayPreference,
    pub(super) language: LanguagePreference,
    pub(super) summary: String,
    pub(super) title: CardText,
    pub(super) is_note: bool,
    pub(super) source_match: Option<CardText>,
    pub(super) thumbnail_path: Option<PathBuf>,
    // Cloning a drag snapshot also retains the decoded pixels after list eviction.
    pub(super) thumbnail: Option<gpui_kit::ImageSource>,
    pub(super) file_warning: bool,
    pub(super) file_icon: IconName,
    pub(super) selected: bool,
}

pub(super) enum CardSurface {
    History {
        background: Hsla,
        border: Hsla,
        translated: bool,
        source_filter: Option<WeakEntity<ClipboardView>>,
    },
    Drag(Option<&'static str>),
    Sample,
}

impl HistoryCardSnapshot {
    fn metadata_row(
        &self,
        drop_hint: Option<&'static str>,
        source_filter: Option<WeakEntity<ClipboardView>>,
        cx: &App,
    ) -> Div {
        let source_icon = self
            .source_app_icon
            .as_deref()
            .filter(|path| !path.is_empty());
        let (show_source_name, show_source_icon) =
            source_app_parts(self.display.source_app_display, source_icon.is_some());
        let summary = drop_hint.map_or_else(|| self.summary.clone().into(), SharedString::from);
        div()
            .h(px(visual::METADATA_ROW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(visual::SPACE_2))
            .text_size(px(visual::TEXT_SMALL))
            .text_color(if self.file_warning {
                cx.theme().danger
            } else {
                cx.theme().muted_foreground.opacity(0.85)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(drop_hint.is_some(), |summary| {
                        summary.text_color(cx.theme().accent_foreground)
                    })
                    .child(summary),
            )
            .when(self.display.show_source_app, |footer| {
                let name = self
                    .source_app_name
                    .as_deref()
                    .map(|stored| {
                        SharedString::from(source_app_visible_name(stored, false).trim().to_owned())
                    })
                    .unwrap_or_default();
                let badge = h_flex()
                    .text_size(px(visual::TEXT_SMALL))
                    .text_color(cx.theme().muted_foreground.opacity(0.85))
                    .gap(px(visual::SPACE_1))
                    .max_w(px(200.))
                    .overflow_hidden()
                    .when_some(
                        show_source_icon.then_some(source_icon).flatten(),
                        |badge, path| {
                            badge.child(
                                img(PathBuf::from(path))
                                    .size(px(visual::ICON_SIZE))
                                    .flex_none()
                                    .object_fit(ObjectFit::Contain)
                                    .with_fallback(|| div().into_any_element()),
                            )
                        },
                    )
                    .when(show_source_name, |badge| {
                        badge.child(div().min_w_0().truncate().child(name.clone()))
                    });
                if let Some(owner) = source_filter.filter(|_| !name.is_empty()) {
                    let hint = tr(self.language, "仅看此应用", "Filter by this app");
                    let icon = self.source_app_icon.clone();
                    footer.child(
                        Button::new(("filter-source", self.card_index))
                            .ghost()
                            .xsmall()
                            .p_0()
                            .h(px(visual::METADATA_ROW_HEIGHT))
                            .tooltip(format!("{hint} · {name}"))
                            .child(badge)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                let _ = owner.update(cx, |view, cx| {
                                    view.select_source_app(
                                        Some(crate::state::SourceAppFilter {
                                            name: name.to_string(),
                                            icon: icon.as_deref().map(str::to_owned),
                                        }),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                } else {
                    footer.child(badge)
                }
            })
            .when(self.display.show_card_number, |footer| {
                footer.child(
                    div()
                        .flex_none()
                        .min_w(px(visual::SPACE_6))
                        .h(px(visual::SPACE_4))
                        .px(px(visual::SPACE_1))
                        .rounded_full()
                        .bg(cx.theme().primary.opacity(0.12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().primary)
                        .child((self.card_index + 1).to_string()),
                )
            })
    }

    fn media_visual(&self, preview: bool, cx: &App) -> Div {
        let is_image = self.is_image;
        let show_file_icon = self.is_files && self.thumbnail_path.is_none();
        let (thumbnail_width, thumbnail_height) = if is_image {
            visual::thumbnail_size(self.display.card_density)
        } else {
            (visual::FILE_THUMBNAIL_WIDTH, visual::FILE_THUMBNAIL_HEIGHT)
        };
        let visual_height = thumbnail_height;
        let image_unavailable = tr(self.language, "无法显示", "Cannot display");
        let image_unavailable_color = cx.theme().muted_foreground;
        let unavailable = move || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(visual::TEXT_SMALL))
                .text_color(image_unavailable_color)
                .child(image_unavailable)
        };
        let icon_color = if self.file_warning {
            cx.theme().danger
        } else {
            cx.theme().primary
        };
        div()
            .w(px(thumbnail_width))
            .h(px(visual_height))
            .flex_none()
            .rounded(crate::card_radius::card_radius(cx))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(if show_file_icon {
                icon_color.opacity(0.12)
            } else {
                cx.theme().muted
            })
            .when(show_file_icon, |visual| {
                visual.child(
                    Icon::new(self.file_icon.clone())
                        .size(px(visual::SPACE_6))
                        .text_color(icon_color),
                )
            })
            .when(is_image && self.thumbnail_path.is_none(), |visual| {
                visual.child(unavailable())
            })
            .when_some(self.thumbnail_path.as_ref(), |visual, path| {
                let source = self.thumbnail.clone().unwrap_or_else(|| {
                    if preview {
                        // A drag started before decoding must not freeze a loading image.
                        gpui_kit::ImageSource::from(path.clone())
                    } else {
                        gpui_kit::ImageSource::Custom(std::sync::Arc::new(|_, _| None))
                    }
                });
                visual.child(
                    img(source)
                        .size_full()
                        // GPUI otherwise uses the source ratio for block layout,
                        // enlarging portrait bounds before Contain is applied.
                        .aspect_ratio(thumbnail_width / visual_height)
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || unavailable().into_any_element()),
                )
            })
    }

    fn content_text(&self, cx: &App) -> Div {
        let font = &crate::design_system::active_fonts(cx).card;
        let text = div()
            .min_w_0()
            .font_family(font.family.clone())
            .text_size(font.size)
            .line_height(relative(visual::COPY_LINE_HEIGHT))
            .line_clamp(self.display.card_max_lines as usize)
            .text_ellipsis()
            .text_color(if self.file_warning {
                cx.theme().danger
            } else {
                cx.theme().foreground
            });
        let title = if self.is_image && !self.is_note {
            text.font_medium().child(tr(self.language, "图片", "Image"))
        } else {
            text.child(self.title.styled())
        };
        let Some(source) = self.source_match.as_ref() else {
            return title;
        };
        div().min_w_0().flex().flex_col().child(title).child(
            div()
                .min_w_0()
                .h(px(visual::PREVIEW_LINE_HEIGHT))
                .line_clamp(1)
                .text_ellipsis()
                .text_size(px(visual::TEXT_SMALL))
                .text_color(cx.theme().muted_foreground)
                .child(source.styled()),
        )
    }

    pub(super) fn surface(&self, surface: CardSurface, cx: &App) -> Div {
        let preview = matches!(surface, CardSurface::Drag(_));
        let translated = matches!(
            surface,
            CardSurface::History {
                translated: true,
                ..
            }
        );
        let (background, border, drop_hint, source_filter) = match surface {
            CardSurface::History {
                background,
                border,
                source_filter,
                ..
            } => (background, border, None, source_filter),
            CardSurface::Drag(hint) => (
                cx.theme().popover,
                if self.selected {
                    cx.theme().list_active_border
                } else {
                    crate::design_system::container_border(cx)
                },
                hint,
                None,
            ),
            CardSurface::Sample if self.selected => (
                cx.theme().list_active,
                cx.theme().list_active_border,
                None,
                None,
            ),
            CardSurface::Sample => (
                cx.theme().colors.list,
                crate::design_system::container_border(cx),
                None,
                None,
            ),
        };
        let media_layout = self.is_image || self.is_files;
        let spacing = visual::card_spacing(self.display.card_density);
        let padding = visual::card_padding(self.display.card_density);
        let pin = self
            .is_pinned
            .then(|| PinMarker::new(self.display.pin_marker_style, cx));
        let body = div().min_w_0().overflow_hidden().flex().items_start();
        // The summary stays on its own row. Beside a thumbnail it wraps mid-token
        // ("今天 20" / "24 · 文件") once the source name takes the remaining width.
        let body = if media_layout {
            body.gap(px(visual::SPACE_3))
                .child(self.media_visual(preview, cx))
                .child(self.content_text(cx).flex_1().overflow_hidden())
        } else {
            body.flex_1()
                .min_h_0()
                .child(self.content_text(cx).flex_1())
        };
        div()
            .h_full()
            .group("")
            .p(px(padding))
            .rounded(crate::card_radius::card_radius(cx))
            .when(translated, |card| card.rounded_b(px(0.)))
            .overflow_hidden()
            .border(px(visual::BORDER_WIDTH))
            .border_color(border)
            .bg(background)
            .relative()
            .flex()
            .flex_col()
            .gap(px(spacing))
            .child(body.when_some(pin.as_ref(), |body, pin| {
                body.pr((pin.clearance(cx) - px(padding)).max(px(0.)))
            }))
            .child(self.metadata_row(drop_hint, source_filter, cx))
            .when_some(pin, |card, pin| pin.decorate(card, self.language, cx))
    }
}

// 尺寸与内边距跟随源行的实测几何，原生浮窗与 GPUI 回退共用同一外壳。
pub(super) fn drag_card(dimensions: gpui_kit::Size<Pixels>, density: CardDensity, cx: &App) -> Div {
    div()
        .font_family(crate::design_system::ui_font_family(cx))
        .w(dimensions.width)
        .h(dimensions.height)
        .px(px(PAGE_PADDING))
        .py(px(visual::card_spacing(density)))
        .text_color(cx.theme().foreground)
}

impl HistoryDrag {
    pub(super) fn set_export_hint(&mut self, files_only: bool) {
        let language = self.card.language;
        let count = self.batch_count;
        self.card.summary = match (count, files_only) {
            (0, false) => return,
            (0, true) => tr(language, "以文件拖出", "Drag as file").into(),
            (_, true) => format!(
                "{count} {}",
                tr(language, "条 · 以文件拖出", "selected · as files")
            ),
            (_, false) => format!(
                "{count} {}",
                tr(language, "条 · 拖出选中项", "selected · drag out")
            ),
        };
    }

    pub(super) fn size(&self) -> gpui_kit::Size<Pixels> {
        self.size.get()
    }

    pub(super) fn render_card(&self, cx: &App) -> AnyElement {
        // The preview can cover the strip, so keep its release hint visible here.
        let drop_hint = self
            .favorite_drop
            .hovered
            .get()
            .then(|| favorite_drop::release_hint(self.card.language, self.favorite_only));
        drag_card(self.size(), self.card.display.card_density, cx)
            .child(self.card.surface(CardSurface::Drag(drop_hint), cx))
            .into_any_element()
    }
}

impl Render for HistoryDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.native_preview {
            div().into_any_element()
        } else {
            self.render_card(cx)
        }
    }
}
