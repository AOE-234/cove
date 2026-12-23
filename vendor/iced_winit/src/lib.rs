//! Runs the windows of a [`Program`] on [`winit`]: iced_winit 0.14.1 with only
//! what Cove uses.

pub use iced_program as program;
pub use program::core;
pub use program::graphics;
pub use program::runtime;
pub use runtime::futures;
pub use winit;

pub mod clipboard;
pub mod conversion;
#[doc(hidden)]
pub mod input;

mod error;
mod fingers;
mod proxy;
mod window;

pub use clipboard::Clipboard;
pub use error::Error;
pub use proxy::Proxy;

use crate::core::Size;
use crate::core::mouse;
use crate::core::renderer;
use crate::core::theme;
use crate::core::time::{Duration, Instant};
use crate::core::widget::operation;
use crate::futures::futures::channel::mpsc;
use crate::futures::futures::channel::oneshot;
use crate::futures::futures::task;
use crate::futures::futures::{Future, StreamExt};
use crate::futures::subscription;
use crate::futures::{Executor, Runtime};
use crate::graphics::{Compositor, Shell, compositor};
use crate::runtime::Action;
use crate::runtime::image;
use crate::runtime::system;
use crate::runtime::user_interface::{self, UserInterface};

use program::Program;
use window::WindowManager;
use winit::event::{Event as Told, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};

use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::pin::Pin;
use std::rc::Rc;
use std::slice;
use std::sync::Arc;

/// What the pointer does within this long counts as one movement, while the
/// screen is not ready for a picture of it: one picture of a 120 Hz screen.
const CLOSE: Duration = Duration::from_millis(8);

/// Runs a [`Program`], which opens its own windows, until it says to stop.
pub fn run<P>(program: P) -> Result<(), Error>
where
    P: Program + 'static,
    P::Theme: theme::Base,
{
    let settings = program.settings();
    debug_assert!(program.window().is_none(), "Cove opens its own windows");

    let event_loop = EventLoop::new();
    let system_theme = conversion::theme_mode(event_loop.system_theme());
    let display_handle = event_loop.owned_display_handle();
    let (proxy, worker) = Proxy::new(event_loop.create_proxy());

    let mut runtime = {
        let executor = P::Executor::new().map_err(Error::ExecutorCreationFailed)?;
        executor.spawn(worker);

        Runtime::new(executor, proxy.clone())
    };

    let (program, task) = runtime.enter(|| program::Instance::new(program));

    if let Some(stream) = runtime::task::into_stream(task) {
        runtime.run(stream);
    }

    runtime.track(subscription::into_recipes(
        runtime.enter(|| program.subscription().map(Action::Output)),
    ));

    let (event_sender, event_receiver) = mpsc::unbounded();
    let (control_sender, control_receiver) = mpsc::unbounded();
    let failure = Rc::new(RefCell::new(None));

    let mut runner = Runner {
        instance: Box::pin(run_instance::<P>(
            program,
            runtime,
            proxy,
            event_receiver,
            control_sender,
            display_handle,
            settings.clone().into(),
            settings.fonts,
            system_theme,
        )),
        sender: event_sender,
        receiver: control_receiver,
        failure: failure.clone(),
    };

    event_loop.run(move |event, event_loop| {
        // While a window is moved or resized by hand, Windows runs a loop of
        // its own, which never says that it has nothing more to tell.
        let by_hand = matches!(
            event,
            Told::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::Moved(_),
                ..
            }
        );

        runner.process_event(event_loop, Event::Told(event));

        if by_hand {
            runner.process_event(event_loop, Event::Told(Told::AboutToWait));
        }
    });

    failure.take().map_or(Ok(()), Err)
}

/// Goes on with the [`Program`] each time Windows tells something.
struct Runner<Message: 'static, F> {
    instance: Pin<Box<F>>,
    sender: mpsc::UnboundedSender<Event<Action<Message>>>,
    receiver: mpsc::UnboundedReceiver<Control>,
    /// Why the program could not go on.
    failure: Rc<RefCell<Option<Error>>>,
}

