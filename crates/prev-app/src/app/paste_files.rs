//! ⌘V with files copied in Finder. A menu names them and offers what Cove
//! does with files dropped on it or opened. Until a row is chosen nothing
//! happens, and then only to the document that was in front at ⌘V.

use super::*;
use paired::Choice;
use pdf_window::{DropTarget, MenuPlace, PastePlace};
use settings::OpenSeveral;

const WIDTH: f32 = 236.;

/// A copied file, as it was when Paste found it.
#[derive(Debug, Clone)]
pub struct Copied {
    path: PathBuf,
    /// Its disk and its number there; none when it was gone.
    id: Option<(u64, u64)>,
    folder: bool,
    kind: Option<FileKind>,
}

/// Where a copied picture goes: on a page, or on a photo by its number.
#[derive(Debug, Clone)]
pub enum Spot {
    Page(MenuPlace),
    Photo(usize),
}

/// The same once Paste is chosen. Saving and closing wait for it.
enum Landing {
    Page(PastePlace),
    Photo(image_window::DropPhoto),
}

impl Landing {
    fn paste(self, doc: DocId, picture: prev_pdf::engine::Bitmap) -> Message {
        match self {
            Self::Page(place) => {
                let clip = prev::paste::Clip::Image(picture);
                Message::Pdf(doc, pdf_window::Message::Pasted(place, Ok(clip)))
            }
            Self::Photo(photo) => {
                Message::Image(doc, image_window::Message::PastePicture(photo, picture))
            }
        }
    }
}

/// What Paste found, for the document that was in front.
#[derive(Debug, Clone)]
pub struct Found {
    pub(super) doc: DocId,
    /// Where a right-click asked for it, in window points.
    at: Option<iced::Point>,
    spot: Option<Spot>,
    files: Vec<Copied>,
}

fn number(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    path.metadata().ok().map(|info| (info.dev(), info.ino()))
}

fn look(path: PathBuf) -> Copied {
    use std::os::darwin::fs::MetadataExt;
    /// `<sys/stat.h>`: the file's contents are still in iCloud.
    const SF_DATALESS: u32 = 0x4000_0000;
    let info = path.metadata().ok();
    let away = info
        .as_ref()
        .is_some_and(|i| i.st_flags() & SF_DATALESS != 0);
    // Reading one would wait for its download, so its name has to do.
    let read = if away {
        Ok(None)
    } else {
        filetype::detect_path(&path).map_err(|error| error.to_string())
    };
    Copied {
        id: number(&path),
        folder: info.is_some_and(|info| info.is_dir()),
        kind: tab_open::named::or_by_name(read, &path).ok().flatten(),
        path,
    }
}

/// The files, if each is still the one the menu named and its contents can
/// go on a page. This downloads those in iCloud, away from the window.
fn check(files: &[Copied]) -> Result<Vec<PathBuf>, String> {
    let check = |file: &Copied| {
        if number(&file.path) != file.id {
            return Err(prev::fl!("rename-missing"));
        }
        match filetype::detect_path(&file.path) {
            Ok(kind) if becomes_pages(kind) => Ok(file.path.clone()),
            Ok(_) => Err(prev::fl!("app-cannot-open")),
            Err(error) => Err(prev::fl!("app-cannot-read", error = error.to_string())),
        }
    };
    files.iter().map(check).collect()
}

fn becomes_pages(kind: Option<FileKind>) -> bool {
    matches!(
        kind,
        Some(FileKind::Pdf | FileKind::Image(_) | FileKind::Svg)
    )
}

fn picture(path: &Path) -> Option<prev_pdf::engine::Bitmap> {
    let Ok(Some(FileKind::Image(format))) = filetype::detect_path(path) else {
        return None;
    };
    prev::paste::decode(&std::fs::read(path).ok()?, format)
}

/// The menu, its rows as they were when it opened, and the one that is lit.
#[derive(Debug, Clone)]
pub struct Menu {
    found: Found,
    rows: Vec<(Icon, String, WindowPick)>,
    lit: std::cell::Cell<usize>,
}

impl Prev {
    /// Closes the menus of files pasted, or only those left from another tab.
    pub(super) fn close_paste_menus(&mut self, stale: bool) {
        for window in self.windows.values_mut() {
            let front = window.active_tab().id;
            window.menu.take_if(|menu| match &menu.target {
                WindowMenuTarget::Files(menu) => !stale || menu.found.doc != front,
                _ => false,
            });
        }
    }

    /// Start, Markdown and a page not shown yet have no Paste of their own.
    pub(super) fn paste_copied(&self, doc: DocId) -> Task<Message> {
        prev::paste::copied_files()
            .map_or_else(Task::none, |files| self.paste_files(doc, files, None, None))
    }

