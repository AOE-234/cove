//! Who draws what. Pieces are drawn in order, each with the best guess at that moment of how it begins.
//!
//! Whether a guess fits depends only on what the piece used. Of the clips it only matters whether there are any,
//! until it takes some back. Shapes in the first colour alone do not have to be drawn again if only that was
//! guessed wrong: they are coloured anew.

use super::*;

/// All that a piece inherits.
///
/// - `open`: Inside of a long path.
#[derive(Clone)]
pub(super) struct Now {
    pub(super) state: State,
    pub(super) outer: Arc<Vec<State>>,
    pub(super) open: bool,
}

/// - `Gone`: Its content belongs to the piece before it.
pub(super) enum Stage {
    Waiting,
    Drawing,
    Drawn {
        piece: Box<Piece>,
        guess: Box<Now>,
        certain: bool,
    },
    Gone,
}

/// - `clipped`: Whether there seems to be a clip, if that can be seen.
pub(super) struct Slot {
    pub(super) part: Range<usize>,
    pub(super) inside: bool,
    pub(super) clipped: Option<bool>,
    pub(super) stage: Stage,
}

/// Who draws what. Pieces are drawn in order, each with the best guess at that moment.
///
/// - `sure`: All pieces before this one fit together, and leave `now`.
/// - `unfit`: Behind what stopped them.
/// - `missing`: Fonts that must be there first.
pub(super) struct Plan {
    pub(super) slots: Vec<Slot>,
    pub(super) sure: usize,
    pub(super) now: Now,
    pub(super) unfit: Option<usize>,
    pub(super) missing: Vec<Vec<u8>>,
}

impl Plan {
    pub(super) fn is_done(&self) -> bool {
        self.sure >= self.slots.len()
    }

    /// The next piece to draw, how it begins, and whether that is certain.
    pub(super) fn next(&mut self) -> Option<(usize, Range<usize>, Now, bool)> {
        let mut now = self.now.clone();
        let mut known = true;
        for (i, slot) in self.slots.iter_mut().enumerate().skip(self.sure) {
            match &slot.stage {
                Stage::Waiting => {
                    if i > self.sure {
                        now.open = slot.inside;
                    }
                    if let Some(clipped) = slot
                        .clipped
                        .filter(|c| !known && *c != (now.state.clips > 0))
                    {
                        now.state.clips = usize::from(clipped);
                    }
                    slot.stage = Stage::Drawing;
                    return Some((i, slot.part.clone(), now, i == self.sure));
                }
                Stage::Drawn { piece, guess, .. } => now = piece.after(&now, guess),
                Stage::Drawing => known = false,
                Stage::Gone => {}
            }
        }
        None
    }

    pub(super) fn take(
        &mut self,
        i: usize,
        piece: Piece,
        guess: Now,
        certain: bool,
        missing: Option<Vec<u8>>,
    ) {
        let Some(slot) = self
            .slots
            .get_mut(i)
            .filter(|s| matches!(s.stage, Stage::Drawing))
        else {
            return;
        };
        slot.stage = if missing.is_some() {
            Stage::Waiting
        } else {
            Stage::Drawn {
                piece: Box::new(piece),
                guess: Box::new(guess),
                certain,
            }
        };
        self.missing.extend(missing);
        self.settle();
    }