impl<Message, F> Runner<Message, F>
where
    F: Future<Output = ()>,
{
    fn process_event(&mut self, event_loop: &ActiveEventLoop, event: Event<Action<Message>>) {
        if event_loop.exiting() {
            return;
        }

        self.sender.start_send(event).expect("Send event");

        loop {
            let mut context = task::Context::from_waker(task::noop_waker_ref());

            if self.instance.as_mut().poll(&mut context).is_ready() {
                event_loop.exit();
                break;
            }

            match self.receiver.try_recv() {
                Ok(Control::ChangeFlow(flow)) => match (event_loop.control_flow(), flow) {
                    (ControlFlow::WaitUntil(current), ControlFlow::WaitUntil(new))
                        if current > Instant::now() && current < new => {}
                    (ControlFlow::WaitUntil(current), ControlFlow::Wait)
                        if current > Instant::now() => {}
                    _ => event_loop.set_control_flow(flow),
                },
                Ok(Control::CreateWindow {
                    id,
                    settings,
                    title,
                    on_open,
                }) => {
                    let attributes = conversion::window_attributes(&settings, title);
                    let window = event_loop
                        .create_window(&attributes)
                        .expect("Create window");
                    prev_windows::trace::mark("window made");

                    self.process_event(
                        event_loop,
                        Event::WindowCreated {
                            id,
                            window: Arc::new(window),
                            on_open,
                        },
                    );
                }
                Ok(Control::Exit) => {
                    self.process_event(event_loop, Event::Exit);
                    event_loop.exit();
                    break;
                }
                Ok(Control::Crash(error)) => {
                    *self.failure.borrow_mut() = Some(error);
                    event_loop.exit();
                }
                Err(_) => break,
            }
        }
    }
}

enum Event<Message: 'static> {
    Told(Told<Message>),
    WindowCreated {
        id: window::Id,
        window: Arc<winit::window::Window>,
        on_open: oneshot::Sender<window::Id>,
    },
    Show(Arc<winit::window::Window>),
    Exit,
}

enum Control {
    ChangeFlow(ControlFlow),
    CreateWindow {
        id: window::Id,
        settings: window::Settings,
        title: String,
        on_open: oneshot::Sender<window::Id>,
    },
    Crash(Error),
    Exit,
}

/// What draws the windows of a [`Program`].
type CompositorOf<P> = <<P as Program>::Renderer as compositor::Default>::Compositor;

