use super::*;

impl Customizing {
    pub(in crate::pdf::window::reading_bar) fn keyboard(
        &mut self,
        key: &Key,
        reverse: bool,
        reading: &mut Layout,
        full: &mut FullLayout,
        strip: &mut MarkupBar,
        tray: &[Item],
    ) -> bool {
        if self.drag.is_some() {
            return false;
        }
        if key.as_ref() == Key::Named(Named::Tab) {
            let mut entries: Vec<_> = match self.target {
                TargetBar::Window => reading.tools().map(|i| (i, false, false)).collect(),
                TargetBar::FullScreen => full.tools().map(|i| (i, false, false)).collect(),
            };
            entries.extend(
                strip
                    .items
                    .iter()
                    .map(|&i| (Item::from_strip(i), true, false)),
            );
            entries.extend(tray.iter().map(|&i| (i, false, true)));
            if entries.is_empty() {
                return false;
            }
            let i = entries.iter().position(|&(i, strip, tray)| {
                if tray {
                    self.tray_selected == Some(i)
                } else {
                    self.selected == Some(i) && self.strip_selected == strip
                }
            });
            let at = if reverse {
                (i.unwrap_or(0) + entries.len() - 1) % entries.len()
            } else {
                i.map_or(0, |i| (i + 1) % entries.len())
            };
            let (item, on_strip, in_tray) = entries[at];
            self.select(item, on_strip);
            if in_tray {
                self.selected = None;
                self.tray_selected = Some(item);
            }
            return false;
        }
        if let Some(item) = self.tray_selected {
            return match key.as_ref() {
                Key::Named(Named::ArrowUp) => self.add(item, false, reading, full, strip),
                Key::Named(Named::ArrowDown) => self.add(item, true, reading, full, strip),
                Key::Named(Named::Space) => {
                    self.add(item, matches!(item, Item::Markup(_)), reading, full, strip)
                }
                _ => false,
            };
        }
        let Some(item) = self.selected else {
            return false;
        };
        if self.strip_selected {
            let Some(index) = strip.items.iter().position(|&i| i == item.on_strip()) else {
                return false;
            };
            let destination = match key.as_ref() {
                Key::Named(Named::ArrowUp) => self.reading_end(reading, full),
                Key::Named(Named::Delete | Named::Backspace) => Target::Tray,
                Key::Named(Named::ArrowLeft) if index > 0 => Target::Strip {
                    index: index - 1,
                    x: 0.,
                    dock: None,
                },
                Key::Named(Named::ArrowRight) if index + 1 < strip.items.len() => Target::Strip {
                    index: index + 2,
                    x: 0.,
                    dock: None,
                },
                _ => return false,
            };
            return self.place(item, Source::Strip, destination, reading, full, strip);
        }
        if key.as_ref() == Key::Named(Named::ArrowDown) {
            let Some((z, i)) = (match self.target {
                TargetBar::Window => reading.location(item),
                TargetBar::FullScreen => full.location(item),
            }) else {
                return false;
            };
            let index =
                crate::pdf::window::markup_ui::arranging::click_destination(strip, item.on_strip());
            return self.place(
                item,
                Source::Bar(z, i),
                Target::Strip {
                    index,
                    x: 0.,
                    dock: None,
                },
                reading,
                full,
                strip,
            );
        }
        match self.target {
            TargetBar::Window => {
                if let Some(layout) = self.key(key, reading) {
                    *reading = layout;
                    return true;
                }
            }
            TargetBar::FullScreen => {
                if let Some(layout) = self.key_full(key, full) {
                    *full = layout;
                    return true;
                }
            }
        }
        false
    }

    /// Returns true when Escape should leave customize mode.
    pub fn escape(&mut self) -> bool {
        self.drag.take().is_none_or(|drag| !drag.started)
    }

    pub fn takes_key(&self, key: &Key) -> bool {
        matches!(key.as_ref(), Key::Named(Named::Tab))
            || ((self.selected.is_some() || self.tray_selected.is_some())
                && matches!(
                    key.as_ref(),
                    Key::Named(
                        Named::ArrowUp
                            | Named::ArrowDown
                            | Named::ArrowLeft
                            | Named::ArrowRight
                            | Named::Delete
                            | Named::Backspace
                            | Named::Space
                    )
                ))
    }

    pub fn key_full(&mut self, key: &Key, layout: &FullLayout) -> Option<FullLayout> {
        self.key(key, layout)
    }

    pub fn key<const WIDE: bool>(
        &mut self,
        key: &Key,
        layout: &BarLayout<WIDE>,
    ) -> Option<BarLayout<WIDE>> {
        let item = self.selected?;
        let (zone, index) = layout.location(item)?;
        let (zone, index) = match key.as_ref() {
            Key::Named(Named::ArrowLeft) if index > 0 => (zone, index - 1),
            Key::Named(Named::ArrowLeft) if !WIDE && zone == Zone::Right => {
                (Zone::Left, layout.left.len())
            }
            Key::Named(Named::ArrowLeft) if zone == Zone::Right => {
                (Zone::Middle, layout.middle.len())
            }
            Key::Named(Named::ArrowLeft) if zone == Zone::Middle => (Zone::Left, layout.left.len()),
            Key::Named(Named::ArrowRight) if index + 1 < layout.zone(zone).len() => {
                (zone, index + 2)
            }
            Key::Named(Named::ArrowRight) if !WIDE && zone == Zone::Left => (Zone::Right, 0),
            Key::Named(Named::ArrowRight) if zone == Zone::Left => (Zone::Middle, 0),
            Key::Named(Named::ArrowRight) if zone == Zone::Middle => (Zone::Right, 0),
            Key::Named(Named::Backspace | Named::Delete) => {
                let changed = layout.apply(item, Target::Tray)?;
                let tools = changed.zone(zone);
                self.selected = tools.get(index).or_else(|| tools.last()).copied();
                return Some(changed);
            }
            _ => return None,
        };
        layout.apply(item, Target::Gap(Gap { zone, index, x: 0. }))
    }
}
