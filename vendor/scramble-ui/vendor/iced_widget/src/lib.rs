//! The buttons, lists, text boxes and other parts Cove's windows are made of.
pub use iced_renderer as renderer;
pub use iced_renderer::core;
pub use iced_renderer::graphics;

pub use core::widget::Id;

mod action;
mod column;
mod mouse_area;
mod pin;
mod responsive;
mod stack;
mod themer;

pub mod button;
pub mod checkbox;
pub mod container;
pub mod row;
pub mod rule;
pub mod scrollable;
pub mod sensor;
pub mod slider;
pub mod space;
pub mod table;
pub mod text;
pub mod text_editor;
pub mod text_input;
pub mod toggler;
pub mod tooltip;

/// Empty, but iced names it.
pub mod overlay {}

mod helpers;

pub use helpers::*;

mod lazy;

pub use crate::lazy::{Lazy, lazy};

pub use button::Button;
pub use checkbox::Checkbox;
pub use column::Column;
pub use container::Container;
pub use mouse_area::MouseArea;
pub use pin::Pin;
pub use responsive::Responsive;
pub use row::Row;
pub use rule::Rule;
pub use scrollable::Scrollable;
pub use sensor::Sensor;
pub use slider::Slider;
pub use space::Space;
pub use stack::Stack;
pub use text::Text;
pub use text_editor::TextEditor;
pub use text_input::TextInput;
pub use themer::Themer;
pub use toggler::Toggler;
pub use tooltip::Tooltip;

pub mod image;

pub use image::Image;

pub mod canvas;

pub use canvas::Canvas;

pub mod markdown;

pub use crate::core::theme::{self, Theme};
pub use action::Action;
pub use renderer::Renderer;
