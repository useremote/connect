//! All Kumo components. Each builder implements [`Component`](crate::node::Component)
//! and renders to a [`Node`](crate::node::Node) tree.

mod action;
mod display;
mod input;
mod overlay;
mod navigation;
mod data;
mod charts;

pub use action::*;
pub use display::*;
pub use input::*;
pub use overlay::*;
pub use navigation::*;
pub use data::*;
pub use charts::*;

/// Kumo's shared size scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Size {
    Xs,
    Sm,
    #[default]
    Base,
    Lg,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Xs, Size::Sm, Size::Base, Size::Lg];
    pub fn name(self) -> &'static str {
        match self {
            Size::Xs => "xs",
            Size::Sm => "sm",
            Size::Base => "base",
            Size::Lg => "lg",
        }
    }
}
