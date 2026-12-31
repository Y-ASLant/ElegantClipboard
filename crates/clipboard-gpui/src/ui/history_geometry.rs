use super::presentation::content_type_label;
use super::row_actions::ActionPosition;
use super::*;
use clipboard_core::preferences::HistoryLayoutMode;
use std::borrow::Cow;

/// The virtual list and the card must lay out the very same title. In particular,
/// a multi-file row displays names, not the count stored in `preview`.
fn row_title<'a>(
    item: &'a DbClipboardItem,
    language: LanguagePreference,
    search: &str,
    display: DisplayPreference,
    image_file: bool,
) -> (Cow<'a, str>, usize) {
    if item.content_type == "image" {
        let label = card_note::note_title(item).unwrap_or_else(|| {
            if display.show_content_type && !display.large_image {
                content_type_label(language, "image")
            } else {
                ""
            }
        });
        return (Cow::Borrowed(label), 0);
    }
    // Only hide a filename if the card actually has a preview. Broken files,
    // folders and multiple selections must remain identifiable.
    if image_file && !display.show_image_filename {
        return (Cow::Borrowed(card_note::note_title(item).unwrap_or("")), 1);
    }
    let paths = if item.content_type == "files" {
        clipboard_core::parse_file_paths_for_display(item.file_paths.as_deref())
    } else {
        Vec::new()
    };
    let count = paths.len();
    let title = if let Some(note) = card_note::note_title(item) {
        Cow::Borrowed(note)
    } else if count > 1
        && let Some(excerpt) = item.preview.as_deref()
        && clipboard_core::search::first_search_match(excerpt, search).is_some()
    {
        Cow::Borrowed(excerpt)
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

const LARGE_IMAGE_HEIGHT: f32 = 160.;

#[derive(Clone, Copy)]
pub(super) enum CardMedia {
    Image,
    File,
    Large(Option<(i64, i64)>),
}

impl CardMedia {
    pub(super) fn layout(self, available: Pixels, density: CardDensity) -> MediaLayout {
        match self {
            Self::Image => MediaLayout::new(available, density, true),
            Self::File => MediaLayout::new(available, density, false),
            Self::Large(dimensions) => {
                let width = f32::from(available);
                let height = dimensions
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .map_or(LARGE_IMAGE_HEIGHT, |(w, h)| width * h as f32 / w as f32);
                MediaLayout {
                    width,
                    height: height.clamp(visual::SPACE_6, LARGE_IMAGE_HEIGHT),
                    stacked: true,
                }
            }
        }
    }
}

/// Cards and drag previews must allocate the same space as the text shaper.
#[derive(Clone, Copy)]
pub(super) struct MediaLayout {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) stacked: bool,
}

impl MediaLayout {
    fn new(available: Pixels, density: CardDensity, image: bool) -> Self {
        let (width, height) = if image {
            visual::thumbnail_size(density)
        } else {
            (visual::FILE_THUMBNAIL_WIDTH, visual::FILE_THUMBNAIL_HEIGHT)
        };
        // Leave a readable title beside the thumbnail, or put it below.
        let beside = f32::from(available) - visual::SPACE_3 - visual::FILE_THUMBNAIL_WIDTH;
        let stacked = beside < visual::CONTROL_HEIGHT;
        let fitted = width.min(if stacked {
            f32::from(available)
        } else {
            beside
        });
        Self {
            width: fitted,
            height: (height * fitted / width).max(visual::SPACE_6),
            stacked,
        }
    }

    fn title_inset(self) -> Pixels {
        if self.stacked {
            px(0.)
        } else {
            px(self.width + visual::SPACE_3)
        }
    }
}

#[derive(Clone, PartialEq)]
struct Metrics {
    scale_factor: f32,
    width: Pixels,
    masonry: Option<history_masonry::Columns>,
    pin_inset: Pixels,
    extra_bottom_padding: f32,
    density: CardDensity,
    max_lines: u8,
    large_image: bool,
    show_image_filename: bool,
    show_content_type: bool,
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
        let viewport_width = window.viewport_size().width;
        let masonry = (display.layout_mode == HistoryLayoutMode::Masonry).then(|| {
            history_masonry::Columns::new(viewport_width, density, display.masonry_columns)
        });
        let width = masonry.map_or_else(
            || visual::history_body_width(viewport_width, density),
            |columns| visual::history_card_body_width(columns.card_width, density),
        );
        Self {
            scale_factor: window.scale_factor(),
            width,
            masonry,
            extra_bottom_padding: ActionPosition::new(display, width).extra_bottom_padding(),
            pin_inset: (drag_visual::pin_marker_clearance(display.pin_marker_style, cx)
                - px(visual::card_padding(density)))
            .max(px(0.)),
            density,
            max_lines: display.card_max_lines,
            large_image: display.large_image,
            show_image_filename: display.show_image_filename,
            show_content_type: display.show_content_type,
            family: font.family.clone(),
            font_size: font.size,
            language,
        }
    }

    fn content(&self, pinned: bool, media: Option<CardMedia>) -> (Pixels, Option<MediaLayout>) {
        let width = if pinned {
            (self.width - self.pin_inset).max(px(1.))
        } else {
            self.width
        };
        let media = media.map(|kind| kind.layout(width, self.density));
        (
            width - media.map_or(px(0.), MediaLayout::title_inset),
            media,
        )
    }

    fn row_height(&self, body: f32) -> Pixels {
        px(visual::row_height_for_body(
            self.density,
            body + self.extra_bottom_padding,
        ))
    }
}

