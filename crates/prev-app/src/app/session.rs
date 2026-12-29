//! Clean-quit restoration and the independent, in-memory Reopen Closed Tab
//! stack. Entries describe the file as the viewer last read or saved it.
//! Never look up a new identity at close: a replacement at the old name
//! must not inherit a reading position or become a reopening candidate.
use super::*;
use prev_store::atomic::FileIdentity;
use prev_store::session::{self as saved, Frame, Reference, View};
use std::collections::{BTreeSet, VecDeque};

pub mod check;
pub mod displays;
pub mod restore;

const HISTORY: usize = 24;

#[derive(Default)]
pub struct Session {
    pub store: saved::Store,
    pub error: Option<String>,
    pub closed: VecDeque<Closed>,
    pending: Option<(Request, iced::task::Handle)>,
    /// Ends the wait for files at a launch.
    alone: Option<iced::futures::channel::oneshot::Sender<()>>,
    pub ticket: u64,
    pub sleeping: BTreeMap<DocId, Ready>,
    pub opening: BTreeMap<DocId, Opening>,
    markdown_scroll: BTreeMap<DocId, f32>,
    pub photos: BTreeMap<DocId, BTreeMap<PathBuf, Photo>>,
    forgotten: BTreeSet<DocId>,
}

pub struct Closed {
    group: saved::Window,
    slot: Option<(window::Id, usize)>,
}

struct Request {
    windows: Vec<saved::Window>,
    intent: Intent,
}

impl Request {
    /// Keep the worker's inputs and the ordered answers in lockstep.
    fn files(&self) -> impl Iterator<Item = (&Reference, View)> {
        self.windows
            .iter()
            .flat_map(|window| &window.tabs)
            .flat_map(|tab| tab.files.iter().map(|file| (file, tab.view)))
    }
}

#[derive(Clone, Copy)]
enum Intent {
    Launch,
    Reopen(Option<(window::Id, usize)>),
}

pub struct Ready {
    pub tab: saved::Tab,
    pub kinds: Vec<FileKind>,
}

// Until the first reply verifies the file, the session owns the reader.
// The tab can still be moved or closed, but has no document to act on.
// Filmstrips verify each picture separately, including off-screen ones.
pub struct Opening {
    tab: saved::Tab,
    reader: Reader,
}

enum Reader {
    Pdf(Box<PdfWindow>),
    Markdown(Box<MarkdownWindow>),
    Photos,
}

pub struct Photo {
    identity: FileIdentity,
    restoring: bool,
}

impl Session {
    pub fn enabled(&self) -> bool {
        self.store.enabled()
    }

    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn is_opening(&self, doc: DocId) -> bool {
        self.opening.contains_key(&doc)
    }

    pub(super) fn probed_photos(&mut self, doc: DocId, files: BTreeMap<PathBuf, FileIdentity>) {
        let pending = self.photos.entry(doc).or_default();
        pending.extend(files.into_iter().map(|(path, identity)| {
            (
                path,
                Photo {
                    identity,
                    restoring: false,
                },
            )
        }));
    }

    pub(super) fn sleeping_owner(&self, path: &Path) -> Option<DocId> {
        self.sleeping.iter().find_map(|(&doc, ready)| {
            ready
                .tab
                .files
                .iter()
                .any(|file| file.path == path)
                .then_some(doc)
        })
    }

    pub(super) fn forget_tab(&mut self, doc: DocId) {
        self.sleeping.remove(&doc);
        self.opening.remove(&doc);
        self.markdown_scroll.remove(&doc);
        self.photos.remove(&doc);
        self.forgotten.remove(&doc);
    }

    pub(super) fn cancel_launch(&mut self) {
        if matches!(
            self.pending.as_ref().map(|(p, _)| p.intent),
            Some(Intent::Launch)
        ) {
            self.pending = None;
        }
    }

    /// No files come with this launch, so nothing is left to wait for.
    pub(super) fn launched_alone(&mut self) {
        if let Some(tell) = self.alone.take() {
            let _ = tell.send(());
        }
    }

    fn check(&mut self, request: Request) -> Task<Message> {
        self.ticket += 1;
        let ticket = self.ticket;
        let launch = matches!(request.intent, Intent::Launch).then(|| {
            let (tell, alone) = iced::futures::channel::oneshot::channel();
            self.alone = Some(tell);
            alone
        });
        let files = request.files().map(|(file, _)| file.clone()).collect();
        let (task, handle) = Task::perform(check::files(files, launch), move |kinds| {
            Message::SessionChecked(ticket, kinds)
        })
        .abortable();
        self.pending = Some((request, handle.abort_on_drop()));
        task
    }
}

