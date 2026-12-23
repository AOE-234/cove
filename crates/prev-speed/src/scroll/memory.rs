//! Real PDF windows and the production GPU renderer, with a texture instead of
//! a native window or swapchain. Opening a document never reaches the app's IPC.
use super::*;
use iced_wgpu::{
    Engine,
    graphics::{Shell, Viewport},
    wgpu,
};
use prev::pdf::viewer::Zoom;

pub(crate) struct Gpu {
    engine: Engine,
    device: wgpu::Device,
    target: wgpu::TextureView,
    viewport: Viewport,
    metal: metal::Device,
    format: wgpu::TextureFormat,
}

impl Gpu {
    pub(crate) fn new() -> Self {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..Default::default()
        });
        let adapter = block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) = block_on(adapter.request_device(&Default::default())).unwrap();
        let metal = metal::Device::system_default().expect("Metal device");
        println!(
            "# adapter={} native={}",
            adapter.get_info().name,
            metal.name()
        );
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let engine = Engine::new(
            &adapter,
            device.clone(),
            queue,
            format,
            Some(iced_wgpu::graphics::Antialiasing::MSAAx4),
            Shell::headless(),
        );
        let size = Size::new(
            (WINDOW.0 * DEVICE_SCALE) as u32,
            (WINDOW.1 * DEVICE_SCALE) as u32,
        );
        let viewport = Viewport::with_physical_size(size, DEVICE_SCALE);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen PDF measurement"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let target = texture.create_view(&Default::default());
        Self {
            engine,
            device,
            target,
            viewport,
            metal,
            format,
        }
    }
    pub(crate) fn renderer(&self) -> iced::Renderer {
        iced::Renderer::Primary(iced_wgpu::Renderer::new(
            self.engine.clone(),
            prev::ui::font::TEXT,
            iced::Pixels(16.0),
        ))
    }
    pub(crate) fn present(&self, w: &mut Window) {
        let iced::Renderer::Primary(r) = &mut w.renderer else {
            panic!("expected wgpu")
        };
        r.present(
            Some(iced::Color::WHITE),
            self.format,
            &self.target,
            &self.viewport,
        );
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    }
    fn sample(
        &self,
        stage: &str,
        doc: usize,
        step: usize,
        travel: f64,
        sharp: usize,
        frames: usize,
    ) {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let rss = footprint();
        let bytes = self.metal.current_allocated_size();
        println!("{stage},{doc},{step},{travel:.1},{sharp},{frames},{rss},{bytes}");
        assert!(
            rss < 8 * 1024_u64.pow(3) && bytes < 6 * 1024_u64.pow(3),
            "bounded memory experiment stopped at its measurement ceiling"
        );
    }
}

/// Only for attributing retained pages in this headless diagnostic process.
#[expect(
    unsafe_code,
    reason = "Read system allocator statistics for the benchmark"
)]
fn heap_sample(stage: &str) {
    // SAFETY: Apple's malloc.h specifies a null zone for the sum across
    // zones. The function initializes the entire malloc_statistics_t.
    let stats = unsafe {
        let mut info = std::mem::MaybeUninit::<libc::malloc_statistics_t>::uninit();
        libc::malloc_zone_statistics(std::ptr::null_mut(), info.as_mut_ptr());
        info.assume_init()
    };
    println!(
        "# heap,{stage},{},{},{}",
        stats.size_in_use,
        stats.size_allocated,
        footprint()
    );
}

#[expect(
    unsafe_code,
    reason = "Release unused allocator pages for the benchmark"
)]
fn release_free_heap() -> usize {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut libc::malloc_zone_t, goal: usize) -> usize;
    }
    // SAFETY: malloc.h specifies NULL and zero for maximal release across
    // this process's own zones. This is never called by the viewer.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) }
}

/// macOS's physical footprint includes compressed memory. It is distinct
/// from resident set size and from Metal's live device allocations.
#[expect(
    unsafe_code,
    reason = "Query the benchmark process footprint with Mach"
)]
fn footprint() -> u64 {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::uninit();
    // SAFETY: V2 selects exactly the output structure allocated above. The OS
    // initializes that structure on success, and we only read it on success.
    unsafe {
        assert_eq!(
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V2,
                info.as_mut_ptr().cast()
            ),
            0
        );
        info.assume_init().ri_phys_footprint
    }
}

fn pump(w: &mut Window, cursor: mouse::Cursor) {
    let ready = w.arrived();
    w.apply(ready);
    let event = Event::Window(iced::window::Event::RedrawRequested(Instant::now()));
    let ready = w.events(&[event], cursor);
    w.apply(ready);
    w.build_and_draw(cursor, true);
}

