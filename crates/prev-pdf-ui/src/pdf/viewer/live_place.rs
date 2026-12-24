use super::*;

/// Where a reader is in a document, for the same file opened again.
#[derive(Debug, Clone, Copy)]
pub struct LivePlace {
    mode: ViewMode,
    fit: Fit,
    fit_page: Option<usize>,
    page: usize,
    view: Area,
}

impl PdfViewer {
    pub fn live_place(&self) -> LivePlace {
        LivePlace {
            mode: self.mode,
            fit: self.fit,
            fit_page: self.fit_page,
            page: self.current,
            view: self.view,
        }
    }

    /// Restores view mode, fit, page, and clamped scroll offset seamlessly
    /// after an automatic on-disk PDF reload.
    pub fn restore_live_place(&mut self, place: LivePlace) -> Task<PdfMessage> {
        let LivePlace {
            mode,
            fit,
            fit_page,
            page,
            view,
        } = place;
        self.mode = mode;
        self.fit = fit;
        self.fit_page = fit_page.filter(|&page| page < self.page_count());
        let last = self.info.page_sizes.len().saturating_sub(1);
        let clamped_page = page.min(last);
        self.current = clamped_page;
        if view.width > 1.0 && view.height > 1.0 {
            self.view.width = view.width;
            self.view.height = view.height;
        }
        self.relayout(clamped_page);
        let max_x = (self.layout.content.width - self.view.width).max(0.0);
        let max_y = (self.layout.content.height - self.view.height).max(0.0);
        let (x, y) = if clamped_page != page {
            self.layout
                .page_area(clamped_page)
                .map(|area| (area.x.clamp(0.0, max_x), area.y.clamp(0.0, max_y)))
                .unwrap_or((0.0, 0.0))
        } else {
            (view.x.clamp(0.0, max_x), view.y.clamp(0.0, max_y))
        };
        let from_origin = (self.view.x, self.view.y);
        self.view.x = x;
        self.view.y = y;
        self.pending_scroll_to = Some((from_origin, (x, y)));
        self.requests.push(Request::ScrollTo { x, y });
        self.settle_across();
        self.schedule()
    }
}
