use super::*;
impl Folder {
    pub(super) fn context_menu(&self) -> Option<Item<'_>> {
        let edge = self.prefs.edge;
        self.context.then(|| {
            let modes = Mode::ALL.map(|m| choice(m == self.prefs.mode, m.label(), Action::Bar(m)));
            let edges = Edge::ALL.map(|e| choice(e == edge, e.label(), Action::Edge(e)));
            let p = &self.prefs;
            let switches = [
                choice(p.sidebar, "Show Folder Sidebar", Action::Sidebar),
                choice(p.checkmarks, "Show Checkmarks", Action::Checkmarks),
            ]
            .into_iter()
            .chain(
                p.checkmarks
                    .then(|| choice(p.skip, "Skip Checked Files", Action::Skip)),
            );
            let rule = || container(bar::rule()).padding([4, 8]);
            let rows = iced::widget::Column::with_children(modes)
                .push(rule())
                .extend(edges)
                .push(rule())
                .extend(switches);
            container(reading_scroll::decorate(
                reading_scroll::scroll(rows, Kind::Menu),
                Kind::Menu,
            ))
            .padding(5)
            .style(bar::menu_surface)
            .into()
        })
    }
}
