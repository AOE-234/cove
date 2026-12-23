//! Connect a window with a renderer.
use crate::core::Color;
use crate::graphics::color;
use crate::graphics::compositor;
use crate::graphics::error;
use crate::graphics::{self, Shell, Viewport};
use crate::{Engine, Renderer};

/// What every window is drawn in: blue first, a byte for each color.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// Draws windows with DirectX.
pub struct Compositor {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    engine: Engine,
    settings: graphics::Settings,
}

/// What a window's pictures are drawn on.
#[derive(Debug)]
pub struct Surface {
    raw: wgpu::Surface<'static>,
    /// The window, for [`prev_windows::pacing`].
    window: usize,
    /// What shows beside the last picture while the window grows.
    background: Option<Color>,
}

impl Drop for Surface {
    fn drop(&mut self) {
        prev_windows::pacing::forget(self.window);
    }
}

/// A compositor error.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// Nothing there can draw in the window.
    #[error("no adapter was found: {0}")]
    NoAdapterFound(#[from] wgpu::RequestAdapterError),
    /// No device request succeeded.
    #[error("no device request succeeded: {0}")]
    RequestDeviceFailed(#[from] wgpu::RequestDeviceError),
}

impl From<Error> for graphics::Error {
    fn from(error: Error) -> Self {
        Self::GraphicsAdapterNotFound {
            backend: "wgpu",
            reason: error::Reason::RequestFailed(error.to_string()),
        }
    }
}

impl Compositor {
    /// Chooses the graphics card, and makes all it draws with.
    async fn request<W: compositor::Window>(
        settings: graphics::Settings,
        compatible_window: Option<W>,
        shell: Shell,
    ) -> Result<Self, Error> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            flags: wgpu::InstanceFlags::empty(),
            ..Default::default()
        });

        prev_windows::trace::mark("graphics library");

        let compatible_surface = compatible_window
            .and_then(|window| instance.create_surface(window).ok());

        // Windows can always draw without a graphics card, and does when the
        // one there is too old or its driver is being changed.
        let made = Self::with(
            &instance,
            wgpu::RequestAdapterOptions {
                // Windows names the graphics card of the main display first,
                // or the one its settings choose for this app. Any other
                // would copy each picture across, a frame later.
                power_preference: wgpu::PowerPreference::None,
                // With a surface, wgpu looks no further than the first card.
                compatible_surface: compatible_surface.as_ref(),
                force_fallback_adapter: false,
            },
            settings,
            shell.clone(),
        )
        .await;

        match made {
            Err(error) => {
                log::warn!("Drawing without the graphics card: {error}");

                Self::with(
                    &instance,
                    wgpu::RequestAdapterOptions {
                        force_fallback_adapter: true,
                        ..Default::default()
                    },
                    settings,
                    shell,
                )
                .await
            }
            made => made,
        }
    }

    async fn with(
        instance: &wgpu::Instance,
        options: wgpu::RequestAdapterOptions<'_, '_>,
        settings: graphics::Settings,
        shell: Shell,
    ) -> Result<Self, Error> {
        let adapter = instance.request_adapter(&options).await?;

        prev_windows::trace::mark("graphics card chosen");

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("iced_wgpu::window::compositor device descriptor"),
                required_features: wgpu::Features::empty(),
                required_limits: crate::LIMITS,
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            })
            .await?;

        #[allow(unsafe_code)]
        // SAFETY: a COM object is the address it is at, read while the
        // device is here. `draws_with` keeps a use of its own.
        unsafe {
            if let Some(device) = device.as_hal::<wgpu::hal::api::Dx12>() {
                let raw = std::ptr::from_ref(device.raw_device());
                prev_windows::graphics::draws_with(
                    raw.cast::<*mut std::ffi::c_void>().read(),
                );
            }
        }
        prev_windows::trace::mark("graphics card ready");

        let engine = Engine::new(device, queue, FORMAT, shell);
        prev_windows::trace::mark("shaders ready");

        Ok(Compositor {
            instance: instance.clone(),
            adapter,
            engine,
            settings,
        })
    }
}

/// wgpu unloads DirectX once it is done with it. Letting go of the device
/// after that ends the program.
impl Drop for Compositor {
    fn drop(&mut self) {
        prev_windows::graphics::done();
    }
}

/// What [`get_ready`] makes.
static EARLY: std::sync::Mutex<
    Option<std::thread::JoinHandle<Result<Compositor, Error>>>,
> = std::sync::Mutex::new(None);

/// Starts the graphics card, and makes all it draws with, on a thread of its
/// own, while the program gets its first window ready.
pub fn get_ready() {
    let settings = graphics::Settings::from(crate::core::Settings::default());
    // Any window will do to ask with; nothing is drawn in this one.
    let window = prev_windows::window::Owner::desktop();
    let early = std::thread::Builder::new()
        .name("prev-graphics".into())
        .spawn(move || {
            let made = Compositor::request(settings, window, Shell::headless());
            futures::executor::block_on(made)
        });
    *EARLY.lock().expect("Lock early compositor") = early.ok();
}

