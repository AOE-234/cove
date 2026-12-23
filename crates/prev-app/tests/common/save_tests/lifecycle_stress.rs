//! Independent headless event loops, each with two real document workers.
//! The monitor never waits for a hung worker to join.
use super::*;

/// How long the quit took, and how often Cove first said that it stays open.
fn cycle(round: usize, worker: usize) -> (Duration, usize) {
    let (_first, a) = form_in_folder();
    let (_second, b) = form_in_folder();
    let (mut d, w) = Driver::timed(5).with_file(&a);
    let opening = d.prev.open_document(b.clone());
    d.add(opening);
    let other = d.prev.locate(d.prev.tab_showing(&b).unwrap()).unwrap().0;
    let grade = format!("A-{worker}-{round}");
    let feedback = format!("B-{worker}-{round}");
    d.edit(w, note(&grade));
    d.save_now(w);
    d.send(Message::CloseRequested(w));
    let limit = Duration::from_secs(60);
    assert!(d.run_until(limit, |d| {
        d.pdf(other).is_some_and(|p| p.viewer().is_some())
    }));
    d.edit(other, note(&feedback));
    if (round + worker).is_multiple_of(2) {
        d.save_now(other);
    }
    // On a slow disk Cove gives a quit up after `CLOSE_WAIT` and stays open.
    // Then the reader quits again. Nothing may wait longer than that.
    let asked = Instant::now();
    let mut stayed = 0;
    loop {
        d.quit(other);
        let answered = d.run_until(limit, |d| d.exited || !d.prev.quit_in_progress());
        if d.run_until(Duration::from_secs(1), |d| d.exited) {
            break;
        }
        stayed += 1;
        let left: Vec<_> = (d.prev.windows.keys())
            .map(|&id| {
                (
                    d.prev.save_state(d.prev.doc(id)),
                    d.pdf(id).and_then(|p| p.notice()),
                )
            })
            .collect();
        assert!(
            answered && stayed < 6,
            "worker {worker}, round {round}: answered {answered}, stayed open {stayed} times, {} saves of closed windows, open: {left:?}",
            d.prev.pending_saves.len(),
        );
    }
    let took = asked.elapsed();
    assert_eq!(d.prev.pending_saves.len(), 0);
    assert_eq!(notes_on_disk(&a), [grade]);
    assert_eq!(notes_on_disk(&b), [feedback]);
    (took, stayed)
}

fn stress(workers: usize, rounds: usize) {
    // A slow disk gets through fewer rounds, not through the same with less time.
    let stop = Instant::now() + Duration::from_secs(120);
    let (tx, rx) = std::sync::mpsc::channel();
    for worker in 0..workers {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| {
                (0..rounds)
                    .take_while(|_| Instant::now() < stop)
                    .map(|round| cycle(round, worker))
                    .collect::<Vec<_>>()
            });
            let _ = tx.send(result);
        });
    }
    drop(tx);
    let deadline = stop + Duration::from_secs(180);
    let mut quits = Vec::new();
    for _ in 0..workers {
        let result = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("open, edit, save, close and quit did not finish");
        match result {
            Ok(done) => quits.extend(done),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
    eprintln!(
        "{} completed cycles with {workers} concurrent readers, longest quit {:.1} s, stayed open {} times",
        quits.len(),
        quits
            .iter()
            .map(|q| q.0)
            .max()
            .unwrap_or_default()
            .as_secs_f32(),
        quits.iter().map(|q| q.1).sum::<usize>(),
    );
}

#[test]
fn concurrent_open_edit_save_close_and_quit() {
    stress(3, 3);
}

#[test]
#[ignore = "extended concurrent PDF lifecycle stress"]
fn extended_concurrent_open_edit_save_close_and_quit() {
    stress(6, 60);
}