fn frame(window: &Window) -> Option<Frame> {
    let (size, position) = if window.fullscreen {
        window.windowed_frame?
    } else {
        (window.size, window.position)
    };
    Some(Frame {
        width: size.width,
        height: size.height,
        origin: position.map(|at| [at.x, at.y]),
    })
}

impl Prev {
    pub(super) fn remember_frame(&self, window: &Window) -> std::io::Result<()> {
        if matches!(window.active_tab().content, Content::Start(_)) {
            return Ok(());
        }
        frame(window).map_or(Ok(()), |frame| self.session.store.remember_frame(frame))
    }

    pub fn open_at_launch(&mut self, paths: Vec<PathBuf>, path: Option<PathBuf>) -> Task<Message> {
        self.session.store = saved::Store::new(path);
        let windows = match self.session.store.begin() {
            Ok(windows) => windows,
            Err(_) => {
                self.session.error = Some(prev::fl!("settings-session-error"));
                vec![]
            }
        };
        #[cfg(feature = "public-updates")]
        if let Some(file) = &self.updates.restore {
            match saved::restart::read(file) {
                Ok(groups) if !groups.is_empty() => {
                    self.updates.extra = paths;
                    return self.session.check(Request {
                        windows: groups,
                        intent: Intent::Launch,
                    });
                }
                Ok(_) => {
                    let _ = saved::restart::restored(file);
                    self.updates.restore = None;
                }
                Err(_) => self.session.error = Some(prev::fl!("settings-session-error")),
            }
        }
        if !paths.is_empty() || windows.is_empty() {
            return self.open_paths(paths);
        }
        self.session.check(Request {
            windows,
            intent: Intent::Launch,
        })
    }

    pub(super) fn set_session_enabled(&mut self, enabled: bool) {
        if self.session.store.set_enabled(enabled).is_err() {
            self.session.error = Some(prev::fl!("settings-session-error"));
            return;
        }
        self.session.error = None;
        self.session.forgotten.clear();
        if !enabled {
            self.session.closed.clear();
            self.session.pending = None;
        }
    }

    pub(super) fn clear_session_history(&mut self) {
        self.session.closed.clear();
        self.session.pending = None;
        if self.session.enabled() {
            // Keep the preference, but don't put cleared paths straight
            // back on disk at quit. A freshly opened tab gets a new ID.
            self.session.forgotten.extend(self.all_docs());
        }
    }

    pub fn snapshot_tab(&self, tab: &Tab) -> Option<saved::Tab> {
        if self.session.forgotten.contains(&tab.id) {
            return None;
        }
        if let Some(ready) = self.session.sleeping.get(&tab.id) {
            return Some(ready.tab.clone());
        }
        let Content::Document(document) = &tab.content else {
            return None;
        };
        let single = |path: &Path, identity, view| saved::Tab {
            files: vec![Reference {
                path: path.to_owned(),
                identity,
            }],
            current: 0,
            view,
        };
        let opening = self.session.opening.get(&tab.id).map(|entry| &entry.tab);
        let snapshot = if let Some(pdf) = &document.pdf {
            if pdf.is_image_mode() {
                return None;
            }
            pdf.file_stamp().map(|stamp| {
                single(
                    pdf.path(),
                    pdf_file_identity(stamp),
                    View::Pdf {
                        place: pdf.session_place(),
                    },
                )
            })
        } else if let Some(md) = &document.markdown {
            md.session_file().map(|(stamp, outline)| {
                let (size, full_width) = md.reading_preferences();
                single(
                    md.path(),
                    stamp.clone(),
                    View::Markdown {
                        y: self
                            .session
                            .markdown_scroll
                            .get(&tab.id)
                            .copied()
                            .unwrap_or_else(|| md.scroll_place()),
                        size,
                        full_width,
                        outline,
                    },
                )
            })
        } else if let Some(images) = &document.images {
            let mut revisions: BTreeMap<_, _> = images.session_files().collect();
            let pending = self.session.photos.get(&tab.id);
            let files: Vec<_> = images
                .paths()
                .filter_map(|path| {
                    let identity = revisions
                        .remove(path)
                        .or_else(|| pending?.get(path).map(|photo| photo.identity.clone()))?;
                    Some(Reference {
                        path: path.to_owned(),
                        identity,
                    })
                })
                .collect();
            files
                .iter()
                .position(|f| f.path == images.current_path())
                .map(|current| {
                    let zoomed = match opening {
                        Some(saved::Tab {
                            files,
                            current,
                            view: View::Photos { zoomed, .. },
                        }) if files[*current].path == images.current_path() => *zoomed,
                        _ => images.scroll_place().map(|(x, y)| [images.zoom(), x, y]),
                    };
                    saved::Tab {
                        files,
                        current,
                        view: View::Photos {
                            zoomed,
                            listed_only: !images.folder_discovery_requested(),
                        },
                    }
                })
        } else {
            None
        };
        snapshot.or_else(|| opening.cloned()).filter(|s| {
            s.files
                .iter()
                .all(|f| f.path.is_absolute() && f.path.to_str().is_some())
        })
    }

