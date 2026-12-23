//! Independent headless event loops, each with two real document workers.
//! The monitor never waits for a hung worker to join.
use super::*;

fn cycle(round: usize, worker: usize) {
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
    let limit = Duration::from_secs(10);
    assert!(d.run_until(limit, |d| {
        d.pdf(other).is_some_and(|p| p.viewer().is_some())
    }));
    d.edit(other, note(&feedback));
    if (round + worker).is_multiple_of(2) {
        d.save_now(other);
    }
    d.quit(other);
    assert!(d.run_until(limit, |d| d.exited));
    assert_eq!(d.prev.pending_saves.len(), 0);
    assert_eq!(notes_on_disk(&a), [grade]);
    assert_eq!(notes_on_disk(&b), [feedback]);
}

fn stress(workers: usize, rounds: usize) {
    let (tx, rx) = std::sync::mpsc::channel();
    for worker in 0..workers {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| {
                for round in 0..rounds {
                    cycle(round, worker);
                }
            });
            let _ = tx.send(result);
        });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(30 + rounds as u64);
    for _ in 0..workers {
        let result = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("open, edit, save, close and quit did not finish");
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
    }
    eprintln!(
        "{} completed cycles with {workers} concurrent readers",
        workers * rounds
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