async fn run_instance<P>(
    mut program: program::Instance<P>,
    mut runtime: Runtime<P::Executor, Proxy<P::Message>, Action<P::Message>>,
    mut proxy: Proxy<P::Message>,
    mut event_receiver: mpsc::UnboundedReceiver<Event<Action<P::Message>>>,
    mut control_sender: mpsc::UnboundedSender<Control>,
    display_handle: OwnedDisplayHandle,
    graphics_settings: graphics::Settings,
    fonts: Vec<Cow<'static, [u8]>>,
    mut system_theme: theme::Mode,
) where
    P: Program + 'static,
    P::Theme: theme::Base,
{
    let new_compositor = {
        let proxy = proxy.clone();

        async move |window: Arc<winit::window::Window>| {
            CompositorOf::<P>::new(
                graphics_settings,
                display_handle,
                window,
                Shell::new(proxy.clone()),
            )
            .await
        }
    };

    let mut window_manager = WindowManager::new();
    let mut compositor = None;
    let mut events = Vec::new();
    let mut window_events = input::Batch::default();
    let mut messages = Vec::new();
    let mut actions = 0;

    let mut ui_caches = FxHashMap::default();
    let mut user_interfaces = ManuallyDrop::new(FxHashMap::default());
    let mut clipboard = Clipboard;

    let mut replay = VecDeque::new();
    let mut moved = None::<Instant>;

    'next_event: loop {
        let event = if let Some(next) = replay.pop_front() {
            next
        } else if let Ok(event) = event_receiver.try_recv() {
            event
        } else if let Some(event) = event_receiver.next().await {
            event
        } else {
            break;
        };

        match event {
            Event::WindowCreated {
                id,
                window,
                on_open,
            } => {
                if compositor.is_none() {
                    match runtime.block_on(new_compositor(window.clone())) {
                        Ok(mut new_compositor) => {
                            for font in &fonts {
                                new_compositor.load_font(font.clone());
                            }
                            compositor = Some(new_compositor);
                        }
                        Err(error) => {
                            let _ = control_sender.start_send(Control::Crash(error.into()));
                            continue;
                        }
                    }
                }

                let window_theme = conversion::theme_mode(window.system_theme());

                if system_theme != window_theme {
                    system_theme = window_theme;

                    runtime.broadcast(subscription::Event::SystemThemeChanged(window_theme));
                }

                let window = window_manager.insert(
                    id,
                    window,
                    &program,
                    compositor.as_mut().expect("Compositor must be initialized"),
                    system_theme,
                );

                window
                    .raw
                    .set_theme(conversion::window_theme(window.state.theme_mode()));

                let _ = user_interfaces.insert(
                    id,
                    build_window(&program, id, window, user_interface::Cache::default()),
                );

                // Drawn first, or it would be blank for its first moments.
                replay.push_back(Event::Told(Told::WindowEvent {
                    window_id: window.raw.id(),
                    event: WindowEvent::RedrawRequested,
                }));
                replay.push_back(Event::Show(window.raw.clone()));

                events.push((
                    id,
                    core::Event::Window(window::Event::Opened {
                        position: window.position(),
                        size: window.state.logical_size(),
                    }),
                    window.state.cursor(),
                ));

                let _ = on_open.send(id);
            }
            Event::Told(Told::TimeReached) => {
                let now = Instant::now();

                for (_id, window) in window_manager.iter_mut() {
                    if window.redraw_at.is_some_and(|redraw_at| redraw_at <= now) {
                        window.raw.request_redraw();
                        window.redraw_at = None;
                    }
                }

                let _ = control_sender.start_send(Control::ChangeFlow(window_manager.flow()));
            }
            Event::Told(Told::UserEvent(action)) => {
                if matches!(
                    &action,
                    Action::Widget(_) | Action::Window(runtime::window::Action::RelayoutAll)
                ) {
                    // It is meant for sleeping windows too.
                    for (id, cache) in ui_caches.drain() {
                        if let Some(window) = window_manager.get_mut(id) {
                            let _ = user_interfaces
                                .insert(id, build_window(&program, id, window, cache));
                        }
                    }
                }
                run_action(
                    action,
                    &program,
                    &mut compositor,
                    &mut events,
                    &mut messages,
                    &mut clipboard,
                    &mut control_sender,
                    &mut user_interfaces,
                    &mut window_manager,
                    &mut ui_caches,
                    system_theme,
                );
                actions += 1;
            }
            Event::Told(Told::WindowEvent {
                window_id,
                event: WindowEvent::RedrawRequested,
            }) => {
                // The graphics card went away, with everything on it.
                if prev_windows::graphics::lost()
                    && !window_manager.is_empty()
                    && let Some(old) = compositor.take()
                {
                    prev_windows::graphics::done();

                    // The fonts are the program's, not the compositor's.
                    match window_manager.draw_anew(old, &new_compositor).await {
                        Ok(new) => compositor = Some(new),
                        Err(error) => {
                            let _ = control_sender.start_send(Control::Crash(error.into()));
                        }
                    }
                    continue;
                }
                let Some(mut current_compositor) = compositor.as_mut() else {
                    continue;
                };

                let Some((id, mut window)) = window_manager.get_mut_alias(window_id) else {
                    continue;
                };

                // Nobody sees it. It is drawn as it comes back.
                if window.raw.is_minimized() {
                    continue;
                }

                // Drawn once the screen takes the next picture, with
                // everything the reader did until then in it.
                let raw = Arc::downgrade(&window.raw);
                if !prev_windows::pacing::ready(window_id.into(), move || {
                    if let Some(window) = raw.upgrade() {
                        window.request_redraw();
                    }
                }) {
                    continue;
                }
                let held = window.state.modifiers();
                let scale = f64::from(window.state.scale_factor());
                for event in window.fingers.catch_up(held, scale) {
                    events.extend(window.take_in(id, event, &program));
                }
                if !events.is_empty() {
                    moved = None;
                    replay.push_front(Event::Told(Told::WindowEvent {
                        window_id,
                        event: WindowEvent::RedrawRequested,
                    }));
                    replay.push_front(Event::Told(Told::AboutToWait));
                    continue;
                }

                if let Some(cache) = ui_caches.remove(&id) {
                    let _ = user_interfaces.insert(id, build_window(&program, id, window, cache));
                }
                let physical_size = window.state.physical_size();

                if physical_size.width == 0 || physical_size.height == 0 {
                    continue;
                }

                for event in window.fingers.go_on(Instant::now()) {
                    events.extend(window.take_in(id, event, &program));
                }
                window.follow_fingers();

                prev_frame_timing::begin(id);

                // The window was resized since it was last drawn.
                if window.surface_version != window.state.surface_version() {
                    let ui = user_interfaces.remove(&id).expect("Remove user interface");

                    let resize_start = prev_frame_timing::clock();
                    let _ = user_interfaces.insert(
                        id,
                        ui.relayout(window.state.logical_size(), &mut window.renderer),
                    );
                    prev_frame_timing::laid_out(id, resize_start);

                    current_compositor.configure_surface(
                        &mut window.surface,
                        physical_size.width,
                        physical_size.height,
                    );

                    window.surface_version = window.state.surface_version();
                }

                let redraw_event =
                    core::Event::Window(window::Event::RedrawRequested(Instant::now()));

                let cursor = window.state.cursor();

                let mut interface = user_interfaces.get_mut(&id).expect("Get user interface");

                let mut redraw_count = 0;

                if prev_windows::pointer::stand_in().is_none() {
                    winit::platform::buttons::ask_windows();
                }

                let state = loop {
                    let message_count = messages.len();
                    let (state, _) = interface.update(
                        slice::from_ref(&redraw_event),
                        cursor,
                        &mut window.renderer,
                        &mut clipboard,
                        &mut messages,
                    );

                    if message_count == messages.len() && !state.has_layout_changed() {
                        break state;
                    }

                    if redraw_count >= 2 {
                        log::warn!(
                            "More than 3 consecutive RedrawRequested events \
                            produced layout invalidation"
                        );

                        break state;
                    }

                    redraw_count += 1;

                    if !messages.is_empty() {
                        ui_caches.extend(
                            ManuallyDrop::into_inner(user_interfaces)
                                .into_iter()
                                .map(|(id, interface)| (id, interface.into_cache())),
                        );

                        let handled = messages.len();
                        let _ = prev_frame_timing::take_redraw_scope(0);
                        let actions = update(&mut program, &mut runtime, &mut messages);
                        let local = prev_frame_timing::take_redraw_scope(handled)
                            .is_some_and(|scope| scope.len() == 1 && scope.contains(&id));

                        // The program owns shared data borrowed by every UI. Retain
                        // sibling widget state without rebuilding a sleeping window.
                        let to_build = if local {
                            ui_caches.remove_entry(&id).into_iter().collect()
                        } else {
                            std::mem::take(&mut ui_caches)
                        };
                        user_interfaces = ManuallyDrop::new(build_user_interfaces(
                            &program,
                            &mut window_manager,
                            to_build,
                        ));

                        for action in actions {
                            // Defer all window actions to avoid compositor
                            // race conditions while redrawing
                            if let Action::Window(_) = action {
                                proxy.send_action(action);
                                continue;
                            }

                            run_action(
                                action,
                                &program,
                                &mut compositor,
                                &mut events,
                                &mut messages,
                                &mut clipboard,
                                &mut control_sender,
                                &mut user_interfaces,
                                &mut window_manager,
                                &mut ui_caches,
                                system_theme,
                            );
                        }

                        if !local {
                            for (window_id, window) in window_manager.iter_mut() {
                                // We are already redrawing this window
                                if window_id != id {
                                    window.raw.request_redraw();
                                }
                            }
                        }

                        let Some(next_compositor) = compositor.as_mut() else {
                            continue 'next_event;
                        };

                        current_compositor = next_compositor;
                        window = window_manager.get_mut(id).unwrap();
                        interface = user_interfaces.get_mut(&id).unwrap();
                    }
                };

                prev_frame_timing::drawing();
                interface.draw(
                    &mut window.renderer,
                    window.state.theme(),
                    &renderer::Style {
                        text_color: window.state.text_color(),
                    },
                    cursor,
                );
                prev_frame_timing::drawn();

                if let user_interface::State::Updated {
                    redraw_request,
                    input_method,
                    mouse_interaction,
                    ..
                } = state
                {
                    window.request_redraw(paced_redraw(id, redraw_request));
                    window.request_input_method(input_method);
                    window.update_mouse(mouse_interaction, &window_events);
                }

                runtime.broadcast(subscription::Event::Interaction {
                    window: id,
                    event: redraw_event,
                    status: core::event::Status::Ignored,
                });

                window.draw_preedit();

                match current_compositor.present(
                    &mut window.renderer,
                    &mut window.surface,
                    window.state.viewport(),
                    window.state.background_color(),
                    || {},
                ) {
                    Ok(()) => prev_frame_timing::submitted(),
                    Err(compositor::SurfaceError::OutOfMemory) => {
                        // This is an unrecoverable error.
                        panic!("{:?}", compositor::SurfaceError::OutOfMemory);
                    }
                    Err(
                        error @ (compositor::SurfaceError::Outdated
                        | compositor::SurfaceError::Lost),
                    ) => {
                        // Asking again makes everything anew if the graphics
                        // card is gone.
                        if !prev_windows::graphics::lost() {
                            if error == compositor::SurfaceError::Lost {
                                window.surface = current_compositor.create_surface(
                                    window.raw.clone(),
                                    physical_size.width,
                                    physical_size.height,
                                );
                            } else {
                                current_compositor.configure_surface(
                                    &mut window.surface,
                                    physical_size.width,
                                    physical_size.height,
                                );
                            }
                        }

                        window.raw.request_redraw();
                    }
                    Err(error) => {
                        log::error!("Error {error:?} when presenting surface.");

                        // Try rendering all windows again next frame.
                        for (_id, window) in window_manager.iter_mut() {
                            window.raw.request_redraw();
                        }
                    }
                }
            }
            Event::Told(Told::WindowEvent { window_id, event }) => {
                let Some((id, window)) = window_manager.get_mut_alias(window_id) else {
                    continue;
                };

                match event {
                    WindowEvent::Touch(touch) => {
                        prev_frame_timing::input(id);
                        events.extend(window.touched(id, touch, &program));
                        continue;
                    }
                    WindowEvent::MouseWheel(_) => {
                        prev_frame_timing::input(id);
                        window.fingers.give_way();
                    }
                    WindowEvent::CursorMoved(_) | WindowEvent::MouseInput { .. } => {
                        window.fingers.give_way();
                    }
                    WindowEvent::Focused(true) => prev_frame_timing::focus(id),
                    WindowEvent::Focused(false) => prev_frame_timing::blur(id),
                    WindowEvent::Resized(_) => window.raw.request_redraw(),
                    WindowEvent::ThemeChanged(theme) => {
                        let mode = conversion::theme_mode(theme);

                        if mode != system_theme {
                            system_theme = mode;

                            runtime.broadcast(subscription::Event::SystemThemeChanged(mode));
                        }
                    }
                    _ => {}
                }

                events.extend(window.take_in(id, event, &program));
            }
            Event::Told(Told::AboutToWait) => {
                if actions > 0 {
                    proxy.free_slots(actions);
                    actions = 0;
                }

                // Nothing else asks for a drawing while nobody
                // touches the window.
                if prev_windows::graphics::lost() {
                    for (_id, window) in window_manager.iter_mut() {
                        window.raw.request_redraw();
                    }
                }

                if events.is_empty() && messages.is_empty() && window_manager.is_idle() {
                    continue;
                }

                // A mouse can tell where it is 8000 times a second,
                // and each time may build the window anew. While the
                // screen is not ready, what comes this close together
                // is taken in at once: before the next picture. A pinch
                // holds Ctrl for each of its steps.
                if messages.is_empty() && !events.is_empty() {
                    let waits = events.iter().all(|(id, event, _)| {
                        matches!(
                            event,
                            core::Event::Mouse(
                                mouse::Event::CursorMoved { .. }
                                    | mouse::Event::WheelScrolled { .. }
                            ) | core::Event::Keyboard(core::keyboard::Event::ModifiersChanged(_))
                        ) && window_manager.get(*id).is_some_and(|window| {
                            prev_windows::pacing::waits(window.raw.id().into())
                        })
                    });
                    if waits && moved.is_some_and(|moved| moved.elapsed() < CLOSE) {
                        continue;
                    }
                    moved = Some(Instant::now());
                }

                let mut uis_stale = false;
                let mut put_off = Vec::new();

                for (id, window) in window_manager.iter_mut() {
                    for (_, event, cursor) in
                        events.extract_if(.., |(window_id, ..)| *window_id == id)
                    {
                        window_events.push(event, cursor);
                    }

                    // A sleeping window has no input to deliver. Keep its cache
                    // until the batch says which windows changed.
                    if window_events.is_empty()
                        && (messages.is_empty() || ui_caches.contains_key(&id))
                    {
                        continue;
                    }

                    if let Some(cache) = ui_caches.remove(&id) {
                        let _ =
                            user_interfaces.insert(id, build_window(&program, id, window, cache));
                    }
                    let (ui_state, statuses) = window_events.update(
                        user_interfaces.get_mut(&id).expect("Get user interface"),
                        window.state.cursor(),
                        &mut window.renderer,
                        &mut clipboard,
                        &mut messages,
                    );

                    match ui_state {
                        user_interface::State::Updated {
                            redraw_request,
                            mouse_interaction,
                            ..
                        } => {
                            window.update_mouse(mouse_interaction, &window_events);
                            window.request_redraw(paced_redraw(id, redraw_request));
                        }
                        user_interface::State::Outdated => {
                            uis_stale = true;
                        }
                    }
                    for touch in window.fingers.were_heard() {
                        put_off.extend(window.touched(id, touch, &program));
                    }

                    for (event, status) in window_events.drain().zip(statuses) {
                        runtime.broadcast(subscription::Event::Interaction {
                            window: id,
                            event,
                            status,
                        });
                    }
                }

                // Of windows that are closed.
                for (id, event, _) in events.drain(..) {
                    runtime.broadcast(subscription::Event::Interaction {
                        window: id,
                        event,
                        status: core::event::Status::Ignored,
                    });
                }
                if !put_off.is_empty() {
                    events = put_off;
                    replay.push_front(Event::Told(Told::AboutToWait));
                }

                if !messages.is_empty() || uis_stale {
                    ui_caches.extend(
                        ManuallyDrop::into_inner(user_interfaces)
                            .into_iter()
                            .map(|(id, interface)| (id, interface.into_cache())),
                    );

                    let handled = messages.len();
                    // Only this batch's own messages count.
                    let _ = prev_frame_timing::take_redraw_scope(0);
                    let actions = update(&mut program, &mut runtime, &mut messages);
                    // Messages that change only some windows (a window drag's
                    // tick) rebuild and redraw only those; the others keep
                    // their caches and are rebuilt when next needed.
                    let scope = prev_frame_timing::take_redraw_scope(handled);

                    let to_build = match &scope {
                        Some(scope) => scope
                            .iter()
                            .filter_map(|id| ui_caches.remove_entry(id))
                            .collect(),
                        None => std::mem::take(&mut ui_caches),
                    };
                    user_interfaces = ManuallyDrop::new(build_user_interfaces(
                        &program,
                        &mut window_manager,
                        to_build,
                    ));

                    for action in actions {
                        run_action(
                            action,
                            &program,
                            &mut compositor,
                            &mut events,
                            &mut messages,
                            &mut clipboard,
                            &mut control_sender,
                            &mut user_interfaces,
                            &mut window_manager,
                            &mut ui_caches,
                            system_theme,
                        );
                    }

                    for (id, window) in window_manager.iter_mut() {
                        if scope.as_ref().is_none_or(|scope| scope.contains(&id)) {
                            // Drawing now: a waiting redraw time
                            // is settled by the draw itself.
                            window.redraw_at = None;
                            window.raw.request_redraw();
                        }
                    }
                }

                let _ = control_sender.start_send(Control::ChangeFlow(window_manager.flow()));
            }
            Event::Show(window) => {
                window.set_visible(true);
                prev_windows::trace::mark("window shown");
            }
            Event::Exit => break,
        }
    }

    let _ = ManuallyDrop::into_inner(user_interfaces);
}

