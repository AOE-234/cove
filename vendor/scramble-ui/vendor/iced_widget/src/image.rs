//! Images display raster graphics in different formats (PNG, JPG, etc.).
use crate::core::border;
use crate::core::image;
use crate::core::layout;
use crate::core::mouse;
use crate::core::renderer;
use crate::core::widget::Tree;
use crate::core::{
    ContentFit, Element, Layout, Length, Point, Rectangle, Size, Widget,
};

pub use image::{FilterMethod, Handle};

/// A frame that displays an image while keeping aspect ratio.
pub struct Image<Handle = image::Handle> {
    handle: Handle,
    width: Length,
    height: Length,
    border_radius: border::Radius,
    content_fit: ContentFit,
    opacity: f32,
}

impl<Handle> Image<Handle> {
    /// Creates a new [`Image`].
    pub fn new(handle: impl Into<Handle>) -> Self {
        Image {
            handle: handle.into(),
            width: Length::Shrink,
            height: Length::Shrink,
            border_radius: border::Radius::default(),
            content_fit: ContentFit::default(),
            opacity: 1.0,
        }
    }

    /// Sets the width of the [`Image`] boundaries.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the height of the [`Image`] boundaries.
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Sets the [`ContentFit`] of the [`Image`].
    ///
    /// Defaults to [`ContentFit::Contain`]
    pub fn content_fit(mut self, content_fit: ContentFit) -> Self {
        self.content_fit = content_fit;
        self
    }

    /// Sets the opacity of the [`Image`].
    ///
    /// It should be in the [0.0, 1.0] range—`0.0` meaning completely transparent,
    /// and `1.0` meaning completely opaque.
    pub fn opacity(mut self, opacity: impl Into<f32>) -> Self {
        self.opacity = opacity.into();
        self
    }

    /// Sets the [`border::Radius`] of the [`Image`].
    ///
    /// Currently, it will only be applied around the rectangular bounding box
    /// of the [`Image`].
    pub fn border_radius(
        mut self,
        border_radius: impl Into<border::Radius>,
    ) -> Self {
        self.border_radius = border_radius.into();
        self
    }
}

/// How large an image is by itself; nothing if it cannot be read.
fn measure<Renderer, Handle>(renderer: &Renderer, handle: &Handle) -> Size
where
    Renderer: image::Renderer<Handle = Handle>,
{
    let Size { width, height } =
        renderer.measure_image(handle).unwrap_or_default();

    Size::new(width as f32, height as f32)
}

/// Draws an [`Image`]
pub fn draw<Renderer, Handle>(
    renderer: &mut Renderer,
    layout: Layout<'_>,
    handle: &Handle,
    border_radius: border::Radius,
    content_fit: ContentFit,
    opacity: f32,
) where
    Renderer: image::Renderer<Handle = Handle>,
    Handle: Clone,
{
    let bounds = layout.bounds();
    let size = measure(renderer, handle);

    if size.width == 0.0 || size.height == 0.0 {
        return;
    }

    let size = content_fit.fit(size, bounds.size());
    let position = match content_fit {
        ContentFit::None => bounds.position(),
        _ => Point::new(
            bounds.center_x() - size.width / 2.0,
            bounds.center_y() - size.height / 2.0,
        ),
    };

    renderer.draw_image(
        image::Image {
            handle: handle.clone(),
            border_radius,
            filter_method: FilterMethod::default(),
            rotation: 0.0.into(),
            opacity,
            snap: true,
        },
        Rectangle::new(position, size),
        bounds,
    );
}

impl<Message, Theme, Renderer, Handle> Widget<Message, Theme, Renderer>
    for Image<Handle>
where
    Renderer: image::Renderer<Handle = Handle>,
    Handle: Clone,
{
    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = measure(renderer, &self.handle);

        // The size to be available to the widget prior to `Shrink`ing
        let bounds = limits.resolve(self.width, self.height, size);

        // The size of the image when fit to the bounds above
        let full_size = self.content_fit.fit(size, bounds);

        // Shrink the widget to fit the resized image, if requested
        layout::Node::new(Size {
            width: match self.width {
                Length::Shrink => f32::min(bounds.width, full_size.width),
                _ => bounds.width,
            },
            height: match self.height {
                Length::Shrink => f32::min(bounds.height, full_size.height),
                _ => bounds.height,
            },
        })
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        draw(
            renderer,
            layout,
            &self.handle,
            self.border_radius,
            self.content_fit,
            self.opacity,
        );
    }
}

impl<'a, Message, Theme, Renderer, Handle> From<Image<Handle>>
    for Element<'a, Message, Theme, Renderer>
where
    Renderer: image::Renderer<Handle = Handle>,
    Handle: Clone + 'a,
{
    fn from(image: Image<Handle>) -> Element<'a, Message, Theme, Renderer> {
        Element::new(image)
    }
}
