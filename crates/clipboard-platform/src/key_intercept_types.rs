/// Which keys a visible but nonactive history panel receives.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum PanelKeyboardScope {
    #[default]
    Full,
    Navigation,
    Search,
}
