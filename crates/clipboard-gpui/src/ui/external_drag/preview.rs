use super::*;

pub(in crate::ui) struct DragPreview {
    pub(super) card: Option<CardDrag>,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.card.as_ref() {
            Some(CardDrag::History(drag)) => drag.render_card(cx),
            Some(CardDrag::Todo(drag)) => drag.render_card(cx),
            None => div().into_any_element(),
        }
    }
}

pub(super) async fn open(
    owner: &WeakEntity<ClipboardView>,
    drag: &CardDrag,
    display_id: Option<DisplayId>,
    token: u64,
    cx: &mut AsyncApp,
) -> anyhow::Result<Option<isize>> {
    if let Some(popup) = owner.read_with(cx, |this, _| this.drag_preview_window)?
        && let Ok(hwnd) = popup.update(cx, |preview, window, cx| {
            preview.card = Some(drag.clone());
            cx.notify();
            native_window::window_id(window)
        })
    {
        return hwnd
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("Drag preview handle unavailable"));
    }
    let card = drag.clone();
    let popup = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    drag.size(),
                ))),
                display_id,
                titlebar: None,
                kind: WindowKind::PopUp,
                focus: false,
                show: false,
                inactive_frame_interval: None,
                is_movable: false,
                is_resizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                app_id: Some("com.aslant.ElegantClipboard.drag".into()),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| DragPreview { card: Some(card) }),
        )
        .await?;
    let Some(hwnd) = popup.update(cx, |_, window, _| native_window::window_id(window))? else {
        let _ = popup.update(cx, |_, window, _| window.remove_window());
        anyhow::bail!("Drag preview handle unavailable");
    };
    let accepted = owner.update(cx, |this, _| {
        if this
            .external_drag
            .as_ref()
            .is_none_or(|session| session.token != token)
        {
            return false;
        }
        this.drag_preview_window = Some(popup);
        true
    });
    if !matches!(accepted, Ok(true)) {
        let _ = popup.update(cx, |_, window, _| window.remove_window());
        return Ok(None);
    }
    Ok(Some(hwnd))
}
