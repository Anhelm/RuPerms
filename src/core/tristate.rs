//! Permission value tristate.

/// A permission entry's value. `Unset` entries are never stored: setting a
/// node to `unset` removes the entry (LuckPerms' "undefined" behaviour).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tristate {
    /// Granted.
    True,
    /// Denied.
    False,
}

impl Tristate {
    /// Whether the entry decides anything (always true for stored values).
    pub fn is_set(self) -> bool {
        true
    }

    /// From a Boolean.
    pub fn from_bool(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }

    /// As a Boolean.
    pub fn as_bool(self) -> bool {
        matches!(self, Self::True)
    }

    /// The text a command echo shows.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::True => "true",
            Self::False => "false",
        }
    }
}