    /// Finds out what was copied, away from the window.
    pub(super) fn paste_files(
        &self,
        doc: DocId,
        files: prev::paste::CopiedFiles,
        spot: Option<Spot>,
        at: Option<iced::Point>,
    ) -> Task<Message> {
        let look = prev::bg::spawn(move || files.paths().into_iter().map(look).collect());
        Task::perform(look, move |files| {
            Message::FilesPasted(Found {
                doc,
                at,
                spot: spot.clone(),
                files: files.unwrap_or_default(),
            })
        })
    }

    /// Brings up the menu, if the document is still in front.
    pub(super) fn files_pasted(&mut self, found: Found) -> Task<Message> {
        let Some(id) = self.front_window(found.doc) else {
            return Task::none();
        };
        if found.files.iter().all(|file| file.id.is_none()) {
            self.say_on(found.doc, prev::fl!("rename-missing"));
        } else if !(found.files.iter()).any(|file| file.folder || file.kind.is_some()) {
            self.say_on(found.doc, prev::fl!("app-cannot-open"));
        } else {
            let window = &self.windows[&id];
            let rows = self.paste_rows(window, &found);
            // On Start, the way Return opens several files there.
            let usual = WindowPick::OpenSeveral(self.settings.open_several);
            let start = matches!(window.active_tab().content, Content::Start(_));
            let lit = rows.iter().position(|row| start && row.2 == usual);
            let area = window.card_area();
            let middle = iced::Point::new(area.center_x() - WIDTH / 2., area.y + area.height * 0.3);
            let at = found.at.unwrap_or(middle);
            let lit = lit.unwrap_or(0).into();
            let target = WindowMenuTarget::Files(Menu { found, rows, lit });
            self.windows.get_mut(&id).unwrap().menu = Some(WindowMenu { at, target });
        }
        Task::none()
    }

    /// The window that shows `doc` with nothing over it.
    fn front_window(&self, doc: DocId) -> Option<window::Id> {
        let (id, _) = self.locate(doc)?;
        self.document_keyboard_available(doc).then_some(id)
    }