fn update<P: Program, E: Executor>(
    program: &mut program::Instance<P>,
    runtime: &mut Runtime<E, Proxy<P::Message>, Action<P::Message>>,
    messages: &mut Vec<P::Message>,
) -> Vec<Action<P::Message>>
where
    P::Theme: theme::Base,
{
    use futures::futures;

    let mut actions = Vec::new();

    let timing_start = prev_frame_timing::clock();
    let timing_count = messages.len();
    for message in messages.drain(..) {
        let task = runtime.enter(|| program.update(message));

        if let Some(mut stream) = runtime::task::into_stream(task) {
            let waker = futures::task::noop_waker_ref();
            let mut context = futures::task::Context::from_waker(waker);

            // Run immediately available actions synchronously (e.g. widget operations)
            loop {
                match runtime.enter(|| stream.poll_next_unpin(&mut context)) {
                    futures::task::Poll::Ready(Some(action)) => {
                        actions.push(action);
                    }
                    futures::task::Poll::Ready(None) => {
                        break;
                    }
                    futures::task::Poll::Pending => {
                        runtime.run(stream);
                        break;
                    }
                }
            }
        }
    }

    let subscription = runtime.enter(|| program.subscription());
    let recipes = subscription::into_recipes(subscription.map(Action::Output));

    runtime.track(recipes);
    prev_frame_timing::updated(timing_start, timing_count);

    actions
}

