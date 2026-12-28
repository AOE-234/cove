//! Sends one PDF out of Cove in every way and says what it asked for, so
//! that other programs can compare the results with the original.
//! Usage: ways_out FILE FOLDER [PASSWORD]
//! Each line: what was done, what Cove said, the page meant, the word, the
//! letters that may go, the place, the size of the page.
#![allow(
    clippy::disallowed_methods,
    reason = "Only copies in a throwaway folder"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, FieldKind, Kind, new_id};
use prev_pdf::engine::{ExportOptions, Marks};
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, DocumentInfo, Edit, Opened, PageEdit, Writer, flatten};

const WAYS: [&str; 9] = [
    "untouched",
    "corner",
    "word",
    "whole page",
    "flat",
    "one page",
    "deleted",
    "note elsewhere",
    "typed",
];
const TYPED: &str = "88";

#[derive(Default)]
pub struct Asked {
    pub page: usize,
    pub word: String,
    pub under: String,
    place: Option<Rect>,
    size: String,
}

/// One way out: what Cove said, and what it was asked for.
pub struct Sent {
    pub way: &'static str,
    pub said: String,
    pub asked: Asked,
}

struct Paper {
    handle: DocumentHandle,
    info: DocumentInfo,
}

fn text<T, E: std::fmt::Display>(result: Result<T, E>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

fn open(path: &Path, password: Option<&String>) -> Result<Paper, String> {
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.to_owned());
    let info = match text(flatten(block_on(opened)))? {
        Opened::Ready(info) => info,
        Opened::NeedsPassword => {
            let password = password.ok_or("locked")?.clone();
            text(flatten(block_on(handle.authenticate(password))))?.ok_or("locked")?
        }
    };
    Ok(Paper { handle, info })
}

fn write_to(path: &Path) -> Writer {
    let path = path.to_owned();
    Box::new(move |bytes| text(std::fs::write(&path, bytes)))
}

