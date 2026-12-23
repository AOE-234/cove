use crate::graphics::Shell;
use crate::image;
use crate::quad;
use crate::text;
use crate::triangle;

#[derive(Clone)]
pub struct Engine {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) format: wgpu::TextureFormat,

    pub(crate) quad_pipeline: quad::Pipeline,
    pub(crate) text_pipeline: text::Pipeline,
    pub(crate) triangle_pipeline: triangle::Pipeline,
    pub(crate) image_pipeline: image::Pipeline,
    pub(crate) shell: Shell,
}

impl Engine {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        shell: Shell,
    ) -> Self {
        // Most of starting is spent on these programs for the graphics card.
        // They need nothing of each other, so they are made side by side.
        let (quad_pipeline, triangle_pipeline, image_pipeline) =
            std::thread::scope(|scope| {
                let quad = scope.spawn(|| quad::Pipeline::new(&device, format));
                let triangle =
                    scope.spawn(|| triangle::Pipeline::new(&device, format));
                let image = image::Pipeline::new(&device, format);
                (
                    quad.join().expect("make quad pipeline"),
                    triangle.join().expect("make triangle pipeline"),
                    image,
                )
            });

        Self {
            quad_pipeline,
            text_pipeline: text::Pipeline::new(&device, &queue, format),
            triangle_pipeline,
            image_pipeline,

            device,
            queue,
            format,
            shell,
        }
    }

    pub fn create_image_cache(&self) -> image::Cache {
        self.image_pipeline
            .create_cache(&self.device, &self.queue, &self.shell)
    }
}