fn run_action<'a, P, C>(
    action: Action<P::Message>,
    program: &'a program::Instance<P>,
    compositor: &mut Option<C>,
    events: &mut Vec<(window::Id, core::Event, mouse::Cursor)>,
    messages: &mut Vec<P::Message>,
    clipboard: &mut Clipboard,
    control_sender: &mut mpsc::UnboundedSender<Control>,
    interfaces: &mut FxHashMap<window::Id, UserInterface<'a, P::Message, P::Theme, P::Renderer>>,
    window_manager: &mut WindowManager<P, C>,
    ui_caches: &mut FxHashMap<window::Id, user_interface::Cache>,
    system_theme: theme::Mode,
) where
    P: Program,
    C: Compositor<Renderer = P::Renderer> + 'static,
    P::Theme: theme::Base,
{
    use crate::core::Clipboard as _;
    use crate::runtime::clipboard;

    match action {
        Action::Output(message) => {
            messages.push(message);
        }
        Action::Clipboard(action) => match action {
            clipboard::Action::Read { target, channel } => {
                let _ = channel.send(clipboard.read(target));
            }
            clipboard::Action::Write { target, contents } => {
                clipboard.write(target, contents);
            }
        },
        Action::Window(runtime::window::Action::Open(id, settings, on_open)) => {
            control_sender
                .start_send(Control::CreateWindow {
                    id,
                    settings,
                    title: program.title(id),
                    on_open,
                })
                .expect("Send control action");
        }
        Action::Window(runtime::window::Action::Close(id)) => {
            prev_frame_timing::remove(id);
            let _ = ui_caches.remove(&id);
            let _ = interfaces.remove(&id);

            if window_manager.remove(id).is_some() {
                events.push((
                    id,
                    core::Event::Window(window::Event::Closed),
                    mouse::Cursor::Unavailable,
                ));
            }
        }
        Action::Window(runtime::window::Action::RedrawAll) => {
            for (_id, window) in window_manager.iter_mut() {
                window.raw.request_redraw();
            }
        }
        Action::Window(runtime::window::Action::RelayoutAll) => {
            for (id, window) in window_manager.iter_mut() {
                if let Some(ui) = interfaces.remove(&id) {
                    let _ = interfaces.insert(
                        id,
                        ui.relayout(window.state.logical_size(), &mut window.renderer),
                    );
                }

                window.raw.request_redraw();
            }
        }
        Action::Window(action) => run_window_action(action, window_manager, compositor),
        Action::System(system::Action::GetTheme(channel)) => {
            let _ = channel.send(system_theme);
        }
        Action::Widget(operation) => {
            let mut current_operation = Some(operation);

            while let Some(mut operation) = current_operation.take() {
                for (id, ui) in interfaces.iter_mut() {
                    if let Some(window) = window_manager.get_mut(*id) {
                        ui.operate(&window.renderer, operation.as_mut());
                    }
                }

                if let operation::Outcome::Chain(next) = operation.finish() {
                    current_operation = Some(next);
                }
            }
        }
        Action::Image(image::Action::Allocate(handle, sender)) => {
            use core::Renderer as _;

            // Every window draws with what one of them was given.
            if let Some((_id, window)) = window_manager.iter_mut().next() {
                window.renderer.allocate_image(&handle, move |allocation| {
                    let _ = sender.send(allocation);
                });
            }
        }
        Action::Exit => {
            control_sender
                .start_send(Control::Exit)
                .expect("Send control action");
        }
        Action::System(_) | Action::LoadFont { .. } | Action::Reload => {
            debug_assert!(false, "Cove asks for none of these");
        }
    }
}

