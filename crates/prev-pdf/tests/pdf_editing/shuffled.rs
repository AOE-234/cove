use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, edit_doc, markup_of, note, open_handle, page_edit, page_text, qpdf_check,
    qpdf_whole_file, save_handle, set_field,
};
use crate::random::Rng;
use prev_pdf::annotation::Annotation;
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Size;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, PageOutcome};
use std::path::Path;

const STUDENTS: usize = 6;

#[derive(Clone, Debug, Default, PartialEq)]
struct Sheet {
    words: String,
    size: (i32, i32),
    notes: Vec<(String, (i32, i32))>,
    fields: Vec<(String, String)>,
}

enum Undo {
    Mark(usize, Box<Edit>),
    Field(usize, String, String),
    Pages(PageEdit),
}

fn class_test() -> Vec<u8> {
    let page = |student: usize| 5 + 3 * student;
    let list = |of: &dyn Fn(usize) -> usize, students: std::ops::Range<usize>| -> String {
        students
            .map(|student| format!("{} 0 R ", of(student)))
            .collect()
    };
    let half = STUDENTS / 2;
    let group = |entries: &str, students: std::ops::Range<usize>| {
        format!(
            "<< /Type /Pages /Parent 2 0 R /Count {half} /Kids [{}] {entries} \
/Resources << /Font << /F1 1000 0 R >> >> >>",
            list(&page, students)
        )
    };
    let font = 5 + 3 * STUDENTS;
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /DR << /Font << /Helv 1000 0 R >> >> >> >>",
            list(&|student| page(student) + 2, 0..STUDENTS)
        ),
        format!("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count {STUDENTS} >>"),
        group("/MediaBox [0 0 400 500]", 0..half),
        group("/MediaBox [0 0 600 300] /Rotate 90", half..STUDENTS),
    ];
    for student in 0..STUDENTS {
        let number = page(student);
        let words = format!("BT /F1 12 Tf 40 40 Td (student {student}) Tj ET");
        objects.extend([
            format!(
                "<< /Type /Page /Parent {} 0 R /Contents {} 0 R /Annots [{} 0 R] >>",
                3 + student / half,
                number + 1,
                number + 2
            ),
            String::from_utf8(stream_object("", words.as_bytes())).unwrap(),
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade {student}) /F 4 \
/DA (/Helv 12 Tf 0 g) /P {number} 0 R /Rect [200 200 300 220] >>"
            ),
        ]);
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let objects: Vec<Vec<u8>> = objects
        .into_iter()
        .map(|object| {
            object
                .replace("1000 0 R", &format!("{font} 0 R"))
                .into_bytes()
        })
        .collect();
    assemble_pdf(&objects)
}

fn notes_in(marks: Vec<Annotation>) -> Vec<(String, (i32, i32))> {
    let place = |mark: &Annotation| (mark.rect.x0.round() as i32, mark.rect.y0.round() as i32);
    let mut notes: Vec<_> = marks
        .into_iter()
        .map(|mark| (mark.contents.clone(), place(&mark)))
        .collect();
    notes.sort();
    notes
}

fn sheets(path: &Path) -> Vec<Sheet> {
    let document = MupdfEngine.open(path).unwrap();
    assert!(!document.was_repaired());
    (0..document.page_count().unwrap())
        .map(|page| {
            let display = document.display(page).unwrap();
            let size = document.page_size(page).unwrap();
            let words = page_text(&*display);
            let fields = document.fields(page).unwrap();
            assert!(
                fields.iter().all(|field| words.contains(&field.value)),
                "{words}"
            );
            Sheet {
                words: words.chars().take("student 0".len()).collect(),
                size: (size.width.round() as i32, size.height.round() as i32),
                notes: notes_in(document.annotations(page).unwrap()),
                fields: fields
                    .into_iter()
                    .map(|field| (field.name, field.value))
                    .collect(),
            }
        })
        .collect()
}

struct Grading {
    handle: DocumentHandle,
    sheets: Vec<Sheet>,
    undo: Vec<(Undo, Vec<Sheet>)>,
    said: Vec<String>,
}

impl Grading {
    fn say(&mut self, kind: &str) -> String {
        self.said.push(format!("{kind}{:04}x", self.said.len()));
        self.said.last().unwrap().clone()
    }

    fn marks(&self, page: usize) -> Vec<Annotation> {
        markup_of(&self.handle, page).annotations
    }

