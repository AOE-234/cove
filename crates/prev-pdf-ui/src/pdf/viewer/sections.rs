//! Index headings by page and rank within that page. Late OCR on an earlier
//! page can then prepend rows without renumbering the rest of the book.
use super::*;
use prev_pdf::engine::OutlineItem;

#[derive(Debug, Default)]
pub(in crate::pdf) struct Sections {
    destinations: Vec<(usize, f32, usize, String)>,
    starts: VecDeque<((usize, usize), usize)>,
}

impl Sections {
    pub(super) fn new(items: &[OutlineItem]) -> Self {
        let mut index = Self::default();
        let mut stack = vec![(items.iter(), 0)];
        while let Some((items, depth)) = stack.last_mut() {
            let Some(item) = items.next() else {
                stack.pop();
                continue;
            };
            let depth = *depth;
            if let Some(LinkTarget::Page { index: page, point }) = item.target {
                let y = point.map_or(0., |p| p.y);
                if y.is_finite() && !item.title.trim().is_empty() {
                    index
                        .destinations
                        .push((page, y, depth, item.title.clone()));
                }
            }
            stack.push((item.children.iter(), depth + 1));
        }
        index
            .destinations
            .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        index
    }

    fn section(&self, page: usize, y: f32) -> Option<usize> {
        self.destinations
            .partition_point(|d| d.0 < page || d.0 == page && d.1 <= y)
            .checked_sub(1)
    }
}

impl SearchState {
    pub(in crate::pdf) fn replace_outline(&mut self, items: &[OutlineItem]) {
        self.sections = Sections::new(items);
        for i in 0..self.groups.len() {
            self.refresh_sections(self.groups[i]);
        }
    }

    pub(super) fn refresh_sections(&mut self, page: usize) {
        if self.sections.destinations.is_empty() {
            return;
        }
        let range = self.page_range(page);
        let s = &mut self.sections;
        let mut at = s.starts.partition_point(|r| r.0.0 < page);
        let end = s.starts.partition_point(|r| r.0.0 <= page);
        s.starts.drain(at..end);
        let mut last = None;
        for (rank, (_, hit)) in self.matches.range(range).enumerate() {
            let section = s.section(page, hit.bounds().y0);
            if section != last
                && let Some(index) = section
            {
                s.starts.insert(at, ((page, rank), index));
                at += 1;
            }
            last = section;
        }
    }

    pub(in crate::pdf) fn section_row(&self, i: usize) -> (usize, Option<&str>) {
        let page = self.matches[i].0;
        let key = (page, i - self.page_range(page).start);
        let n = self.sections.starts.partition_point(|r| r.0 <= key);
        let title = n.checked_sub(1).and_then(|j| {
            let (start, index) = self.sections.starts[j];
            (start == key).then(|| self.sections.destinations[index].3.as_str())
        });
        (n, title)
    }
}