fn run_window_action<P, C>(
    action: runtime::window::Action,
    window_manager: &mut WindowManager<P, C>,
    compositor: &mut Option<C>,
) where
    P: Program,
    C: Compositor<Renderer = P::Renderer>,
    P::Theme: theme::Base,
{
    use crate::core::window::{Mode, Screenshot};
    use crate::runtime::window::Action;

    match action {
        Action::GetLatest(channel) => {
            let _ = channel.send(window_manager.iter_mut().last().map(|(id, _window)| id));
        }
        Action::Resize(id, size) => {
            if let Some(window) = window_manager.get(id) {
                let size = conversion::logical_size(size);
                window
                    .raw
                    .request_inner_size(size.to_physical(window.raw.scale_factor()));
            }
        }
        Action::SetMinSize(id, size) => {
            if let Some(window) = window_manager.get(id) {
                window
                    .raw
                    .set_min_inner_size(size.map(conversion::logical_size));
            }
        }
        Action::GetPosition(id, channel) => {
            if let Some(window) = window_manager.get(id) {
                let _ = channel.send(window.position());
            }
        }
        Action::Move(id, position) => {
            if let Some(window) = window_manager.get(id) {
                window
                    .raw
                    .set_outer_position(conversion::desktop_position(position));
            }
        }
        Action::GetScaleFactor(id, channel) => {
            if let Some(window) = window_manager.get(id) {
                let _ = channel.send(window.raw.scale_factor() as f32);
            }
        }
        Action::GetMonitorSize(id, channel) => {
            if let Some(window) = window_manager.get(id) {
                let size = window.raw.monitor_size().map(|size| {
                    let size = size.to_logical(window.raw.scale_factor());

                    Size::new(size.width, size.height)
                });

                let _ = channel.send(size);
            }
        }
        Action::SetMode(id, mode) => {
            if let Some(window) = window_manager.get(id) {
                window.raw.set_visible(mode != Mode::Hidden);
                window.raw.set_fills_screen(mode == Mode::Fullscreen);
            }
        }
        Action::GetMode(id, channel) => {
            if let Some(window) = window_manager.get(id) {
                let _ = channel.send(if !window.raw.is_visible() {
                    Mode::Hidden
                } else if window.raw.fills_screen() {
                    Mode::Fullscreen
                } else {
                    Mode::Windowed
                });
            }
        }
        Action::GainFocus(id) => {
            if let Some(window) = window_manager.get(id) {
                window.raw.focus_window();
            }
        }
        Action::RequestUserAttention(id, wanted) => {
            if let Some(window) = window_manager.get(id) {
                window.raw.request_user_attention(wanted.is_some());
            }
        }
        Action::Run(id, work) => {
            if let Some(window) = window_manager.get(id) {
                work(&*window.raw);
            }
        }
        Action::Screenshot(id, channel) => {
            if let Some(window) = window_manager.get_mut(id)
                && let Some(compositor) = compositor
            {
                let bytes = compositor.screenshot(
                    &mut window.renderer,
                    window.state.viewport(),
                    window.state.background_color(),
                );

                let _ = channel.send(Screenshot::new(
                    bytes,
                    window.state.physical_size(),
                    window.state.scale_factor(),
                ));
            }
        }
        _ => debug_assert!(false, "Cove asks for nothing else of a window"),
    }
}