    pub fn snapshot_window(&self, window: &Window) -> Option<saved::Window> {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (index, tab) in window.tabs.iter().enumerate() {
            if let Some(saved) = self.snapshot_tab(tab) {
                if index <= window.active {
                    active = tabs.len();
                }
                tabs.push(saved);
            }
        }
        (!tabs.is_empty()).then(|| saved::Window {
            tabs,
            active,
            frame: frame(window),
        })
    }

    /// Called only on the two accepted Quit paths, after the final recheck
    /// for edits. No pending save is ever treated as a restore operation.
    pub(super) fn finish_session(&mut self) -> std::io::Result<()> {
        self.session.pending = None;
        #[cfg(feature = "public-updates")]
        let restart = self.updates.restart_path();
        #[cfg(not(feature = "public-updates"))]
        let restart: Option<PathBuf> = None;
        let mut windows = self
            .windows
            .iter()
            .filter(|(_, window)| !window.closing_native)
            .collect::<Vec<_>>();
        // Back to front. A never-focused window belongs behind the focused ones.
        windows.sort_by_key(|(id, _)| {
            (
                self.focused == Some(**id),
                self.focus_order.iter().position(|other| other == *id),
            )
        });
        // A failed geometry preference must never prevent saving the session
        // or preparing a restart. Report it after the session write on Quit.
        let geometry = windows
            .iter()
            .rev()
            .find(|(_, w)| matches!(w.active_tab().content, Content::Document(_)))
            .map_or(Ok(()), |(_, front)| self.remember_frame(front));
        if !self.session.enabled() && restart.is_none() {
            return geometry;
        }
        // Clear Recents keeps open files out of the list of the last session,
        // not out of what a restart opens again a moment later.
        let forgotten = (restart.is_some()).then(|| std::mem::take(&mut self.session.forgotten));
        let groups = windows
            .into_iter()
            .filter_map(|(_, window)| self.snapshot_window(window))
            .collect();
        if let Some(forgotten) = forgotten {
            self.session.forgotten = forgotten;
        }
        #[cfg(feature = "public-updates")]
        if let Some(path) = restart {
            saved::restart::save(&path, groups)?;
            return self.session.store.finish(vec![]);
        }
        self.session.store.finish(groups).and(geometry)
    }

    /// One entry per completed close. Closing an entire window preserves
    /// the group as a single action. A moved tab never comes through here.
    pub(super) fn remember_closed(&mut self, id: window::Id, index: Option<usize>) {
        if self.quit_in_progress() {
            return;
        }
        let Some(window) = self.windows.get(&id) else {
            return;
        };
        let group = if let Some(index) = index {
            let Some(tab) = self.snapshot_tab(&window.tabs[index]) else {
                return;
            };
            saved::Window {
                frame: frame(window),
                tabs: vec![tab],
                active: 0,
            }
        } else {
            let Some(group) = self.snapshot_window(window) else {
                return;
            };
            group
        };
        self.session.closed.push_front(Closed {
            group,
            slot: index.map(|index| (id, index)),
        });
        self.session.closed.truncate(HISTORY);
    }

    pub fn can_reopen_closed(&self) -> bool {
        !self.session.closed.is_empty()
            && !self.session.checking()
            && !self.quit_in_progress()
            && !self
                .focused
                .and_then(|id| self.windows.get(&id))
                .is_some_and(|window| window.settings_open)
    }

    pub(super) fn reopen_closed(&mut self) -> Task<Message> {
        if !self.can_reopen_closed() {
            return Task::none();
        }
        let Some(Closed { group, slot }) = self.session.closed.pop_front() else {
            return Task::none();
        };
        self.session.check(Request {
            windows: vec![group],
            intent: Intent::Reopen(slot),
        })
    }
}
