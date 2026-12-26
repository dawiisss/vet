use std::fmt;

macro_rules! define_id {
    ($name:ident, $prefix:literal) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        impl $name {
            pub const fn new(raw: u64) -> Self {
                Self(raw)
            }

            pub const fn raw(self) -> u64 {
                self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", $prefix, self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}-{}", $prefix, self.0)
            }
        }
    };
}

define_id!(WindowId, "win");
define_id!(TabId, "tab");
define_id!(PaneId, "pane");
define_id!(SessionId, "sess");
define_id!(DocumentId, "doc");
define_id!(TransferId, "xfer");

/// Monotonically increasing revision counter for documents and ordered saves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(u64);

impl Revision {
    pub const ZERO: Self = Self(0);

    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Monotonic generator for runtime handles within one application process.
#[derive(Debug, Default)]
pub struct IdGen {
    next: u64,
}

impl IdGen {
    pub const fn new() -> Self {
        Self { next: 0 }
    }

    fn take(&mut self) -> u64 {
        self.next = self.next.checked_add(1).expect("ID space exhausted");
        self.next
    }

    pub fn window(&mut self) -> WindowId {
        WindowId(self.take())
    }

    pub fn tab(&mut self) -> TabId {
        TabId(self.take())
    }

    pub fn pane(&mut self) -> PaneId {
        PaneId(self.take())
    }

    pub fn session(&mut self) -> SessionId {
        SessionId(self.take())
    }

    pub fn document(&mut self) -> DocumentId {
        DocumentId(self.take())
    }

    pub fn transfer(&mut self) -> TransferId {
        TransferId(self.take())
    }
}