/// Builds the interface of every window with a cache here.
fn build_user_interfaces<'a, P: Program, C>(
    program: &'a program::Instance<P>,
    window_manager: &mut WindowManager<P, C>,
    caches: FxHashMap<window::Id, user_interface::Cache>,
) -> FxHashMap<window::Id, UserInterface<'a, P::Message, P::Theme, P::Renderer>>
where
    C: Compositor<Renderer = P::Renderer>,
    P::Theme: theme::Base,
{
    caches
        .into_iter()
        .filter_map(|(id, cache)| {
            let window = window_manager.get_mut(id)?;

            Some((id, build_window(program, id, window, cache)))
        })
        .collect()
}

fn build_window<'a, P: Program, C: Compositor<Renderer = P::Renderer>>(
    program: &'a program::Instance<P>,
    id: window::Id,
    window: &mut window::Window<P, C>,
    cache: user_interface::Cache,
) -> UserInterface<'a, P::Message, P::Theme, P::Renderer>
where
    P::Theme: theme::Base,
{
    window.state.synchronize(program, id, &window.raw);

    let start = prev_frame_timing::clock();
    let interface = UserInterface::build(
        program.view(id),
        window.state.logical_size(),
        cache,
        &mut window.renderer,
    );
    prev_frame_timing::laid_out(id, start);

    interface
}

/// A window a drag's ticks are redrawing does not also draw itself for a
/// widget's next-frame request; it is drawn at the next tick, or on its own
/// if that tick has not come in time.
fn paced_redraw(id: window::Id, request: window::RedrawRequest) -> window::RedrawRequest {
    match (request, prev_frame_timing::driven_until(id)) {
        (window::RedrawRequest::NextFrame, Some(until)) => window::RedrawRequest::At(until),
        _ => request,
    }
}
