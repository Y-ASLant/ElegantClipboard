use super::presentation::content_type_label;
use super::*;
use clipboard_core::preferences::HistoryLayoutMode;
use std::borrow::Cow;

/// The virtual list and the card must lay out the very same title. In particular,
/// a multi-file row displays names, not the count stored in `preview`.
fn row_title(item: &DbClipboardItem, language: LanguagePreference) -> (Cow<'_, str>, usize) {
    let paths = if item.content_type == "files" {
        clipboard_core::parse_file_paths_for_display(item.file_paths.as_deref())
    } else {
        Vec::new()
    };
    let count = paths.len();
    let title = if let Some(note) = card_note::note_title(item) {
        Cow::Borrowed(note)
    } else if item.content_type == "image" {
        Cow::Borrowed("")
    } else if count > 1 {
        let mut names = String::new();
        for (i, path) in paths.iter().take(3).enumerate() {
            if i > 0 {
                names.push_str(tr(language, "、", ", "));
            }
            names.push_str(
                Path::new(path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(path),
            );
        }
        if count > 3 {
            names.push('…');
        }
        Cow::Owned(names)
    } else {
        Cow::Borrowed(
            item.preview
                .as_deref()
                .unwrap_or_else(|| content_type_label(language, &item.content_type)),
        )
    };
    (title, count)
}

#[derive(Clone, PartialEq)]
struct Metrics {
    scale_factor: f32,
    width: Pixels,
    pin_inset: Pixels,
    density: CardDensity,
    max_lines: u8,
    family: SharedString,
    font_size: Pixels,
    language: LanguagePreference,
}

impl Metrics {
    fn new(
        window: &Window,
        display: DisplayPreference,
        language: LanguagePreference,
        cx: &App,
    ) -> Self {
        let font = &crate::design_system::active_fonts(cx).card;
        let density = display.card_density;
        Self {
            scale_factor: window.scale_factor(),
            width: visual::history_body_width(window.viewport_size().width, density),
            pin_inset: (drag_visual::pin_marker_clearance(display.pin_marker_style, cx)
                - px(visual::card_padding(density)))
            .max(px(0.)),
            density,
            max_lines: display.card_max_lines,
            family: font.family.clone(),
            font_size: font.size,
            language,
        }
    }

    fn title_width(&self, pinned: bool, thumbnail_width: f32) -> Pixels {
        let mut width = self.width;
        if pinned {
            width -= self.pin_inset;
        }
        if thumbnail_width > 0. {
            width -= px(thumbnail_width + visual::SPACE_3);
        }
        width.max(px(1.))
    }
}

#[derive(Default)]
pub(super) struct MeasuredRow {
    index: usize,
    pub title: SharedString,
    pub file_count: usize,
    width: Pixels,
    lines: u8,
    pub inline_height: Pixels,
}

/// Only the visible title reflows on hover. The list keeps its measured row height.
pub(super) struct TitleLayout {
    pub top: Pixels,
    pub right: Pixels,
    pub lines: u8,
}

impl MeasuredRow {
    pub(super) fn fit_corner_bar(
        &self,
        bar_width: Pixels,
        font: Pixels,
        image: bool,
    ) -> TitleLayout {
        let right = bar_width + px(visual::SPACE_1);
        if image && self.width < right + font * 4. {
            // A thumbnail already provides vertical room for at least one line below the bar.
            let top = px(visual::CONTROL_HEIGHT_COMPACT - visual::SPACE_1 / 2.);
            let covered =
                (f32::from(top) / (f32::from(font) * visual::COPY_LINE_HEIGHT)).ceil() as u8;
            TitleLayout {
                top,
                right: px(0.),
                lines: self.lines.saturating_sub(covered).max(1),
            }
        } else {
            TitleLayout {
                top: px(0.),
                right,
                lines: self.lines,
            }
        }
    }
}

/// Snapshot replies can arrive outside render. Use this window's shaping cache,
/// and keep measurements only for rows whose metadata is still resident.
pub(super) struct HistoryLayout {
    text: Rc<WindowTextSystem>,
    metrics: Metrics,
    search: SharedString,
    rows: HashMap<i64, MeasuredRow>,
}

impl HistoryLayout {
    pub(super) fn new(
        window: &Window,
        display: DisplayPreference,
        language: LanguagePreference,
        cx: &App,
    ) -> Self {
        Self {
            text: window.text_system().clone(),
            metrics: Metrics::new(window, display, language, cx),
            search: SharedString::default(),
            rows: HashMap::new(),
        }
    }

    pub(super) fn row(&self, id: i64) -> &MeasuredRow {
        &self.rows[&id]
    }

    pub(super) fn masonry_sizes(
        &mut self,
        items: &crate::state::HistoryItems,
        base: &[gpui_kit::Size<Pixels>],
        column_width: Pixels,
        favorite_only: bool,
        translation: &translation_events::TranslationUi,
    ) -> Vec<gpui_kit::Size<Pixels>> {
        let mut metrics = self.metrics.clone();
        metrics.width = visual::history_card_body_width(column_width, metrics.density);
        let mut sizes = base.to_vec();

        for (index, item) in items.loaded() {
            let Some(row) = self.rows.get_mut(&item.id) else {
                continue;
            };
            let thumbnail_width = match item.content_type.as_str() {
                "image" => visual::thumbnail_size(metrics.density).0,
                "files" => visual::FILE_THUMBNAIL_WIDTH,
                _ => 0.,
            };
            let width = metrics.title_width(item.pinned_in(favorite_only), thumbnail_width);
            row.width = width;
            row.lines = wrapped_lines(
                &self.text,
                &metrics,
                &row.title,
                width,
                metrics.max_lines,
                &self.search,
            );
            let thumbnail_height = match item.content_type.as_str() {
                "image" => visual::thumbnail_size(metrics.density).1,
                "files" => visual::FILE_THUMBNAIL_HEIGHT,
                _ => 0.,
            };
            let body = body_height(
                row.lines,
                metrics.font_size,
                thumbnail_height,
                card_note::matching_source(item, &self.search).is_some(),
            );
            row.inline_height = match translation.inline_for(item) {
                Some(translation_events::InlineTranslation::Ready(text)) => {
                    let lines = wrapped_lines(&self.text, &metrics, text, metrics.width, 3, "");
                    px(visual::SPACE_6 + 2. * visual::SPACE_1 + visual::BORDER_WIDTH)
                        + metrics.font_size * visual::COPY_LINE_HEIGHT * f32::from(lines)
                }
                Some(_) => px(44.),
                None => px(0.),
            };
            let last_extra = if index + 1 == items.len() {
                px(visual::last_row_extra(metrics.density))
            } else {
                px(0.)
            };
            if let Some(size) = sizes.get_mut(index) {
                size.height = px(visual::row_height_for_body(metrics.density, body))
                    + row.inline_height
                    + last_extra;
            }
        }
        sizes
    }
}

fn wrapped_lines(
    system: &WindowTextSystem,
    metrics: &Metrics,
    text: &SharedString,
    width: Pixels,
    limit: u8,
    search: &str,
) -> u8 {
    if limit == 1 || text.is_empty() {
        return 1;
    }
    // Explicit paragraph breaks alone can fill the preview. Don't shape the
    // hidden tail of a long note or translation in that case.
    if text.split('\n').nth(usize::from(limit) - 1).is_some() {
        return limit;
    }
    let mut style = gpui_kit::TextStyle {
        font_family: metrics.family.clone(),
        ..Default::default()
    };
    let base = [style.to_run(text.len())];
    let mut runs = Vec::new();
    if !search.is_empty() {
        let mut start = 0;
        for range in clipboard_core::search::search_highlight_ranges(text, search) {
            if start < range.start {
                runs.push(style.to_run(range.start - start));
            }
            style.font_weight = drag_visual::SEARCH_WEIGHT;
            runs.push(style.to_run(range.len()));
            style.font_weight = FontWeight::NORMAL;
            start = range.end;
        }
        if start > 0 && start < text.len() {
            runs.push(style.to_run(text.len() - start));
        }
    }
    let runs = if runs.is_empty() { &base[..] } else { &runs };
    system
        .shape_text(
            text.clone(),
            metrics.font_size,
            runs,
            Some(width),
            Some(limit.into()),
        )
        .map(|lines| {
            lines
                .iter()
                .map(|line| 1 + line.wrap_boundaries().len())
                .sum::<usize>()
                .clamp(1, limit.into()) as u8
        })
        .unwrap_or(1)
}

fn body_height(lines: u8, font_size: Pixels, thumbnail: f32, has_match: bool) -> f32 {
    let title = f32::from(lines) * f32::from(font_size) * visual::COPY_LINE_HEIGHT;
    thumbnail.max(
        title
            + if has_match {
                visual::PREVIEW_LINE_HEIGHT
            } else {
                0.
            },
    )
}

/// VirtualList snaps each complete row before summing. Snapshot replies can run
/// without a Window, so match Window::pixel_snap (half pixels toward zero).
fn align_history_rows(
    sizes: &mut [gpui_kit::Size<Pixels>],
    offsets: &mut Vec<Pixels>,
    scale_factor: f32,
) {
    offsets.clear();
    offsets.reserve(sizes.len() + 1);
    let mut top = px(0.);
    offsets.push(top);
    for row in sizes {
        row.height = px((f32::from(row.height) * scale_factor - 0.5).ceil() / scale_factor);
        top += row.height;
        offsets.push(top);
    }
}

/// Use the visible card, not its padded slot or the inline translation below it.
fn visible_history_card(
    masonry: Option<&history_masonry::Layout>,
    row_offsets: &[Pixels],
    index: usize,
    viewport: Bounds<Pixels>,
    scroll_offset: Point<Pixels>,
    top_inset: Pixels,
    bottom_inset: Pixels,
) -> Option<Bounds<Pixels>> {
    let slot = if let Some(layout) = masonry {
        let placement = layout.placement(index)?;
        Bounds::new(
            point(layout.column_left(placement), placement.top),
            size(placement.width, placement.height),
        )
    } else {
        let top = *row_offsets.get(index)?;
        let bottom = *row_offsets.get(index + 1)?;
        Bounds::new(point(px(0.), top), size(viewport.size.width, bottom - top))
    };
    let origin = viewport.origin + scroll_offset + slot.origin;
    let card = Bounds::new(
        origin + point(px(PAGE_PADDING), top_inset),
        size(
            slot.size.width - px(2. * PAGE_PADDING),
            slot.size.height - top_inset - bottom_inset,
        ),
    )
    .intersect(&viewport);
    (card.size.width > px(0.) && card.size.height > px(0.)).then_some(card)
}

impl ClipboardView {
    /// Reflow even if window-size persistence is off, or a different font of
    /// the same size was selected. Height-only resizes don't change wrapping.
    pub(super) fn sync_history_layout(&mut self, window: &Window, cx: &App) {
        let metrics = Metrics::new(window, self.display.value, self.language, cx);
        if self.history_layout.metrics != metrics {
            self.history_layout.metrics = metrics;
            self.history_layout.rows.clear();
            self.rebuild_rows_keeping_scroll();
        }
    }

    /// The hover source rectangle in logical window coordinates.
    pub(super) fn history_hover_bounds(&self, index: usize) -> Option<Bounds<Pixels>> {
        let item = self.history.items.get(index)?.as_ref()?;
        let density = self.display.value.card_density;
        let spacing = px(visual::card_spacing(density));
        let bottom = if index + 1 == self.history.items.len() {
            px(PAGE_PADDING)
        } else {
            spacing
        };
        let inline = self.history_layout.rows.get(&item.id)?.inline_height;
        visible_history_card(
            (self.display.value.layout_mode == HistoryLayoutMode::Masonry)
                .then_some(&self.history_masonry),
            &self.row_offsets,
            index,
            self.scroll.bounds(),
            self.scroll.offset(),
            spacing,
            bottom + inline,
        )
    }

    pub(super) fn rebuild_row_layout(&mut self) {
        let items = &self.history.items;
        self.translation.retain_inline(items);
        let layout = &mut self.history_layout;
        if layout.search != self.row_search {
            layout.search = self.row_search.clone();
            layout.rows.clear();
        }
        let metrics = &layout.metrics;
        let density = metrics.density;
        let line = metrics.font_size * visual::COPY_LINE_HEIGHT;
        let gap = px(visual::row_height_for_body(density, f32::from(line)));
        let mut sizes = vec![size(px(0.), gap); items.len()];
        let favorite_only = self.history.favorite_only();
        for (index, item) in items.loaded() {
            let (thumbnail_width, thumbnail_height) = match item.content_type.as_str() {
                "image" => visual::thumbnail_size(density),
                "files" => (visual::FILE_THUMBNAIL_WIDTH, visual::FILE_THUMBNAIL_HEIGHT),
                _ => (0., 0.),
            };
            let width = metrics.title_width(item.pinned_in(favorite_only), thumbnail_width);
            let row = layout.rows.entry(item.id).or_default();
            row.index = index;
            let (title, count) = row_title(item, metrics.language);
            row.file_count = count;
            if row.width != width || row.title.as_ref() != title.as_ref() {
                row.title = title.into_owned().into();
                row.width = width;
                row.lines = wrapped_lines(
                    &layout.text,
                    metrics,
                    &row.title,
                    width,
                    metrics.max_lines,
                    &layout.search,
                );
            }
            let body = body_height(
                row.lines,
                metrics.font_size,
                thumbnail_height,
                card_note::matching_source(item, &layout.search).is_some(),
            );
            row.inline_height = match self.translation.inline_for(item) {
                Some(translation_events::InlineTranslation::Ready(text)) => {
                    let lines = wrapped_lines(&layout.text, metrics, text, metrics.width, 3, "");
                    px(visual::SPACE_6 + 2. * visual::SPACE_1 + visual::BORDER_WIDTH)
                        + line * f32::from(lines)
                }
                Some(_) => px(44.),
                None => px(0.),
            };
            sizes[index].height =
                px(visual::row_height_for_body(density, body)) + row.inline_height;
        }
        layout.rows.retain(|id, row| {
            items
                .get(row.index)
                .and_then(Option::as_ref)
                .is_some_and(|item| item.id == *id)
        });
        if let Some(last) = sizes.last_mut() {
            last.height += px(visual::last_row_extra(density));
        }
        align_history_rows(&mut sizes, &mut self.row_offsets, metrics.scale_factor);
        self.row_sizes = Rc::new(sizes);
        self.drag_motion = DragMotionState::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Bounds, CardDensity, HistoryLayoutMode, LanguagePreference, Metrics, body_height,
        history_masonry::Layout, point, px, row_title, size, visible_history_card, visual,
    };
    use clipboard_core::History;

    #[test]
    fn a_note_replaces_file_names_and_a_matching_excerpt_shares_thumbnail_height() {
        let dir = tempfile::tempdir().unwrap();
        let db = History::open(dir.path().join("clipboard.db")).unwrap();
        let mut item = db
            .item(db.capture("source word").unwrap().unwrap())
            .unwrap();
        item.content_type = "files".into();
        item.file_paths = Some(r#"["dir/a", "dir/b", "dir/c", "dir/d"]"#.into());
        let (title, count) = row_title(&item, LanguagePreference::English);
        assert_eq!((title.as_ref(), count), ("a, b, c…", 4));
        item.note = Some("  title\nsecond\nthird  ".into());
        let (title, count) = row_title(&item, LanguagePreference::Chinese);
        assert_eq!((title.as_ref(), count), ("title\nsecond\nthird", 4));
        let line = visual::PREVIEW_LINE_HEIGHT;
        let thumbnail = visual::thumbnail_size(CardDensity::Compact).1;
        assert_eq!(body_height(1, px(14.), thumbnail, true), thumbnail);
        assert!((body_height(3, px(14.), thumbnail, true) - 4. * line).abs() < 0.001);
        assert!((body_height(3, px(14.), thumbnail, false) - 3. * line).abs() < 0.001);
    }

    #[test]
    fn narrow_image_title_fits_below_the_corner_actions_without_growing_the_card() {
        let font = px(18.);
        let bar_width = px(106.);
        let thumbnail = visual::thumbnail_size(CardDensity::Compact);
        let mut row = super::MeasuredRow {
            width: px(120.),
            lines: 1,
            ..Default::default()
        };
        let narrow = row.fit_corner_bar(bar_width, font, true);
        let bar_bottom = px(visual::CONTROL_HEIGHT_COMPACT - visual::SPACE_1);
        assert!(narrow.top >= bar_bottom);
        assert!(narrow.top + font * visual::COPY_LINE_HEIGHT <= px(thumbnail.1));
        assert_eq!(narrow.lines, 1);
        row.width = px(300.);
        let wide = row.fit_corner_bar(bar_width, font, true);
        assert_eq!(wide.top, px(0.));
        assert!(wide.right >= bar_width);
    }

    #[test]
    fn deep_hover_stays_on_the_rendered_row_after_a_scale_change() {
        let index = 2354;
        let mut offsets = Vec::new();
        for (scale, height) in [(1., 76.), (1.25, 76.), (2., 76.5)] {
            let mut rows = vec![gpui_kit::size(px(0.), px(76.4)); index + 1];
            super::align_history_rows(&mut rows, &mut offsets, scale);
            // The scrollbar leaves the first 20 logical pixels of this row clipped.
            let scroll = -(px(height) * index + px(20.));
            assert_eq!(offsets[index] + scroll, px(-20.));
            assert_eq!(offsets[index + 1] + scroll, px(height - 20.));
        }
    }

    #[test]
    fn scrolled_masonry_hover_is_clipped_to_the_card_in_its_own_column() {
        let mut layout = Layout::default();
        let heights = [100., 150., 120., 75.].map(|height| size(px(0.), px(height)));
        layout.rebuild(
            &heights,
            px(400.),
            CardDensity::Standard,
            HistoryLayoutMode::Masonry,
            2,
        );

        let source = visible_history_card(
            Some(&layout),
            &[0., 100., 250., 370., 445.].map(px),
            3,
            Bounds::new(point(px(16.), px(80.)), size(px(400.), px(85.))),
            point(px(0.), px(-165.)),
            px(4.),
            px(10.),
        );

        assert_eq!(
            source,
            Some(Bounds::new(
                point(px(220.), px(80.)),
                size(px(186.), px(50.))
            ))
        );
    }

    #[test]
    fn masonry_card_above_the_viewport_has_no_hover_source() {
        let mut layout = Layout::default();
        layout.rebuild(
            &[size(px(0.), px(80.)); 4],
            px(440.),
            CardDensity::Standard,
            HistoryLayoutMode::Masonry,
            3,
        );

        assert_eq!(
            visible_history_card(
                Some(&layout),
                &[0., 80., 160., 240., 320.].map(px),
                2,
                Bounds::new(point(px(0.), px(100.)), size(px(440.), px(60.))),
                point(px(0.), px(-90.)),
                px(4.),
                px(4.),
            ),
            None
        );
    }

    #[test]
    fn list_hover_excludes_inline_translation_and_the_trailing_inset() {
        let source = visible_history_card(
            None,
            &[0., 64., 144., 248.].map(px),
            2,
            Bounds::new(point(px(15.), px(60.)), size(px(380.), px(120.))),
            point(px(0.), px(-118.)),
            px(4.),
            px(54.),
        );

        assert_eq!(
            source,
            Some(Bounds::new(
                point(px(25.), px(90.)),
                size(px(360.), px(46.))
            ))
        );
    }

    #[test]
    fn pinned_thumbnail_leaves_only_the_visible_title_column() {
        let density = CardDensity::Spacious;
        let mut metrics = Metrics {
            scale_factor: 1.,
            width: visual::history_body_width(px(320.), density),
            pin_inset: px(15.),
            density,
            max_lines: 2,
            family: "".into(),
            font_size: px(18.),
            language: LanguagePreference::English,
        };
        let thumbnail = visual::thumbnail_size(density).0;
        let narrow = metrics.title_width(true, thumbnail);
        assert_eq!(
            narrow + px(15. + thumbnail + visual::SPACE_3),
            metrics.title_width(false, 0.)
        );
        metrics.width = visual::history_body_width(px(720.), density);
        assert_eq!(metrics.title_width(true, thumbnail) - narrow, px(400.));
    }
}
