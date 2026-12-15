//! Temporary `gpui-kit` 0.13 facade forwarding to the real GPUI Kit 1.0 crate.
//!
//! `gpui-kit-markdown-editor` 0.6.0 accepts only `gpui-kit` 0.13.x, while the
//! application uses the real `gpui-kit` 1.0. Both facades resolve to the same
//! underlying GPUI Kit crate, so the editor and application share one set of
//! GPUI types and feature selection. Remove this package once the editor
//! release supports `gpui-kit` 1.0.

pub use gpui_kit_v1::*;
