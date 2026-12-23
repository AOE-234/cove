//! What both of Cove's renderers share: text, shapes, pictures and layers.
mod settings;
mod viewport;

pub mod afterimage;
pub mod cache;
pub mod color;
pub mod compositor;
pub mod damage;
pub mod error;
pub mod geometry;
pub mod gradient;
pub mod image;
pub mod layer;
pub mod mesh;
pub mod shell;
pub mod text;

pub use cache::Cache;
pub use compositor::Compositor;
pub use error::Error;
pub use gradient::Gradient;
pub use image::Image;
pub use layer::Layer;
pub use mesh::Mesh;
pub use settings::Settings;
pub use shell::Shell;
pub use text::Text;
pub use viewport::Viewport;

pub use iced_core as core;
pub use iced_futures as futures;
