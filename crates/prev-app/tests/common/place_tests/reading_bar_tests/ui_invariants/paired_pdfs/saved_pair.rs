use super::*;
use prev_pdf::engine::Engine;

pub(super) struct SavedPair {
    docs: [DocId; 2],
    paths: [PathBuf; 2],
    before: [Vec<u8>; 2],
}

impl SavedPair {
    pub(super) fn of(app: &mut App, docs: [DocId; 2]) -> Self {
        let paths = docs.map(|doc| app.prev.pdf_mut(doc).unwrap().path().to_owned());
        let before = paths.each_ref().map(|path| std::fs::read(path).unwrap());
        Self {
            docs,
            paths,
            before,
        }
    }

    pub(super) fn check(&self, app: &mut App, where_to: &str, pages: (usize, usize)) {
        for doc in self.docs {
            if app.prev.save_state(doc) != SaveState::Saved {
                let save = app.prev.start_saving(doc);
                app.absorb(save);
                finish(app);
                assert_eq!(app.prev.save_state(doc), SaveState::Saved);
            }
        }
        let [source, receiver] = &self.paths;
        let mut left: Vec<_> = (1..=12).map(|n| (612, n)).collect();
        let mut right: Vec<_> = (1..=5).map(|n| (540, n)).collect();
        if pages.0 == 11 {
            left.remove(0);
        } else {
            assert_eq!(std::fs::read(source).unwrap(), self.before[0]);
        }
        if where_to == "reorder" {
            right.rotate_right(1);
        } else if pages.1 == 6 {
            right.insert(if where_to.contains("gap") { 0 } else { 5 }, (612, 1));
        } else {
            assert_eq!(std::fs::read(receiver).unwrap(), self.before[1]);
        }
        assert_eq!(sheets(source), left, "{where_to}");
        assert_eq!(sheets(receiver), right, "{where_to}");
    }
}

fn sheets(path: &Path) -> Vec<(u32, usize)> {
    let pdf = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
    let sizes = pdf.page_sizes().unwrap();
    let number = |page| {
        let text = pdf.display(page).unwrap().text().unwrap();
        let words = text.text(text.select_all().unwrap());
        words.trim().parse().unwrap()
    };
    let pages = sizes.iter().enumerate();
    pages.map(|(n, s)| (s.width as u32, number(n))).collect()
}
