//! Explore shortest histories first. Replay from scratch because another_view
//! joins a live group and cannot snapshot it for a sibling exploration.
use crate::saving::SharedFile;
use std::collections::{HashSet, VecDeque};

#[derive(Clone, Copy, Debug)]
enum Step {
    Another(usize, usize),
    Acquire(usize),
    Release(usize),
    Publish(usize),
    Update(usize),
    Drop(usize),
}

#[derive(Default, Debug, Hash, PartialEq, Eq)]
struct Model {
    seen: [Option<u32>; 3],
    revision: u32,
    writer: Option<usize>,
}

impl Model {
    fn can_write(&self, i: usize) -> bool {
        self.seen[i] == Some(self.revision) && self.writer.is_none_or(|w| w == i)
    }

    fn next(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        for i in 0..3 {
            if self.seen[i].is_none() {
                continue;
            }
            for (j, seen) in self.seen.iter().enumerate() {
                if seen.is_none() {
                    steps.push(Step::Another(i, j));
                }
            }
            steps.extend([
                Step::Acquire(i),
                Step::Release(i),
                Step::Update(i),
                Step::Drop(i),
            ]);
            if self.writer == Some(i) {
                steps.push(Step::Publish(i));
            }
        }
        steps
    }
}

fn replay(path: &[Step]) -> Model {
    let mut views = [Some(SharedFile::<u32>::default()), None, None];
    let mut model = Model {
        seen: [Some(0), None, None],
        ..Model::default()
    };
    for &step in path {
        match step {
            Step::Another(i, j) => {
                views[j] = Some(views[i].as_ref().unwrap().another_view());
                model.seen[j] = model.seen[i];
            }
            Step::Acquire(i) => {
                let acquired = views[i].as_ref().unwrap().acquire();
                assert_eq!(acquired, model.can_write(i), "{path:?}");
                if acquired {
                    model.writer = Some(i);
                }
            }
            Step::Release(i) | Step::Drop(i) => {
                if matches!(step, Step::Drop(_)) {
                    views[i] = None;
                    model.seen[i] = None;
                } else {
                    views[i].as_ref().unwrap().release();
                }
                if model.writer == Some(i) {
                    model.writer = None;
                }
            }
            Step::Publish(i) => {
                model.revision += 1;
                views[i].as_mut().unwrap().publish(model.revision);
                model.seen[i] = Some(model.revision);
            }
            Step::Update(i) => {
                // A peer that is behind receives the newest save, once. Each
                // save holds the whole file, so skipping an older one loses
                // nothing; a peer must never get a save older than one it
                // already has, nor the same save twice.
                let seen = model.seen[i].unwrap();
                let expected = (seen < model.revision).then_some(model.revision);
                let actual = views[i].as_mut().unwrap().update();
                assert_eq!(actual, expected, "{path:?}");
                if let Some(revision) = expected {
                    assert!(revision > seen, "{path:?}");
                    model.seen[i] = Some(revision);
                }
            }
        }
        #[cfg(target_os = "macos")]
        for (i, view) in views.iter().enumerate() {
            if let Some(view) = view {
                assert_eq!(view.another_writer(), !model.can_write(i), "{path:?}");
            }
        }
    }
    model
}

#[test]
fn shared_file_exhaustive_histories() {
    let mut queue = VecDeque::from([Vec::new()]);
    let mut states = HashSet::new();
    let mut checked = 0;
    let mut depth = 0;
    while let Some(path) = queue.pop_front() {
        if path.len() > depth {
            eprintln!(
                "Through depth {depth}: {checked} histories, {} distinct states",
                states.len()
            );
            depth = path.len();
        }
        let model = replay(&path);
        if depth < 6 {
            for step in model.next() {
                let mut next = path.clone();
                next.push(step);
                queue.push_back(next);
            }
        }
        states.insert(model);
        checked += 1;
    }
    eprintln!(
        "Through depth {depth}: {checked} histories, {} distinct states",
        states.len()
    );
}
