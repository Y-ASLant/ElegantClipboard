use super::*;
use clipboard_platform::update::{ReleaseNote, bundled_history};
use gpui_kit::component::{
    tag::Tag,
    text::{TextView, TextViewState, TextViewStyle},
};
use std::sync::Arc;

struct Section {
    version: SharedString,
    date: SharedString,
    document: Option<Entity<TextViewState>>,
    deferred: bool,
}

impl Section {
    fn new(entry: &ReleaseNote, cx: &mut App) -> Self {
        Self {
            version: entry.version.clone().into(),
            date: entry.date.clone().into(),
            deferred: false,
            document: (!entry.body.is_empty())
                .then(|| cx.new(|cx| TextViewState::markdown(&entry.body, cx))),
        }
    }

    fn selected(&self, cx: &App) -> bool {
        self.document.as_ref().is_some_and(|document| {
            let state = document.read(cx);
            state.is_selecting() || state.selected_source_range().is_some()
        })
    }

    fn header(&self, tag: Option<Tag>, cx: &App) -> Div {
        let mono = cx.theme().mono_font_family.clone();
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .font_family(mono.clone())
                    .child(self.version.clone()),
            )
            .children(tag)
            .child(div().flex_1())
            .child(
                div()
                    .text_sm()
                    .font_family(mono)
                    .text_color(cx.theme().muted_foreground)
                    .child(self.date.clone()),
            )
    }
}

pub(super) struct ReleaseHistory {
    source: Arc<[ReleaseNote]>,
    sections: Vec<Section>,
    scroll: ScrollHandle,
    style: TextViewStyle,
    // The new item bounds only exist after layout. Consume the anchor once in prepaint.
    anchor: Rc<Cell<Option<(usize, Pixels)>>>,
}

impl ReleaseHistory {
    pub(super) fn new(source: Arc<[ReleaseNote]>, cx: &mut App) -> Self {
        let source = if source.is_empty() {
            bundled_history()
        } else {
            source
        };
        let sections = source.iter().map(|entry| Section::new(entry, cx)).collect();
        Self {
            source,
            sections,
            scroll: ScrollHandle::new(),
            style: TextViewStyle::default()
                .paragraph_gap(rems(0.65))
                .heading_font_size(|level, base| if level <= 2 { base * 1.12 } else { base }),
            anchor: Rc::default(),
        }
    }

    pub(super) fn sync(&mut self, source: Arc<[ReleaseNote]>, cx: &mut App) {
        if source.is_empty() || Arc::ptr_eq(&source, &self.source) {
            return;
        }
        let (top, offset) = self.scroll.logical_scroll_top();
        // At rest, show a newly available release. While reading, keep the same line in view.
        let reading = self.scroll.offset().y < px(0.)
            || self.sections.iter().any(|section| section.selected(cx));
        let anchor = self
            .sections
            .get(top)
            .filter(|_| reading)
            .and_then(|section| {
                source
                    .iter()
                    .position(|entry| entry.version == section.version.as_str())
                    .map(|ix| (ix, offset))
            });
        self.anchor.set(anchor);
        let mut old: HashMap<_, _> = self
            .source
            .iter()
            .zip(self.sections.drain(..))
            .map(|(entry, section)| (entry.version.as_str(), (&entry.body, section)))
            .collect();
        self.sections.extend(source.iter().map(|entry| {
            let Some((old_body, mut section)) = old.remove(entry.version.as_str()) else {
                return Section::new(entry, cx);
            };
            if section.date.as_str() != entry.date {
                section.date = entry.date.clone().into();
            }
            if section.deferred || old_body != &entry.body {
                if !section.selected(cx) {
                    return Section::new(entry, cx);
                }
                // Reconcile an edited release on a later check, not during a selection.
                section.deferred = true;
            }
            section
        }));
        self.source = source;
    }

    fn scroll_to(&self, y: Pixels, cx: &mut Context<UpdateWindow>) {
        self.anchor.set(None);
        let offset = self.scroll.offset();
        let y = y.clamp(-self.scroll.max_offset().y, px(0.));
        if offset.y != y {
            self.scroll.set_offset(point(offset.x, y));
            cx.notify();
        }
    }

    pub(super) fn home(&self, cx: &mut Context<UpdateWindow>) {
        self.scroll_to(px(0.), cx);
    }

    pub(super) fn end(&self, cx: &mut Context<UpdateWindow>) {
        self.scroll_to(-self.scroll.max_offset().y, cx);
    }

    pub(super) fn page(&self, direction: f32, cx: &mut Context<UpdateWindow>) {
        let page = smooth_scroll::page_step(self.scroll.bounds().size.height);
        self.scroll_to(self.scroll.offset().y - page * direction, cx);
    }

    pub(super) fn render(
        &self,
        language: LanguagePreference,
        latest: Option<&str>,
        previous: Option<&str>,
        cx: &App,
    ) -> Div {
        let mut viewport = div().relative().w_full().flex_1().min_h_0();
        if let Some((ix, _)) = self.anchor.get()
            && self.sections[..ix].iter().all(|section| {
                section
                    .document
                    .as_ref()
                    .is_none_or(|doc| !doc.read(cx).is_parsing())
            })
        {
            let anchor = self.anchor.clone();
            let scroll = self.scroll.clone();
            viewport = viewport.on_children_prepainted(move |_, window, _| {
                if let Some((ix, offset)) = anchor.take()
                    && let Some(item) = scroll.bounds_for_item(ix)
                {
                    let y = (scroll.bounds().top() + offset - item.top())
                        .clamp(-scroll.max_offset().y, px(0.));
                    if scroll.offset().y != y {
                        scroll.set_offset(point(px(0.), y));
                        window.request_animation_frame();
                    }
                }
            });
        }
        let entries = self.sections.iter().enumerate().map(|(ix, section)| {
            let version = section.version.as_str();
            let tag = if Some(version) == latest {
                Some(Tag::primary().small().child(tr(language, "新版本", "New")))
            } else if version == env!("CARGO_PKG_VERSION") {
                Some(
                    Tag::secondary()
                        .small()
                        .child(tr(language, "当前版本", "Current")),
                )
            } else if Some(version) == previous {
                Some(Tag::secondary().outline().small().child(tr(
                    language,
                    "升级前版本",
                    "Previously installed",
                )))
            } else {
                None
            };
            let mut body = v_flex()
                .w_full()
                .gap_3()
                .py_5()
                .child(section.header(tag, cx));
            body = if let Some(document) = &section.document {
                body.child(
                    TextView::new(document)
                        .w_full()
                        .text_sm()
                        .line_height(relative(1.8))
                        .style(self.style.clone())
                        .scrollable(false)
                        .selectable(true)
                        // Only project links are actionable; never fetch embedded images.
                        .link(|link, _| {
                            link.url
                                .starts_with("https://github.com/Y-ASLant/ElegantClipboard/")
                                .then(|| link.clone())
                        })
                        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None))),
                )
            } else {
                body.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(
                            language,
                            "请在发布页查看完整说明。",
                            "See GitHub Releases for details.",
                        )),
                )
            };
            div()
                .id(section.version.clone())
                .w_full()
                .flex_none()
                .px_6()
                .child(body.when(ix + 1 < self.sections.len(), |body| {
                    body.border_b_1().border_color(cx.theme().border)
                }))
        });
        viewport
            .child(
                v_flex()
                    .id("update-history")
                    .size_full()
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .children(entries),
            )
            .vertical_scrollbar(&self.scroll)
    }
}