/// Takes what [`get_ready`] made, or makes it now.
async fn new<W: compositor::Window>(
    settings: graphics::Settings,
    compatible_window: W,
    shell: Shell,
) -> Result<Compositor, Error> {
    prev_windows::trace::mark("graphics asked for");
    let early = EARLY.lock().expect("Lock early compositor").take();
    if let Some(Ok(Ok(mut made))) = early.map(|early| early.join()) {
        made.settings = settings;
        made.engine.shell = shell;
        return Ok(made);
    }
    Compositor::request(settings, Some(compatible_window), shell).await
}

fn present(
    renderer: &mut Renderer,
    surface: &mut Surface,
    viewport: &Viewport,
    background_color: Color,
) -> Result<(), compositor::SurfaceError> {
    if surface.background != Some(background_color) {
        surface.background = Some(background_color);
        let color = color::pack(background_color).components();
        #[allow(unsafe_code)]
        // SAFETY: only sets a colour, while the surface is here.
        if let Some(raw) =
            unsafe { surface.raw.as_hal::<wgpu::hal::api::Dx12>() }
        {
            raw.set_background(color);
        }
    }
    let frame = match surface.raw.get_current_texture() {
        Ok(frame) => frame,
        Err(_) if prev_windows::graphics::lost() => {
            return Err(compositor::SurfaceError::Lost);
        }
        Err(error) => {
            return Err(match error {
                wgpu::SurfaceError::Timeout => {
                    compositor::SurfaceError::Timeout
                }
                wgpu::SurfaceError::Outdated => {
                    compositor::SurfaceError::Outdated
                }
                wgpu::SurfaceError::Lost => compositor::SurfaceError::Lost,
                wgpu::SurfaceError::OutOfMemory => {
                    compositor::SurfaceError::OutOfMemory
                }
                wgpu::SurfaceError::Other => compositor::SurfaceError::Other,
            });
        }
    };

    let view = frame
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());

    renderer.present(background_color, &view, viewport);

    if prev_windows::graphics::lost() {
        // Handing it back would end the program too.
        std::mem::forget(frame);
        return Err(compositor::SurfaceError::Lost);
    }
    // wgpu ends the program when the card goes away right here. Only this
    // picture is lost: the next is drawn anew.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| frame.present()))
        .map_err(|_| compositor::SurfaceError::Lost)?;
    prev_windows::pacing::presented(surface.window);
    prev_windows::trace::picture();

    Ok(())
}

impl graphics::Compositor for Compositor {
    type Renderer = Renderer;
    type Surface = Surface;

    async fn with_backend(
        settings: graphics::Settings,
        _display: impl compositor::Display,
        compatible_window: impl compositor::Window,
        shell: Shell,
        backend: Option<&str>,
    ) -> Result<Self, graphics::Error> {
        match backend {
            None | Some("wgpu") => {
                Ok(new(settings, compatible_window, shell).await?)
            }
            Some(backend) => Err(graphics::Error::GraphicsAdapterNotFound {
                backend: "wgpu",
                reason: error::Reason::DidNotMatch {
                    preferred_backend: backend.to_owned(),
                },
            }),
        }
    }

    fn create_renderer(&self) -> Self::Renderer {
        Renderer::new(
            self.engine.clone(),
            self.settings.default_font,
            self.settings.default_text_size,
        )
    }

    fn create_surface<W: compositor::Window>(
        &mut self,
        window: W,
        width: u32,
        height: u32,
    ) -> Self::Surface {
        let handle = match window.window_handle().map(|handle| handle.as_raw())
        {
            Ok(wgpu::rwh::RawWindowHandle::Win32(handle)) => {
                handle.hwnd.get() as usize
            }
            _ => 0,
        };
        let mut surface = Surface {
            raw: self
                .instance
                .create_surface(window)
                .expect("Create surface"),
            window: handle,
            background: None,
        };

        if width > 0 && height > 0 {
            self.configure_surface(&mut surface, width, height);
        }

        surface
    }