    /// What fits these files here, the likeliest first.
    fn paste_rows(&self, window: &Window, found: &Found) -> Vec<(Icon, String, WindowPick)> {
        use WindowPick::*;
        let front = &window.active_tab().content;
        let start = matches!(front, Content::Start(_));
        let one = found.files.len() == 1;
        let picture = matches!(found.files[0].kind, Some(FileKind::Image(_)));
        let pages = found.files.iter().all(|file| becomes_pages(file.kind));
        let paste = match found.spot {
            Some(Spot::Page(_)) if one && picture => Some(prev::fl!("menu-paste-on-page")),
            Some(Spot::Photo(_)) if one && picture => Some(prev::fl!("menu-paste")),
            _ => None,
        };
        let pdf = match front {
            Content::Document(document) => document.pdf.as_ref(),
            _ => None,
        };
        let split = if start {
            found.files.len() == 2
        } else {
            one && (window.choosing().is_some() || window.split_targets(false).is_some())
        };
        let tabs = OpenSeveral(settings::OpenSeveral::Tabs);
        let windows = OpenSeveral(settings::OpenSeveral::SeparateWindows);
        let beside = OpenSeveral(settings::OpenSeveral::SplitView);
        let here = match (start, one) {
            (true, true) => (Icon::FileOpen, prev::fl!("app-start-menu-open"), Open),
            (false, true) => (Icon::Stacks, pdf_window::JOIN_TITLE[0].into(), tabs),
            (_, false) => (Icon::Stacks, prev::fl!("app-start-menu-open-tabs"), tabs),
        };
        let (apart, windows) = if one {
            (pdf_window::NEW_WINDOW_TITLE[0].into(), NewWindow)
        } else {
            (prev::fl!("app-start-menu-open-windows"), windows)
        };
        let split_label = prev::fl!("app-start-menu-open-split");
        let combine_label = shortcuts::title(Action::CombineFiles).into();
        let combine = pages && !one && !self.combining();
        [
            paste.map(|label| (Icon::ContentPaste, label, Paste)),
            Some(here),
            Some((Icon::OpenInNew, apart, windows)),
            split.then_some((Icon::TwoPager, split_label, beside)),
            (pages && pdf.is_some_and(|pdf| pdf.viewer().is_some()))
                .then(|| (Icon::NoteAdd, pdf_window::ADD_TITLE[0].into(), AddPages)),
            combine.then_some((Icon::PictureAsPdf, combine_label, Combine)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub(super) fn paste_menu<'a>(
        &'a self,
        id: window::Id,
        body: Element<'a, Message>,
        at: iced::Point,
        menu: &'a Menu,
    ) -> Element<'a, Message> {
        use ui::reading::{self as bar, document};
        let heading = match menu.found.files.as_slice() {
            [file] => {
                let name = trash::name_of(&file.path);
                let folder = file.path.parent().map(trash::name_of);
                let room = WIDTH - 2. * document::MENU_INSET - 4.;
                let size = bar::MENU_HEADING_SIZE;
                let (label, _) = bar::file_label(&name, folder.as_deref(), size, room);
                let label = document::menu_label(label);
                bar::recent_reveal(label, name, &file.path, bar::FilePlacement::Menu)
            }
            files => document::menu_label(format!("{} files", files.len())),
        };
        let row = |(icon, label, pick): &(Icon, String, WindowPick)| {
            (*icon, label.clone(), Message::WindowMenu(id, Some(*pick)))
        };
        bar::choice_menu(
            body,
            at,
            heading,
            menu.rows.iter().map(row).collect(),
            &menu.lit,
            WIDTH,
            [
                Message::Nothing,
                Message::WindowMenu(id, None),
                Message::WindowMenuEscape(id),
            ],
        )
    }

    fn landing(&self, doc: DocId, spot: Spot) -> Option<Landing> {
        let Content::Document(document) = &self.tab(doc)?.content else {
            return None;
        };
        Some(match spot {
            Spot::Page(place) => Landing::Page(document.pdf.as_ref()?.paste_chosen(place)?),
            Spot::Photo(index) => Landing::Photo(document.images.as_ref()?.paste_chosen(index)),
        })
    }

    /// Nothing was pasted, for a reason. A tab that waited to close for it
    /// stays, so that the reason can be read.
    pub(super) fn paste_refused(&mut self, doc: DocId, why: String) -> Task<Message> {
        let closing = self.closing.contains_key(&doc);
        if closing {
            self.stop_closing(doc);
        }
        self.say_on(doc, why);
        if closing {
            return self.focus_doc(doc);
        }
        Task::none()
    }

    pub(super) fn paste_pick(&mut self, menu: Menu, pick: WindowPick) -> Task<Message> {
        let found = menu.found;
        let Some(id) = self.front_window(found.doc) else {
            return Task::none();
        };
        let Found {
            doc, spot, files, ..
        } = found;
        let window = &self.windows[&id];
        let start = matches!(window.active_tab().content, Content::Start(_));
        let paths: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
        let stopped = || prev::fl!("pdf-pasting-stopped");
        match pick {
            WindowPick::Open => self.open_from(paths, OpenFrom::Start(id)),
            WindowPick::OpenSeveral(how) if start => {
                self.open_several(paths, id, how, filetype::detect_path)
            }
            WindowPick::OpenSeveral(OpenSeveral::Tabs) => {
                self.open_from(paths, OpenFrom::Strip(id))
            }
            WindowPick::OpenSeveral(OpenSeveral::SplitView) => {
                let item = Choice::Files(Ok(paths));
                match (window.choosing(), window.split_targets(false)) {
                    (Some(choosing), _) => self.choose(choosing.ticket, item),
                    (None, Some([_, right, ..])) => self.open_on_side(id, right, item),
                    (None, None) => Task::none(),
                }
            }
            WindowPick::OpenSeveral(how) => self.open_batch(
                paths,
                OpenFrom::NewWindow,
                filetype::detect_path,
                Some(how),
                None,
            ),
            WindowPick::NewWindow => self.open_from(paths, OpenFrom::NewWindow),
            WindowPick::Combine => self.combine_files(id, paths),
            // By the drop card's own road from here on.
            WindowPick::AddPages => {
                let place = self.drop_place(doc, 0., 0.);
                Task::perform(
                    prev::bg::spawn(move || check(&files)),
                    move |checked| match checked.unwrap_or_else(|_| Err(stopped())) {
                        Ok(paths) => Message::DropDecodedTargeted(
                            doc,
                            place,
                            prev::drag::Action::Copy,
                            prev::drag::Dropped::Files(paths),
                            false,
                            DropTarget::AddToThisPdf,
                        ),
                        Err(why) => Message::PasteRefused(doc, why),
                    },
                )
            }
            WindowPick::Paste => {
                let Some(landing) = spot.and_then(|spot| self.landing(doc, spot)) else {
                    return Task::none();
                };
                Task::perform(
                    prev::bg::spawn(move || check(&files).map(|paths| picture(&paths[0]))),
                    move |read| match read.unwrap_or_else(|_| Err(stopped())) {
                        Ok(Some(picture)) => landing.paste(doc, picture),
                        Ok(None) => Message::PasteRefused(doc, prev::fl!("drag-image-unsupported")),
                        Err(why) => Message::PasteRefused(doc, why),
                    },
                )
            }
            WindowPick::Reveal
            | WindowPick::Remove
            | WindowPick::Trash
            | WindowPick::CloseTab
            | WindowPick::CloseOtherTabs => Task::none(),
        }
    }
}
