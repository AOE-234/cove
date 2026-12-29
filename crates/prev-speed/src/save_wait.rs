#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! What a page not read yet, or the next mark, waits for when it is asked for
//! as an autosave begins: the thread that writes the file delivers both.

use std::path::Path;
use std::time::{Duration, Instant};

use iced::futures::StreamExt;
use iced::futures::executor::block_on;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev::pdf::window::{Message, PdfWindow};
use prev::saving::SaveState;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::geometry::Rect;
use prev_pdf::worker::{Edit, flatten};

use crate::{fixtures, ms, stats};

fn mark() -> Annotation {
    Annotation::new(new_id(), Kind::Square, Rect::new(60.0, 60.0, 90.0, 90.0))
}

/// Runs `task` and what it leads to until `done`.
fn run(pdf: &mut PdfWindow, task: iced::Task<Message>, done: impl Fn(&PdfWindow) -> bool) {
    use iced::futures::FutureExt;
    let mut streams: Vec<_> = iced_runtime::task::into_stream(task).into_iter().collect();
    let started = Instant::now();
    while !done(pdf) {
        assert!(started.elapsed() < Duration::from_secs(20), "settled");
        let mut messages = Vec::new();
        streams.retain_mut(|stream| {
            loop {
                match stream.next().now_or_never() {
                    Some(Some(iced_runtime::Action::Output(message))) => messages.push(message),
                    Some(Some(_)) => {}
                    end => return end.is_none(),
                }
            }
        });
        if messages.is_empty() {
            std::thread::sleep(Duration::from_micros(200));
        }
        for message in messages {
            streams.extend(iced_runtime::task::into_stream(pdf.update(message)));
        }
    }
}

pub fn run_all(dir: &Path, rounds: usize) {
    let folder = dir.join("felt-save-wait");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    let samples = [
        ("form, 3 pages", fixtures::form_pdf(3), 3),
        ("scan, 30 pages", fixtures::scan_pdf(30), 30),
        ("typed, 300 pages", fixtures::text_pdf(300), 300),
    ];
    for (name, bytes, pages) in samples {
        let path = folder.join("sample.pdf");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, &bytes).expect("a sample");
        let (mut pdf, open) = PdfWindow::open(path.clone());
        run(&mut pdf, open, |pdf| pdf.viewer().is_some());
        let (mut page, mut next) = ([Vec::new(), Vec::new()], [Vec::new(), Vec::new()]);
        let (mut built, mut first) = (Vec::new(), 0.0);
        for round in 0..=rounds {
            for (saving, wait_for_page) in
                [(true, true), (false, true), (true, false), (false, false)]
            {
                let edit = EditMessage::Agent(Box::new(AgentEdit::Add {
                    page: 0,
                    annotation: mark(),
                }));
                let task = pdf.update(Message::Edit(edit));
                run(&mut pdf, task, |pdf| pdf.save_state() == SaveState::Owed);
                let handle = pdf.document().expect("open").clone();
                let _ = block_on(handle.all_annotations());
                if saving && wait_for_page {
                    // The same bytes built and checked, and nothing written.
                    let copy = folder.join("built.pdf");
                    std::fs::copy(&path, &copy).expect("a copy");
                    let (other, _) = crate::open(&copy);
                    flatten(block_on(other.edit(0, Edit::Add(mark(), None)))).expect("a mark");
                    let started = Instant::now();
                    flatten(block_on(other.save(Box::new(|_| Ok(()))))).expect("built");
                    if round > 0 {
                        built.push(ms(started.elapsed()));
                    }
                }
                let started = Instant::now();
                let save = if saving {
                    pdf.save_everything()
                } else {
                    iced::Task::none()
                };
                if wait_for_page {
                    let page = pages - 1 - round % (pages - 1).min(20);
                    flatten(block_on(handle.display(page))).expect("a page");
                } else {
                    flatten(block_on(handle.edit(0, Edit::Add(mark(), None)))).expect("a mark");
                }
                let took = ms(started.elapsed());
                if round == 0 {
                    first = f64::max(first, took);
                } else {
                    let times = if wait_for_page { &mut page } else { &mut next };
                    times[usize::from(saving)].push(took);
                }
                let save = iced::Task::batch([save, pdf.save_everything()]);
                run(&mut pdf, save, |pdf| pdf.save_state() == SaveState::Saved);
            }
        }
        let size = bytes.len() as f64 / 1e6;
        println!(
            "{name} ({size:.1} MB), page, nothing saved:  {}",
            stats::felt(&page[0])
        );
        println!(
            "{name}, page, as a save begins:    {}",
            stats::felt(&page[1])
        );
        println!(
            "{name}, mark, nothing saved:       {}",
            stats::felt(&next[0])
        );
        println!(
            "{name}, mark, as a save begins:    {}",
            stats::felt(&next[1])
        );
        println!("{name}, built and checked only:    {}", stats::felt(&built));
        println!("{name}, first save, the original kept: {first:.2} ms");
    }
    let _ = std::fs::remove_dir_all(&folder);
}
