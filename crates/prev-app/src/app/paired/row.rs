//! Every name in the tab row belongs to its own page. The two pages side by
//! side have the row's two ends, each name over its own page; other tabs wait
//! between them, in the order they always had. Place alone cannot tell one
//! page above another, nor a page shown from a tab waiting, so there the two
//! shown carry a small picture of where their page is.
use super::*;

impl Window {
    fn side_by_side(&self) -> Option<Pair> {
        self.pair()
            .filter(|pair| pair.orientation == settings::SplitOrientation::Vertical)
    }

    /// Where in `tabs` each tab of the row is, in the order the row shows
    /// them. Splitting the page and closing the split change no tab's place.
    pub fn row_order(&self) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.tabs.len()).collect();
        if let Some(Pair {
            docs: [left, right],
            ..
        }) = self.side_by_side()
        {
            order.sort_by_key(|&at| match self.tabs[at].id {
                doc if doc == left => 0,
                doc if doc == right => 2,
                _ => 1,
            });
        }
        order
    }

    /// Where in `tabs` a tab let go at `slot` of the row goes.
    pub(in crate::app) fn row_place(&self, slot: usize) -> usize {
        let order = self.row_order();
        order.get(slot).copied().unwrap_or(order.len())
    }

    pub(in crate::app) fn row_active(&self) -> usize {
        let order = self.row_order();
        order.iter().position(|&at| at == self.active).unwrap_or(0)
    }

    /// Moves the tab at `from` in `tabs` to `to`, or the end. The tab shown
    /// stays shown.
    pub(in crate::app) fn move_tab(&mut self, from: usize, to: usize) {
        let shown = self.active_tab().id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), tab);
        self.show_still(shown);
    }

    fn show_still(&mut self, shown: DocId) {
        if let Some(at) = self.tabs.iter().position(|tab| tab.id == shown) {
            self.active = at;
        }
    }

    /// Where tab `doc`'s page is, when its place in the row cannot say.
    pub fn page_mark(&self, doc: DocId) -> Option<(settings::SplitOrientation, Pane)> {
        let pair = self.pair()?;
        let place = pair.docs.iter().position(|&shown| shown == doc)?;
        let side = [Pane::First, Pane::Second][place];
        (self.tabs.len() > 2 || self.side_by_side().is_none()).then_some((pair.orientation, side))
    }
}

impl Prev {
    /// Moves tab `doc` to place `to` of its window's row. The tab
    /// shown stays shown; nothing else about any tab changes. Over two pages
    /// side by side, only a tab dragged to the other's end moves, and it takes
    /// its page along.
    pub(in crate::app) fn reorder_tab(&mut self, doc: DocId, to: usize) -> Task<Message> {
        let Some((id, from)) = self.locate(doc) else {
            return Task::none();
        };
        let window = self.windows.get_mut(&id).unwrap();
        let shown = window.active_tab().id;
        let last = window.tabs.len() - 1;
        let to = to.min(last);
        let Some(pair) = window.side_by_side() else {
            window.move_tab(from, to);
            return Task::none();
        };
        let end = if pair.docs[0] == doc { last } else { 0 };
        if !pair.docs.contains(&doc) || to != end {
            return Task::none();
        }
        let end = window.row_order()[end];
        window.tabs.swap(from, end);
        window.show_still(shown);
        pair.other(shown).map_or_else(Task::none, |other| {
            self.pair_action(id, shown, other, PaneAction::Swap)
        })
    }
}
