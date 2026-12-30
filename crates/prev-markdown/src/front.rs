//! The information a note can begin with, such as `title: …` between two
//! `---`. A page leaves it out, so one quiet line says that it is there, and a
//! click shows it. Then it is part of the page: found, copied and printed.
use super::*;

#[derive(Default)]
pub(super) struct Front {
    present: bool,
    pub(super) open: bool,
}

impl Front {
    /// How many of the page's blocks it takes.
    pub(super) fn blocks(&self) -> usize {
        usize::from(self.present && self.open)
    }
}

/// The lines of the information `source` begins with, if it has any.
fn details(source: &str) -> Option<String> {
    let block = source[..markdown::front_matter(source)].trim_end();
    let (_, lines) = block.split_once('\n')?;
    let (lines, _) = lines.rsplit_once('\n')?;
    (!lines.trim().is_empty()).then(|| lines.to_owned())
}

impl MarkdownWindow {
    /// Reads `source` into the blocks of the page.
    pub(super) fn set_items(&mut self, source: &str) {
        let details = details(source);
        self.front.present = details.is_some();
        self.items.clear();
        if let Some(lines) = details.filter(|_| self.front.open) {
            // Indented lines are shown just as they are written.
            let lines: String = lines.lines().map(|line| format!("    {line}\n")).collect();
            self.items.extend(markdown::parse(&lines));
        }
        self.items
            .extend(markdown::parse(&inline_math::prepare(source)));
        self.blocks.resize_with(self.items.len(), Id::unique);
        let keys = self.items.iter().map(paired_blocks::key).collect();
        let old = std::mem::replace(&mut self.block_keys, keys);
        self.follow_blocks(&old);
        self.matches.clear();
        self.results.beside = None;
    }

    /// What is selected or pointed at below new or removed blocks moves along
    /// with its words.
    fn follow_blocks(&mut self, old: &[u64]) {
        let (_, below) = paired_blocks::shared(old, &self.block_keys);
        let (first, now) = (old.len() - below, self.block_keys.len() - below);
        let chrome = &mut self.chrome;
        let selected = chrome.selection.as_mut().map(|s| &mut s.block);
        let hovered = chrome.hovered_link.as_mut().map(|(block, _)| block);
        for block in selected.into_iter().chain(hovered) {
            if *block >= viewer_blocks::first_text(first) {
                *block -= viewer_blocks::first_text(first);
                *block += viewer_blocks::first_text(now);
            }
        }
    }

    pub(super) fn toggle_front(&mut self) -> Task<Message> {
        let closed = self.close_passage();
        self.front.open = !self.front.open;
        self.set_items(&Arc::clone(&self.source));
        self.content_revision += 1;
        self.chrome.selection = None;
        self.chrome.hovered_link = None;
        self.chrome.hover_code = None;
        // These are counted along the page, where one more now comes first.
        let open = self.front.open;
        self.rich_show_source = self
            .rich_show_source
            .drain()
            .filter_map(|index| {
                if open {
                    Some(index + 1)
                } else {
                    index.checked_sub(1)
                }
            })
            .collect();
        let mut anchor = self.geometry.anchor();
        anchor.block = None;
        Task::batch([closed, self.restore(anchor)])
    }

    /// The page with the line that stands above it.
    pub(super) fn with_front<'a>(&self, page: Element<'a, Message>) -> Element<'a, Message> {
        if !self.front.present {
            return page;
        }
        let (glyph, label) = if self.front.open {
            (Icon::ExpandMore, crate::fl!("markdown-front-open"))
        } else {
            (Icon::ChevronRight, crate::fl!("markdown-front-closed"))
        };
        let line = iced::widget::row![ui::icon(glyph, 14.), text(label).size(12)]
            .spacing(5)
            .align_y(iced::Center);
        let line = iced::widget::button(line)
            .padding([4, 0])
            .on_press(Message::ToggleFront)
            .style(|theme, status| iced::widget::button::Style {
                text_color: match status {
                    iced::widget::button::Status::Hovered => bar::ink(theme),
                    _ => bar::paper_hint(theme),
                },
                ..Default::default()
            });
        iced::widget::column![line, page].spacing(10).into()
    }
}

#[cfg(test)]
pub(crate) mod tests;