    fn step(&mut self, rng: &mut Rng) {
        let page = rng.usize(self.sheets.len());
        let before = self.sheets.clone();
        let marks = self.marks(page);
        let undo = match rng.usize(9) {
            0..=2 => {
                let mark = note(&self.say("mark"), 20. + rng.usize(200) as f32);
                edit_doc(&self.handle, page, Edit::Add(mark.clone(), None));
                Undo::Mark(page, Box::new(Edit::Remove(mark.id)))
            }
            3 if !marks.is_empty() => {
                let old = marks[rng.usize(marks.len())].clone();
                let mut mark = old.translated(rng.usize(30) as f32, 7.);
                mark.contents = self.say("mark");
                edit_doc(&self.handle, page, Edit::Update(mark, None));
                Undo::Mark(page, Box::new(Edit::Update(old, None)))
            }
            4 if !marks.is_empty() => {
                let id = marks[rng.usize(marks.len())].id.clone();
                let removed = edit_doc(&self.handle, page, Edit::Remove(id)).unwrap();
                Undo::Mark(page, Box::new(Edit::Restore(removed)))
            }
            5 if !self.sheets[page].fields.is_empty() => {
                let (name, old) = self.sheets[page].fields[0].clone();
                let grade = self.say("grade");
                set_field(&self.handle, page, &name, &grade);
                self.sheets[page].fields[0].1 = grade;
                Undo::Field(page, name, old)
            }
            6 if self.sheets.len() > 2 => {
                let mut pages = vec![page, rng.usize(self.sheets.len())];
                pages.sort_unstable();
                pages.dedup();
                for page in pages.iter().rev() {
                    self.sheets.remove(*page);
                }
                let edit = page_edit(&self.handle, PageEdit::Remove(pages));
                let PageOutcome::Removed(removed) = edit.outcome else {
                    panic!("nothing to undo");
                };
                Undo::Pages(PageEdit::Restore(removed))
            }
            7 => {
                let size = Size {
                    width: 210.,
                    height: 330.,
                };
                page_edit(&self.handle, PageEdit::InsertBlank { at: page, size });
                let blank = Sheet {
                    size: (210, 330),
                    ..Sheet::default()
                };
                self.sheets.insert(page, blank);
                Undo::Pages(PageEdit::Remove(vec![page]))
            }
            _ => {
                let mut order: Vec<usize> = (0..self.sheets.len()).collect();
                let moved = order.remove(page);
                order.insert(rng.usize(self.sheets.len()), moved);
                let mut back = vec![0; order.len()];
                for (now, was) in order.iter().enumerate() {
                    back[*was] = now;
                }
                self.sheets = order.iter().map(|page| before[*page].clone()).collect();
                page_edit(&self.handle, PageEdit::Reorder(order));
                Undo::Pages(PageEdit::Reorder(back))
            }
        };
        if let Undo::Mark(page, _) = undo {
            self.sheets[page].notes = notes_in(self.marks(page));
        }
        self.undo.push((undo, before));
    }

    fn undo(&mut self) {
        let Some((undo, before)) = self.undo.pop() else {
            return;
        };
        match undo {
            Undo::Mark(page, edit) => drop(edit_doc(&self.handle, page, *edit)),
            Undo::Field(page, name, old) => set_field(&self.handle, page, &name, &old),
            Undo::Pages(edit) => drop(page_edit(&self.handle, edit)),
        }
        self.sheets = before;
    }

    fn save_and_compare(&self, path: &Path, moment: &str) {
        for (page, sheet) in self.sheets.iter().enumerate() {
            assert_eq!(
                notes_in(self.marks(page)),
                sheet.notes,
                "{moment}, page {page}"
            );
            assert_eq!(
                cove_fields(&self.handle, page),
                sheet.fields,
                "{moment}, page {page}"
            );
        }
        save_handle(&self.handle, path);
        assert_eq!(sheets(path), self.sheets, "{moment}");
    }

    fn assert_nothing_old_is_left(&self, path: &Path) {
        qpdf_check(path);
        let whole = qpdf_whole_file(path);
        let shown: Vec<&String> = (self.sheets.iter())
            .flat_map(|sheet| {
                let notes = sheet.notes.iter().map(|(words, _)| words);
                notes.chain(sheet.fields.iter().map(|(_, value)| value))
            })
            .collect();
        for words in &self.said {
            assert_eq!(whole.contains(words), shown.contains(&words), "{words}");
        }
    }
}

#[test]
fn shuffled_grading_keeps_every_mark_and_answer_on_its_own_page() {
    let original = class_test();
    for round in 0..12 {
        let mut rng = Rng::new(0xc06e_0045 + round);
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "class.pdf", &original);
        let mut grading = Grading {
            handle,
            sheets: sheets(&path),
            undo: Vec::new(),
            said: Vec::new(),
        };
        assert_eq!(grading.sheets.len(), STUDENTS);
        assert_eq!(grading.sheets[STUDENTS - 1].size, (300, 600));
        for step in 0..40 {
            if rng.usize(4) == 0 {
                grading.undo();
            } else {
                grading.step(&mut rng);
            }
            if rng.usize(6) == 0 {
                grading.save_and_compare(&path, &format!("round {round}, step {step}"));
            }
        }
        grading.save_and_compare(&path, &format!("round {round}, end"));
        grading.assert_nothing_old_is_left(&path);
        while !grading.undo.is_empty() {
            grading.undo();
        }
        grading.save_and_compare(&path, &format!("round {round}, all undone"));
        grading.assert_nothing_old_is_left(&path);
    }
}
