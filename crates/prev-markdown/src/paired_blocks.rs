//! The page's column of blocks. The interface pairs children by place, so a
//! paragraph put in near the top would have every block below laid out anew.
//! Here what is laid out moves along with its block.
use iced::advanced::Widget;
use iced::advanced::widget::{Tree, tree};
use iced::{Element, Theme};

use super::Message;

/// `column`, whose children are the blocks `keys` were made from.
pub(super) fn paired<'a>(
    column: impl Into<Element<'a, Message>>,
    keys: std::sync::Arc<[u64]>,
) -> Element<'a, Message> {
    let column = column.into();
    Element::new(Paired { column, keys })
}

/// Tells one block's words from another's. Blocks that share a key are only
/// paired as if by place: what each shows never depends on it.
pub(super) fn key(item: &iced::widget::markdown::Item) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut words = String::new();
    super::position::opening_words(std::slice::from_ref(item), &mut words);
    let mut hash = DefaultHasher::new();
    (std::mem::discriminant(item), words).hash(&mut hash);
    hash.finish()
}

/// How many blocks `old` and `new` share at their start and at their end.
pub(super) fn shared(old: &[u64], new: &[u64]) -> (usize, usize) {
    let same = |(a, b): &(&u64, &u64)| a == b;
    let start = old.iter().zip(new).take_while(same).count();
    let (old, new) = (&old[start..], &new[start..]);
    let end = old.iter().rev().zip(new.iter().rev());
    (start, end.take_while(same).count())
}

struct Paired<'a> {
    column: Element<'a, Message>,
    keys: std::sync::Arc<[u64]>,
}

impl Widget<Message, Theme, iced::Renderer> for Paired<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<std::sync::Arc<[u64]>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(self.keys.clone())
    }

    fn diff(&self, tree: &mut Tree) {
        let old = tree.state.downcast_mut::<std::sync::Arc<[u64]>>();
        let blocks = &mut tree.children[0].children;
        if old.len() != self.keys.len() && blocks.len() == old.len() {
            let (start, end) = shared(old, &self.keys);
            let (from, to) = (old.len() - end, self.keys.len() - end);
            // Between the two, by place as before.
            if to < from {
                blocks.drain(to.max(start)..from);
            } else {
                blocks.splice(from..from, (from..to).map(|_| Tree::empty()));
            }
        }
        *old = self.keys.clone();
        tree.diff_children(std::slice::from_ref(&self.column));
    }

    prev_chrome::delegate_widget!(self.column, Message =>
        children, size, size_hint, layout, operate, update, mouse_interaction, draw, overlay);
}
