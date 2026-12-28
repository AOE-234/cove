use super::*;

pub fn pump(app: &mut App) -> bool {
    use iced::advanced::Renderer as _;
    let held = app.held.as_mut().unwrap();
    held.pool.run_until_stalled();
    while let Ok(action) = held.receiver.try_recv() {
        match action {
            iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(handle, sender)) => {
                app.renderer.allocate_image(&handle, move |allocation| {
                    let _ = sender.send(allocation);
                });
            }
            iced_runtime::Action::Widget(op) => app.pending.push(op),
            iced_runtime::Action::Output(msg) => app.ready.push(msg),
            _ => {}
        }
    }
    if !app.ready.is_empty() || !app.pending.is_empty() {
        app.drain();
        app.settle(vec![]);
        return true;
    }
    false
}

pub fn finish(app: &mut App) {
    wait_for(app, |_| true);
}

pub fn wait_for(app: &mut App, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    let mut quiet = start;
    loop {
        if pump(app) {
            quiet = Instant::now();
        }
        let tabs = || app.prev.windows.values().flat_map(|window| &window.tabs);
        let ready = app.prev.share_wait.is_none()
            && app.prev.folder_hold(app.id).is_none()
            && tabs().all(|tab| app.prev.save_state(tab.id) != prev::saving::SaveState::Saving)
            && match &app.window().active_tab().content {
                Content::Document(doc) => {
                    doc.pdf.as_ref().is_some_and(|p| {
                        p.viewer().is_some_and(|v| {
                            v.search.query.is_empty()
                                || (v.search.finished && v.search.ocr_scanning.is_none())
                        })
                    }) || doc.images.as_ref().is_some_and(|p| {
                        p.shown_image().is_some() && p.markup_shown() == p.markup_ready_shown()
                    }) || doc.markdown.as_ref().is_some_and(|p| p.counts().0 > 0)
                }
                _ => false,
            };
        let quiet_limit = if std::env::var_os("CI").is_some() {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(100)
        };
        let watching = tabs()
            .filter(|tab| match &tab.content {
                Content::Document(doc) => doc.markdown.as_ref().is_some_and(|m| m.counts().0 > 0),
                _ => false,
            })
            .count();
        let idle = std::rc::Rc::strong_count(&app.held.as_ref().unwrap().sender) <= 1 + watching
            && app.ready.is_empty()
            && app.pending.is_empty();
        if ready && done(app) && (idle || quiet.elapsed() > quiet_limit) {
            return;
        }
        if start.elapsed() >= Duration::from_secs(120) {
            let states: Vec<_> = tabs()
                .map(|tab| (tab.id, app.prev.save_state(tab.id)))
                .collect();
            let active = match &app.window().active_tab().content {
                Content::Start(_) => "Start".to_string(),
                Content::Document(doc) => format!(
                    "PDF search finished, OCR: {:?}; picture loaded, markup ready: {:?}",
                    (doc.pdf.as_ref().and_then(|pdf| pdf.viewer()))
                        .map(|v| (v.search.finished, v.search.ocr_scanning.is_some())),
                    (doc.images.as_ref())
                        .map(|i| (i.shown_image().is_some(), i.markup_ready_shown())),
                ),
            };
            panic!(
                "fixture never settled within 120 s: {active}, share_wait={}, folder_hold={}, tabs={states:?}, senders={}, watching={watching}, ready={}, pending={}",
                app.prev.share_wait.is_some(),
                app.prev.folder_hold(app.id).is_some(),
                std::rc::Rc::strong_count(&app.held.as_ref().unwrap().sender),
                app.ready.len(),
                app.pending.len()
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
