//! Two tabs that fill the row stand over their own pages, however their panes
//! were arranged. With more tabs, or one page above the other, no order can.
use super::*;

impl Window {
    pub(super) fn tabs_over_panes(&mut self) {
        if let Some(pair) = self.pair_under_tabs()
            && self.tabs[0].id != pair.docs[0]
        {
            self.tabs.swap(0, 1);
            self.active = 1 - self.active;
        }
    }

    fn pair_under_tabs(&self) -> Option<Pair> {
        self.pair().filter(|pair| {
            self.tabs.len() == 2 && pair.orientation == settings::SplitOrientation::Vertical
        })
    }
}

impl Prev {
    /// Moves tab `doc` to place `to` among its window's tabs.
    /// The tab shown stays shown; nothing else about any tab changes. Over two
    /// panes, a tab dragged past the other takes its page along.
    pub(in crate::app) fn reorder_tab(&mut self, doc: DocId, to: usize) -> Task<Message> {
        let Some((id, from)) = self.locate(doc) else {
            return Task::none();
        };
        let to = to.min(self.windows[&id].tabs.len() - 1);
        if from == to {
            return Task::none();
        }
        let window = self.windows.get_mut(&id).unwrap();
        let shown = window.tabs[window.active].id;
        if let Some(other) = window.pair_under_tabs().and_then(|pair| pair.other(shown)) {
            return self.pair_action(id, shown, other, PaneAction::Swap);
        }
        let tab = window.tabs.remove(from);
        window.tabs.insert(to, tab);
        window.active = window
            .tabs
            .iter()
            .position(|tab| tab.id == shown)
            .unwrap_or(to);
        Task::none()
    }
}