    fn configure_surface(
        &mut self,
        surface: &mut Self::Surface,
        width: u32,
        height: u32,
    ) {
        surface.raw.configure(
            &self.engine.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: FORMAT,
                present_mode: wgpu::PresentMode::Fifo,
                width,
                height,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: vec![],
                desired_maximum_frame_latency: 1,
            },
        );
        #[allow(unsafe_code)]
        // SAFETY: the handle is only copied, while the surface is here.
        unsafe {
            let free = surface
                .raw
                .as_hal::<wgpu::hal::api::Dx12>()
                .and_then(|surface| surface.waitable_handle());
            match free {
                Some(free) => {
                    let device = self.engine.device.clone();
                    prev_windows::pacing::surface(
                        surface.window,
                        free.0,
                        move || {
                            device
                                .poll(wgpu::PollType::Poll)
                                .is_ok_and(|status| !status.is_queue_empty())
                        },
                    );
                }
                None => prev_windows::pacing::forget(surface.window),
            }
        }
    }

    fn information(&self) -> compositor::Information {
        let information = self.adapter.get_info();

        compositor::Information {
            adapter: information.name,
            backend: format!("{:?}", information.backend),
        }
    }

    fn present(
        &mut self,
        renderer: &mut Self::Renderer,
        surface: &mut Self::Surface,
        viewport: &Viewport,
        background_color: Color,
        _on_pre_present: impl FnOnce(),
    ) -> Result<(), compositor::SurfaceError> {
        present(renderer, surface, viewport, background_color)
    }

    fn screenshot(
        &mut self,
        renderer: &mut Self::Renderer,
        viewport: &Viewport,
        background_color: Color,
    ) -> Vec<u8> {
        renderer.screenshot(viewport, background_color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::image::{Handle, Image};
    use crate::core::renderer::{Quad, Renderer as _};
    use crate::core::text::{self, Renderer as _};
    use crate::core::{
        Background, Border, Degrees, Font, Pixels, Point, Rectangle, Shadow,
        Size, Transformation, Vector, alignment, gradient,
        image::Renderer as _,
    };
    use crate::graphics::mesh::{Indexed, Mesh, Renderer as _, SolidVertex2D};

    const SIDE: f32 = 40.0;

    /// Everything Cove draws with, on the graphics card this computer has or
    /// on what Windows draws with instead. A kind of number or color the
    /// library below no longer knows ends Cove as it starts.
    #[test]
    fn one_of_everything_is_drawn() {
        let made = Compositor::request(
            graphics::Settings::from(crate::core::Settings::default()),
            None::<prev_windows::window::Owner>,
            Shell::headless(),
        );
        let compositor =
            futures::executor::block_on(made).expect("Start the graphics card");
        let mut renderer = Renderer::new(
            compositor.engine.clone(),
            Font::DEFAULT,
            Pixels(16.0),
        );

        let place = |column: u8| {
            Rectangle::new(
                Point::new(SIDE * f32::from(column), 0.0),
                Size::new(SIDE, SIDE),
            )
        };
        let red = Color::from_rgb8(200, 20, 30);
        let blue = [20, 40, 220, 255];

        renderer.fill_quad(
            Quad {
                bounds: place(0),
                border: Border {
                    color: Color::BLACK,
                    width: 2.0,
                    radius: 9.0.into(),
                },
                shadow: Shadow {
                    color: Color::BLACK,
                    offset: Vector::new(1.0, 1.0),
                    blur_radius: 3.0,
                },
                snap: true,
            },
            red,
        );
        renderer.fill_quad(
            Quad {
                bounds: place(1),
                ..Quad::default()
            },
            Background::from(
                gradient::Linear::new(Degrees(90.0))
                    .add_stop(0.0, Color::BLACK)
                    .add_stop(1.0, red),
            ),
        );
        renderer.draw_image(
            Image::new(Handle::from_rgba(2, 2, blue.repeat(4))),
            place(2),
            place(2),
        );
        renderer.draw_mesh(Mesh::Solid {
            buffers: Indexed {
                vertices: [(0.0, 0.0), (SIDE, 0.0), (SIDE, SIDE), (0.0, SIDE)]
                    .map(|(x, y)| SolidVertex2D {
                        position: [x, y],
                        color: color::pack(red),
                    })
                    .to_vec(),
                indices: vec![0, 1, 2, 0, 2, 3],
            },
            transformation: Transformation::translate(place(3).x, 0.0),
            clip_bounds: Rectangle::with_size(Size::new(SIDE, SIDE)),
        });
        renderer.fill_text(
            text::Text {
                content: "MM".to_owned(),
                bounds: Size::new(SIDE, SIDE),
                size: Pixels(24.0),
                line_height: text::LineHeight::default(),
                font: Font::DEFAULT,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            },
            place(4).position(),
            Color::BLACK,
            place(4),
        );

        let size = Size::new(5 * SIDE as u32, SIDE as u32);
        let picture = renderer
            .screenshot(&Viewport::with_physical_size(size, 1.0), Color::WHITE);
        let at = |x: f32, y: f32| {
            let from = 4 * (y as usize * size.width as usize + x as usize);
            <[u8; 4]>::try_from(&picture[from..from + 4]).unwrap()
        };
        let middle = |column: u8| {
            let place = place(column);
            at(place.center_x(), place.center_y())
        };

        assert_eq!(middle(0), [200, 20, 30, 255], "a rounded box");
        assert_eq!(at(20.0, 0.0), [0, 0, 0, 255], "its border");
        assert_eq!(at(0.0, 0.0), [255; 4], "outside its corner");
        assert!(
            (95..=105).contains(&middle(1)[0]) && middle(1)[1] < 15,
            "halfway through a gradient: {:?}",
            middle(1)
        );
        assert_eq!(middle(2), blue, "a picture");
        assert_eq!(middle(3), [200, 20, 30, 255], "a shape");
        let dark = (0..40)
            .flat_map(|y| (160..200).map(move |x| (x as f32, y as f32)))
            .filter(|&(x, y)| at(x, y)[0] < 100)
            .count();
        assert!(dark > 40, "letters: {dark} dark points");
    }
}