fn touches(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn around(places: impl Iterator<Item = Rect>) -> Option<Rect> {
    places.reduce(|a, b| {
        Rect::new(
            a.x0.min(b.x0),
            a.y0.min(b.y0),
            a.x1.max(b.x1),
            a.y1.max(b.y1),
        )
    })
}

impl Paper {
    /// The lines of a page: each letter with its place.
    fn lines(&self, page: usize) -> Result<Vec<Vec<(char, Rect)>>, String> {
        let shown = text(flatten(block_on(self.handle.display(page))))?;
        let layout = text(shown.text())?;
        let letters = |line: &prev_pdf::text::TextLine| {
            let place = |c: &prev_pdf::text::TextChar| (c.character, c.quad.bounds());
            line.chars.iter().map(place).collect()
        };
        Ok(layout.lines.iter().map(letters).collect())
    }

    /// The longest plain word that is on the page once.
    fn word(&self, page: usize) -> Result<(String, Rect), String> {
        let lines = self.lines(page)?;
        let words: Vec<(String, Rect)> = lines
            .iter()
            .flat_map(|line| line.split(|(letter, _)| !letter.is_ascii_alphanumeric()))
            .filter_map(|word| {
                let place = around(word.iter().map(|(_, place)| *place))?;
                Some((word.iter().map(|(letter, _)| *letter).collect(), place))
            })
            .collect();
        let once = |word: &str| words.iter().filter(|(other, _)| other == word).count() == 1;
        let long = words
            .iter()
            .filter(|(word, _)| word.len() >= 5 && once(word));
        long.max_by_key(|(word, _)| word.len())
            .cloned()
            .ok_or_else(|| "nothing to mark".into())
    }

    fn free_corner(&self, page: usize) -> Result<Rect, String> {
        let size = self.info.page_sizes[page];
        let lines = self.lines(page)?;
        let (right, bottom) = (size.width - 8., size.height - 8.);
        [(2., 2.), (right, 2.), (2., bottom), (right, bottom)]
            .into_iter()
            .map(|(x, y)| Rect::new(x, y, x + 6., y + 6.))
            .find(|place| {
                let near = Rect::new(place.x0 - 2., place.y0 - 2., place.x1 + 2., place.y1 + 2.);
                !(lines.iter().flatten()).any(|(_, letter)| touches(letter, &near))
            })
            .ok_or_else(|| "nothing to mark".into())
    }

    fn redact(&self, asked: &mut Asked, place: Rect) -> Result<(), String> {
        let lines = self.lines(asked.page)?;
        let under = lines.iter().flatten().filter(|(_, at)| touches(at, &place));
        asked.under = under.map(|(letter, _)| *letter).collect();
        asked.place = Some(place);
        let mark = Annotation::new(new_id(), Kind::Redact, place);
        self.edit(asked.page, Edit::Add(mark, None))?;
        self.pages(PageEdit::ApplyRedactions)
    }

    fn edit(&self, page: usize, edit: Edit) -> Result<(), String> {
        text(flatten(block_on(self.handle.edit(page, edit)))).map(drop)
    }

    fn pages(&self, edit: PageEdit) -> Result<(), String> {
        text(flatten(block_on(self.handle.pages(edit)))).map(drop)
    }

    /// Writes an answer in the first text field that takes one.
    fn fill(&self, asked: &mut Asked) -> Result<(), String> {
        for page in 0..self.info.page_sizes.len().min(5) {
            let markup = text(flatten(block_on(self.handle.markup(page))))?;
            let field = markup.fields.into_iter().find(|field| {
                matches!(
                    field.kind,
                    FieldKind::Text {
                        password: false,
                        ..
                    }
                ) && field.fillable()
                    && field.max_len.is_none_or(|most| most >= TYPED.len())
            });
            if let Some(field) = field {
                (asked.page, asked.word) = (page, TYPED.into());
                asked.place = Some(field.rect);
                asked.under = field.value;
                let (id, value) = (field.id, TYPED.into());
                return self.edit(page, Edit::SetField { id, value });
            }
        }
        Err("nothing to type in".into())
    }
}

fn send(way: &str, paper: &Paper, target: &Path, asked: &mut Asked) -> Result<(), String> {
    let handle = &paper.handle;
    let count = paper.info.page_sizes.len();
    match way {
        "untouched" => {
            // What opening a window reads.
            let _ = block_on(handle.outline());
            for page in 0..count.min(3) {
                let _ = block_on(handle.display(page));
                let _ = block_on(handle.markup(page));
                let _ = block_on(handle.links(page));
            }
        }
        "corner" => {
            let place = paper.free_corner(0)?;
            paper.redact(asked, place)?;
        }
        "word" => {
            let (word, place) = paper.word(0)?;
            asked.word = word;
            paper.redact(asked, place)?;
        }
        "whole page" => {
            let size = paper.info.page_sizes[0];
            paper.redact(asked, Rect::new(0., 0., size.width, size.height))?;
        }
        "flat" => {
            let marks = Marks::Flatten;
            let options = ExportOptions {
                marks,
                ..ExportOptions::default()
            };
            return text(flatten(block_on(handle.export(options, write_to(target)))));
        }
        "one page" => {
            asked.page = count / 2;
            let bytes = text(flatten(block_on(handle.extract(vec![asked.page]))))?;
            return text(std::fs::write(target, bytes));
        }
        "deleted" => {
            asked.page = count / 2;
            if count < 2 {
                return Err("only one page".into());
            }
            paper.pages(PageEdit::Remove(vec![asked.page]))?;
        }
        "note elsewhere" => {
            let place = Rect::new(20., 20., 40., 40.);
            let mut note = Annotation::new(new_id(), Kind::Note, place);
            note.contents = "GRADE".into();
            asked.place = Some(place);
            paper.edit(0, Edit::Add(note, None))?;
        }
        _ => paper.fill(asked)?,
    }
    text(flatten(block_on(handle.save(write_to(target)))))
}

/// Sends `source` out in every way, each copy named after its way in `folder`.
pub fn send_out(source: &Path, folder: &Path, password: Option<&String>) -> Vec<Sent> {
    let sent = |way: &'static str| {
        let target = folder.join(format!("{way}.pdf"));
        let mut asked = Asked::default();
        let done = open(source, password).and_then(|paper| {
            if paper.info.page_sizes.is_empty() {
                return Err("no pages".into());
            }
            send(way, &paper, &target, &mut asked)?;
            let page = paper.info.page_sizes[asked.page];
            asked.size = format!("{} {}", page.width, page.height);
            Ok(())
        });
        let said = match done {
            Ok(()) if target.exists() => "written".into(),
            Ok(()) => "nothing to write".into(),
            Err(error) => error.replace(['\t', '\n', '\r'], " "),
        };
        Sent { way, said, asked }
    };
    WAYS.into_iter().map(sent).collect()
}

fn main() {
    let mut given = std::env::args().skip(1);
    let (Some(file), Some(folder)) = (given.next(), given.next()) else {
        eprintln!("usage: ways_out FILE FOLDER [PASSWORD]");
        std::process::exit(2);
    };
    let (folder, password) = (PathBuf::from(folder), given.next());
    let source = folder.join("opened.pdf");
    if let Err(error) = std::fs::copy(&file, &source) {
        eprintln!("{error}");
        std::process::exit(2);
    }
    for Sent { way, said, asked } in send_out(&source, &folder, password.as_ref()) {
        let place = asked.place.map_or(String::new(), |p| {
            format!("{} {} {} {}", p.x0, p.y0, p.x1, p.y1)
        });
        let under: String = (asked.under.chars())
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .collect();
        println!(
            "{way}\t{said}\t{}\t{}\t{under}\t{place}\t{}",
            asked.page, asked.word, asked.size
        );
    }
}