#[derive(Default)]
pub(super) struct MeasuredRow {
    index: usize,
    pub title: SharedString,
    pub file_count: usize,
    pub media: Option<CardMedia>,
    width: Pixels,
    lines: u8,
    pub inline_height: Pixels,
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

    pub(super) fn body_width(&self) -> Pixels {
        self.metrics.width
    }

    pub(super) fn thumbnail_size(&self, image: bool) -> (f32, f32) {
        if self.metrics.large_image {
            // Reuse decoded pixels across small resize steps and pin changes.
            let width = f32::from(self.metrics.width);
            ((width / 32.).ceil() * 32., LARGE_IMAGE_HEIGHT)
        } else if image {
            visual::thumbnail_size(self.metrics.density)
        } else {
            (visual::FILE_THUMBNAIL_WIDTH, visual::FILE_THUMBNAIL_HEIGHT)
        }
    }

    /// Crossing the pin boundary can rewrap the title or stack its thumbnail.
    pub(super) fn height_after_pin(&self, item: &DbClipboardItem, pinned: bool) -> Pixels {
        let metrics = &self.metrics;
        let row = self.row(item.id);
        let (width, media) = metrics.content(pinned, row.media);
        let lines = if row.width == width {
            row.lines
        } else {
            wrapped_lines(
                &self.text,
                metrics,
                &row.title,
                width,
                metrics.max_lines,
                &self.search,
            )
        };
        let body = body_height(
            lines,
            metrics.font_size,
            media,
            card_note::matching_source(item, &self.search).is_some(),
        );
        snapped_height(
            metrics.row_height(body) + row.inline_height,
            metrics.scale_factor,
        )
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
    if text.is_empty() {
        return 0;
    }
    if limit == 1 {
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

fn body_height(lines: u8, font_size: Pixels, media: Option<MediaLayout>, has_match: bool) -> f32 {
    let text = f32::from(lines) * f32::from(font_size) * visual::COPY_LINE_HEIGHT
        + if has_match {
            visual::PREVIEW_LINE_HEIGHT
        } else {
            0.
        };
    match media {
        Some(media) if media.stacked && text > 0. => media.height + visual::SPACE_1 + text,
        Some(media) => media.height.max(text),
        None => text,
    }
}

/// VirtualList snaps each complete row before summing. Snapshot replies can run
/// without a Window, so match Window::pixel_snap (half pixels toward zero).
fn snapped_height(height: Pixels, scale_factor: f32) -> Pixels {
    px((f32::from(height) * scale_factor - 0.5).ceil() / scale_factor)
}

fn align_history_rows(
    sizes: &mut [gpui_kit::Size<Pixels>],
    offsets: &mut Vec<Pixels>,
    scale_factor: f32,
    layout: HistoryLayoutMode,
    density: CardDensity,
) {
    if layout == HistoryLayoutMode::List
        && let Some(last) = sizes.last_mut()
    {
        last.height += px(visual::last_row_extra(density));
    }
    offsets.clear();
    offsets.reserve(sizes.len() + 1);
    let mut top = px(0.);
    offsets.push(top);
    for row in sizes {
        row.height = snapped_height(row.height, scale_factor);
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

    pub(super) fn history_row_bottom(&self, index: usize) -> Pixels {
        if self.display.value.layout_mode == HistoryLayoutMode::List
            && index + 1 == self.history.items.len()
        {
            px(PAGE_PADDING)
        } else {
            px(visual::card_spacing(self.display.value.card_density))
        }
    }

    /// The hover source rectangle in logical window coordinates.
    pub(super) fn history_hover_bounds(&self, index: usize) -> Option<Bounds<Pixels>> {
        let item = self.history.items.get(index)?.as_ref()?;
        let density = self.display.value.card_density;
        let spacing = px(visual::card_spacing(density));
        let bottom = self.history_row_bottom(index);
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
        let gap = metrics.row_height(f32::from(line));
        let mut sizes = vec![size(px(0.), gap); items.len()];
        let favorite_only = self.history.favorite_only();
        for (index, item) in items.loaded() {
            let image_file = self
                .file_card_info
                .get(&item.id)
                .filter(|info| info.image_path.is_some());
            let row = layout.rows.entry(item.id).or_default();
            row.index = index;
            row.media = match item.content_type.as_str() {
                "image" if metrics.large_image => {
                    Some(CardMedia::Large(item.image_width.zip(item.image_height)))
                }
                "image" => Some(CardMedia::Image),
                "files" => Some(match image_file {
                    Some(info) if metrics.large_image => CardMedia::Large(info.image_dimensions),
                    _ => CardMedia::File,
                }),
                _ => None,
            };
            let (width, media) = metrics.content(item.pinned_in(favorite_only), row.media);
            let (title, count) = row_title(
                item,
                metrics.language,
                &layout.search,
                self.display.value,
                image_file.is_some(),
            );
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
                media,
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
            sizes[index].height = metrics.row_height(body) + row.inline_height;
        }
        layout.rows.retain(|id, row| {
            items
                .get(row.index)
                .and_then(Option::as_ref)
                .is_some_and(|item| item.id == *id)
        });
        align_history_rows(
            &mut sizes,
            &mut self.row_offsets,
            metrics.scale_factor,
            self.display.value.layout_mode,
            density,
        );
        if let Some(columns) = metrics.masonry {
            self.history_masonry.rebuild(&sizes, columns);
            self.masonry_drag_motion.invalidate_preview();
        } else {
            self.history_masonry = history_masonry::Layout::default();
        }
        self.row_sizes = Rc::new(sizes);
        self.drag_motion = DragMotionState::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Bounds, CardDensity, CardMedia, DisplayPreference, HistoryLayoutMode, LanguagePreference,
        MediaLayout, Metrics, body_height,
        history_masonry::{Columns, Layout},
        point, px, row_title, size, visible_history_card, visual,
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
        let display = DisplayPreference::default();
        let (title, count) = row_title(&item, LanguagePreference::English, "", display, false);
        assert_eq!((title.as_ref(), count), ("a, b, c…", 4));
        item.note = Some("  title\nsecond\nthird  ".into());
        let (title, count) = row_title(&item, LanguagePreference::Chinese, "", display, false);
        assert_eq!((title.as_ref(), count), ("title\nsecond\nthird", 4));
        let line = visual::PREVIEW_LINE_HEIGHT;
        let thumbnail = Some(MediaLayout::new(px(240.), CardDensity::Compact, true));
        assert_eq!(
            body_height(1, px(14.), thumbnail, true),
            visual::thumbnail_size(CardDensity::Compact).1
        );
        assert!((body_height(3, px(14.), thumbnail, true) - 4. * line).abs() < 0.001);
        assert!((body_height(3, px(14.), thumbnail, false) - 3. * line).abs() < 0.001);
    }

    #[test]
    fn pinyin_search_reveals_a_match_beyond_the_first_three_filenames() {
        let dir = tempfile::tempdir().unwrap();
        let db = History::open(dir.path().join("clipboard.db")).unwrap();
        let paths = ["a", "b", "c", "剪贴板.txt"].map(str::to_owned);
        db.capture_files(&paths, &dir.path().join("images"))
            .unwrap();
        let rows = db.list("jtb", 10, false).unwrap();
        let (title, count) = row_title(
            &rows[0],
            LanguagePreference::Chinese,
            "jtb",
            DisplayPreference::default(),
            false,
        );
        assert_eq!((title.as_ref(), count), ("剪贴板.txt", 4));
    }

    #[test]
    fn deep_hover_stays_on_the_rendered_row_after_a_scale_change() {
        let index = 2354;
        let mut offsets = Vec::new();
        for (scale, height) in [(1., 76.), (1.25, 76.), (2., 76.5)] {
            let mut rows = vec![gpui_kit::size(px(0.), px(76.4)); index + 2];
            super::align_history_rows(
                &mut rows,
                &mut offsets,
                scale,
                HistoryLayoutMode::List,
                CardDensity::Standard,
            );
            // The scrollbar leaves the first 20 logical pixels of this row clipped.
            let scroll = -(px(height) * index + px(20.));
            assert_eq!(offsets[index] + scroll, px(-20.));
            assert_eq!(offsets[index + 1] + scroll, px(height - 20.));
        }
    }

    #[test]
    fn moving_last_card_to_front_keeps_trailing_space_out_of_column_packing() {
        let density = CardDensity::Standard;
        let mut rows = [size(px(0.), px(76.4)); 4];
        super::align_history_rows(
            &mut rows,
            &mut Vec::new(),
            1.25,
            HistoryLayoutMode::Masonry,
            density,
        );
        let columns = Columns::new(px(320.), density, 2);
        let mut layout = Layout::default();
        layout.rebuild(&rows, columns);
        let movement = super::DragPlacement::new(3, 0, false).unwrap();
        let offsets: std::collections::HashMap<_, _> = layout
            .preview_offsets(movement, rows[3].height, 4)
            .collect();
        for (position, index) in [3, 0, 1, 2].into_iter().enumerate() {
            let delta = offsets[&index];
            assert_eq!(
                layout.origin(index).unwrap() + point(px(delta.x), px(delta.y)),
                layout.origin(position).unwrap()
            );
        }
        assert_eq!(
            layout.total_height(),
            rows[0].height * 2. + px(visual::last_row_extra(density))
        );
    }

    #[test]
    fn large_images_fit_the_card_and_only_captions_add_a_text_row() {
        let density = CardDensity::Standard;
        let wide = CardMedia::Large(Some((1200, 300))).layout(px(360.), density);
        assert_eq!((wide.width, wide.height), (360., 90.));
        assert_eq!(body_height(0, px(15.), Some(wide), false), wide.height);
        assert_eq!(
            body_height(1, px(15.), Some(wide), false),
            wide.height + visual::SPACE_1 + 15. * visual::COPY_LINE_HEIGHT
        );
        let portrait = CardMedia::Large(Some((100, 800))).layout(px(110.), density);
        assert_eq!((portrait.width, portrait.height), (110., 160.));
    }

    #[test]
    fn hidden_image_names_preserve_notes_and_missing_file_identity() {
        let directory = tempfile::tempdir().unwrap();
        let history = History::open(directory.path().join("clipboard.db")).unwrap();
        let paths = ["photo.png".to_owned()];
        let id = history
            .capture_files(&paths, &directory.path().join("images"))
            .unwrap();
        let mut item = history.item(id).unwrap();
        let display = DisplayPreference {
            show_image_filename: false,
            ..Default::default()
        };
        let language = LanguagePreference::English;
        assert!(row_title(&item, language, "", display, true).0.is_empty());
        assert_eq!(
            row_title(&item, language, "", display, false).0,
            "photo.png"
        );
        item.note = Some("Receipt".into());
        assert_eq!(row_title(&item, language, "", display, true).0, "Receipt");
    }

    #[test]
    fn narrow_pinned_media_keeps_a_title_and_accounts_for_both_rows() {
        let density = CardDensity::Spacious;
        for viewport in [320., 420.] {
            let card = Columns::new(px(viewport), density, 3).card_width;
            let available = visual::history_card_body_width(card, density) - px(23.);
            for image in [true, false] {
                let media = MediaLayout::new(available, density, image);
                assert!(px(media.width) <= available);
                assert!(media.stacked);
                assert!(
                    body_height(1, px(18.), Some(media), false)
                        >= media.height + visual::SPACE_1 + 18. * visual::COPY_LINE_HEIGHT
                );
            }
        }
    }

    #[test]
    fn scrolled_masonry_hover_is_clipped_to_the_card_in_its_own_column() {
        let mut layout = Layout::default();
        let heights = [100., 150., 120., 75.].map(|height| size(px(0.), px(height)));
        layout.rebuild(&heights, Columns::new(px(400.), CardDensity::Standard, 2));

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
            Columns::new(px(440.), CardDensity::Standard, 3),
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
            masonry: None,
            pin_inset: px(15.),
            extra_bottom_padding: 0.,
            density,
            max_lines: 2,
            large_image: false,
            show_image_filename: true,
            show_content_type: true,
            family: "".into(),
            font_size: px(18.),
            language: LanguagePreference::English,
        };
        let thumbnail = visual::thumbnail_size(density).0;
        let narrow = metrics.content(true, Some(CardMedia::Image)).0;
        assert_eq!(
            narrow + px(15. + thumbnail + visual::SPACE_3),
            metrics.content(false, None).0
        );
        metrics.width = visual::history_body_width(px(720.), density);
        assert_eq!(
            metrics.content(true, Some(CardMedia::Image)).0 - narrow,
            px(400.)
        );
        let large = Some(CardMedia::Large(Some((800, 200))));
        let (width, media) = metrics.content(true, large);
        assert_eq!(width, metrics.width - metrics.pin_inset);
        assert_eq!(media.unwrap().width, f32::from(width));
    }
}
