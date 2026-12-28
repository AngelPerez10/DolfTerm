//! What the agent may do without asking.

/// The modes of the Permissions selector.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Permissions {
    /// It asks before changing anything that the user's own settings do not allow already.
    #[default]
    Ask,
    /// What the user set in the agent itself.
    Settings,
    /// Everything. Only when the user picks it, each time: it is never remembered (S28).
    Full,
}

impl Permissions {
    /// In the order of the menu.
    pub const ALL: [Permissions; 3] = [Permissions::Ask, Permissions::Settings, Permissions::Full];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Permissions::Ask => "Ask before changes",
            Permissions::Settings => "Agent settings",
            Permissions::Full => "Full access",
        }
    }
}