pub fn run(dir: &Path, steps: usize, documents: usize) {
    assert!(steps > 0 && documents >= 2);
    let g = Gpu::new();
    let cursor = mouse::Cursor::Available(Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0));
    println!(
        "stage,document,step,screen_lengths,sharp_frames,submitted_frames,footprint_bytes,metal_bytes"
    );
    let (mut travel, mut sharp, mut frames) = (0.0, 0, 0);
    println!(
        "# cache columns: document,step,raster_entries,atlas_layers,occupied_layers,cpu_tile_bytes,cpu_tile_budget"
    );
    g.sample("engine", 0, 0, travel, sharp, frames);
    heap_sample("initial");
    let overlap = std::env::var_os("PREV_BENCH_OVERLAP").is_some();
    let mut held: Vec<Window> = Vec::new();
    let mut budget = prev::memory_budget::Budget::default();
    let mut peak_pictures = 0;
    if overlap {
        assert_eq!(documents, 3, "overlap uses three distinct fixture PDFs");
    }
    for d in 0..documents {
        let mut w = open_with_renderer(
            &dir.join(if overlap && d == 2 {
                "textbook.pdf"
            } else if d % 2 == 0 {
                "packet-300.pdf"
            } else {
                "scans-20.pdf"
            }),
            cursor,
            g.renderer(),
        );
        // The application's update loop redistributes the tile budget when
        // the document count changes, including windows that are not scrolling.
        for parked in &mut held {
            parked.window.fit_tile_memory();
        }
        w.window.fit_tile_memory();
        let mut direction = 1.0;
        for i in 0..steps {
            objc::rc::autoreleasepool(|| {
                for parked in &mut held {
                    let replies = parked.arrived();
                    if !replies.is_empty() {
                        parked.apply(replies);
                        pump(parked, cursor);
                        g.present(parked);
                    }
                }
                if i > 0 && i % 64 == 0 {
                    let zoom = if i / 64 % 2 == 1 {
                        Zoom::In
                    } else {
                        Zoom::FitWidth
                    };
                    w.apply(vec![Message::Viewer(PdfMessage::Zoom(zoom))]);
                    pump(&mut w, cursor);
                }
                let previous = w.window.viewer().expect("laid out").view;
                let bottom = w.window.viewer().unwrap().layout.content.height;
                if previous.y + previous.height * 2.0 >= bottom {
                    direction = -1.0;
                }
                if previous.y < previous.height {
                    direction = 1.0;
                }
                let event = Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels {
                        x: 0.0,
                        y: -direction * previous.height,
                    },
                });
                let messages = w.events(&[event], cursor);
                w.apply(messages);
                // Give MuPDF's workers time to supply tiles, then draw and submit
                // the actual canvas. Count sharp coverage to expose cancellation.
                pump(&mut w, cursor);
                let until = Instant::now() + Duration::from_millis(35);
                loop {
                    let ready = w.arrived();
                    w.apply(ready);
                    let (_, missing, total, _) = drawn(w.window.viewer().unwrap());
                    if total > 0 && missing == 0 {
                        sharp += 1;
                        break;
                    }
                    if Instant::now() >= until {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                pump(&mut w, cursor);
                g.present(&mut w);
                let mut caches: Vec<(&mut dyn prev::memory_budget::Cache, bool)> = held
                    .iter_mut()
                    .chain(std::iter::once(&mut w))
                    .map(|p| (&mut p.window as &mut dyn prev::memory_budget::Cache, true))
                    .collect();
                let usage = budget.sample(&mut caches);
                peak_pictures = peak_pictures.max(usage.bytes());
                travel += f64::from(
                    (w.window.viewer().unwrap().view.y - previous.y).abs() / previous.height,
                );
                frames += 1;
                if (i + 1) % 32 == 0 {
                    let iced::Renderer::Primary(r) = &w.renderer else {
                        unreachable!()
                    };
                    let (entries, layers, busy) = r.image_memory_counts();
                    let (payload, budget) = w.window.viewer().unwrap().tile_memory();
                    println!(
                        "# cache,{},{},{entries},{layers},{busy},{payload},{budget}",
                        d + 1,
                        i + 1
                    );
                    g.sample("scroll", d + 1, i + 1, travel, sharp, frames);
                }
            });
        }
        if overlap && d + 1 < documents {
            held.push(w);
            g.sample("parked", d + 1, steps, travel, sharp, frames);
            continue;
        }
        drop(w);
        std::thread::sleep(Duration::from_millis(120));
        for parked in &mut held {
            parked.window.fit_tile_memory();
        }
        g.sample("closed", d + 1, steps, travel, sharp, frames);
        heap_sample("closed");
    }
    println!("# peak-kept-pictures-bytes,{peak_pictures}");
    while let Some(w) = held.pop() {
        drop(w);
        std::thread::sleep(Duration::from_millis(120));
        for parked in &mut held {
            parked.window.fit_tile_memory();
        }
        g.sample("closed", held.len() + 1, steps, travel, sharp, frames);
        heap_sample("closed");
    }
    if std::env::var_os("PREV_BENCH_HEAP_RELIEF").is_some() {
        println!("# relief-reported-bytes,{}", release_free_heap());
        std::thread::sleep(Duration::from_millis(300));
        heap_sample("after_relief");
        g.sample("after_relief", documents, steps, travel, sharp, frames);
    }
}