    fn settle(&mut self) {
        let mut now = self.now.clone();
        let mut i = self.sure;
        while let Some(slot) = self.slots.get_mut(i) {
            let (piece, guess, certain) = match &mut slot.stage {
                Stage::Drawn {
                    piece,
                    guess,
                    certain,
                } => {
                    piece.recolour(&now, guess);
                    (&*piece, &**guess, *certain)
                }
                Stage::Gone => {
                    self.sure += usize::from(self.sure == i);
                    i += 1;
                    continue;
                }
                _ => return,
            };
            let first = self.sure == i;
            let right = piece.fits(&now, guess);
            let after = piece.after(&now, guess);
            let start = slot.part.start;
            let mut again = (!right).then_some(slot.part.end);
            match piece.end {
                _ if !right => {}
                End::There(_) if first && now.open && matches!(piece.head, Some(Head::Other)) => {
                    self.stop(i, start);
                    return;
                }
                End::There(_) => {}
                End::Past(clean) => {
                    let next = self
                        .slots
                        .iter_mut()
                        .skip(i + 1)
                        .find(|s| !matches!(s.stage, Stage::Gone));
                    again = Some(match next {
                        Some(next) => {
                            next.stage = Stage::Gone;
                            next.part.end
                        }
                        None => clean,
                    });
                }
                End::Unfit(..) if !certain => again = Some(slot.part.end),
                End::Unfit(clean, after) if first => {
                    self.stop(i + 1, after);
                    again = Some(clean);
                }
                End::Out(clean, after) if first => {
                    self.slots[i].part.end = clean;
                    self.stop(i + 1, after);
                }
                End::Unfit(..) | End::Out(..) => return,
            }
            if let Some(end) = again {
                if end <= start {
                    self.slots.truncate(i);
                    return;
                }
                self.slots[i].part.end = end;
                self.slots[i].stage = Stage::Waiting;
            } else if first {
                self.sure += 1;
                self.now = after.clone();
            }
            now = after;
            i += 1;
        }
    }

    fn stop(&mut self, count: usize, after: usize) {
        self.slots.truncate(count);
        self.unfit = Some(after);
    }
}

/// Lets the other threads go when one of them panics: they would wait for its piece.
pub(super) struct Release<'a>(pub(super) &'a (Mutex<Plan>, Condvar));

impl Drop for Release<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let mut plan = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
            plan.slots.clear();
            drop(plan);
            self.0.1.notify_all();
        }
    }
}

/// Pieces that all fit together.
///
/// - `unfit`: Behind what stopped them.
pub(super) struct Drawn {
    pub(super) pieces: Vec<Piece>,
    pub(super) at: usize,
    pub(super) state: State,
    pub(super) outer: Vec<State>,
    pub(super) unfit: Option<usize>,
}

impl Piece {
    fn fits(&self, now: &Now, guess: &Now) -> bool {
        let clips =
            self.used & bits::CLIPS == 0 || (guess.state.clips > 0) == (now.state.clips > 0);
        let outer = self.used & bits::STACK == 0
            || guess.outer == now.outer && guess.state.clips == now.state.clips;
        clips
            && outer
            && guess.open == now.open
            && guess.state.agrees(&now.state, self.used & !bits::CLIPS)
    }

    fn recolour(&mut self, now: &Now, guess: &mut Now) {
        if let [Event::Shapes(_, colour)] = &mut self.events[..]
            && self.used & bits::LINE == 0
            && self.set & bits::FILL == 0
            && guess.state.fill == Some(*colour)
            && let Some(right) = now.state.fill
        {
            *colour = right;
            guess.state.fill = now.state.fill;
        }
    }

    /// What it leaves behind if it begins like `now`, drawn with a guess that fits.
    pub(super) fn after(&self, now: &Now, guess: &Now) -> Now {
        let own = |s: &State, set: u32| {
            let mut out = now.state.clone();
            out.take(s, set);
            if set & bits::CLIPS != 0 && self.popped == 0 {
                out.clips = (now.state.clips + s.clips).saturating_sub(guess.state.clips);
            }
            out
        };
        let outer = if self.popped == 0 && self.pushed.is_empty() {
            Arc::clone(&now.outer)
        } else {
            let kept = now.outer[..now.outer.len().saturating_sub(self.popped)]
                .iter()
                .cloned();
            Arc::new(
                kept.chain(self.pushed.iter().map(|(s, set)| own(s, *set)))
                    .collect(),
            )
        };
        let open = self.tail.is_some() || matches!(self.head, Some(Head::Open(_)));
        Now {
            state: own(&self.state, self.set),
            outer,
            open,
        }
    }
}
