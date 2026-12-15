use gpui_kit::component::tab::TabBar;
use gpui_kit::*;

// Kit's medium and large rails are 2 and 2.25 rem high. At 16 px per rem,
// their indicators are 24 and 28 px high, matching the 4 px horizontal inset.
pub(crate) const REM: Pixels = px(16.);

pub(crate) fn render(bar: TabBar) -> AnyElement {
    SegmentedBar(bar.segmented().into_any_element()).into_any_element()
}

// Kit sets the tab's own text size when it renders, so size the label itself.
pub(crate) fn label(text: &'static str, font_size: Pixels) -> Div {
    div().min_w_0().truncate().text_size(font_size).child(text)
}

// Keep the Kit layout, hit testing and painting on the same local scale.
struct SegmentedBar(AnyElement);

impl Element for SegmentedBar {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout = window.with_rem_size(Some(REM), |window| self.0.request_layout(window, cx));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(REM), |window| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(REM), |window| self.0.paint(window, cx));
    }
}
