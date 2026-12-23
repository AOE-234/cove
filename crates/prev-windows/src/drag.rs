//! Drag and drop between windows and programs.

use crate::clipboard::{Format, bytes_of, memory_of};
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use windows::Win32::Foundation::{
    COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    E_NOTIMPL, HWND, OLE_E_ADVISENOTSUPPORTED, POINT, POINTL, S_OK, SIZE,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink,
    IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0,
    TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropSource,
    IDropSource_Impl, IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize,
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, IDragSourceHelper, IDropTargetHelper, SHCreateStdEnumFmtEtc, SHDRAGIMAGE,
    SHDoDragDrop,
};
use windows::core::{BOOL, Error, HRESULT, Interface, Ref, implement, s, w};

/// What letting go does with the thing dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Nothing,
    Copy,
    Move,
    Link,
}

impl Effect {
    fn code(self) -> DROPEFFECT {
        match self {
            Self::Nothing => DROPEFFECT_NONE,
            Self::Copy => DROPEFFECT_COPY,
            Self::Move => DROPEFFECT_MOVE,
            Self::Link => DROPEFFECT_LINK,
        }
    }
}

/// What the program a drag came from lets it do.
#[derive(Debug, Clone, Copy)]
pub struct Allowed(DROPEFFECT);

impl Allowed {
    pub fn permits(self, effect: Effect) -> bool {
        self.0.0 & effect.code().0 != 0
    }
}

/// The thing dragged, in each form it comes in.
pub struct Offer<'a>(&'a IDataObject);

fn request(format: Format, index: i32, how: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: how,
    }
}

const MEMORY: u32 = TYMED_HGLOBAL.0 as u32;
const STREAM: u32 = TYMED_ISTREAM.0 as u32;

impl Offer<'_> {
    pub fn has(&self, format: Format) -> bool {
        // SAFETY: the request lives through the call.
        unsafe { self.0.QueryGetData(&request(format, -1, MEMORY)) == S_OK }
    }

    pub fn read(&self, format: Format) -> Option<Vec<u8>> {
        self.read_item(format, -1)
    }

    /// One of several of a kind, as a mail program offers its attachments.
    pub fn read_item(&self, format: Format, index: i32) -> Option<Vec<u8>> {
        // SAFETY: the data is read as the kind it says it is, then given
        // back as OLE asks.
        unsafe {
            let mut medium = self
                .0
                .GetData(&request(format, index, MEMORY | STREAM))
                .ok()?;
            let read = match medium.tymed {
                MEMORY => bytes_of(medium.u.hGlobal),
                STREAM => (*medium.u.pstm).as_ref().and_then(|stream| {
                    let mut all = Vec::new();
                    let mut part = vec![0u8; 64 * 1024];
                    loop {
                        let mut got = 0;
                        let result = stream.Read(
                            part.as_mut_ptr().cast(),
                            part.len() as u32,
                            Some(&mut got),
                        );
                        // Part of a file is not the file.
                        if result.is_err() {
                            break None;
                        }
                        if got == 0 {
                            break Some(all);
                        }
                        all.extend_from_slice(&part[..got as usize]);
                    }
                }),
                _ => None,
            };
            ReleaseStgMedium(&mut medium);
            read
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Entered,
    Moved,
    Left,
    Dropped,
}

/// Told of each step of a drag over a window: where the pointer is in the
/// window, in its own units from the top left, and what is dragged. Says
/// what letting go there would do, which the pointer then shows.
pub type Handler = fn(usize, Phase, (f64, f64), Option<(&Offer<'_>, Allowed)>) -> Effect;

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    handler: Handler,
    data: RefCell<Option<IDataObject>>,
    /// Shows the dragged picture over this window too.
    picture: Option<IDropTargetHelper>,
}

impl Target {
    fn step(&self, phase: Phase, point: &POINTL, effect: *mut DROPEFFECT) -> Effect {
        let mut at = POINT {
            x: point.x,
            y: point.y,
        };
        // SAFETY: the point lives through the calls; the window is ours,
        // and OLE passes an effect to read and write.
        let (scale, allowed) = unsafe {
            let _ = ScreenToClient(self.window, &mut at);
            (
                f64::from(GetDpiForWindow(self.window).max(96)) / 96.,
                Allowed(*effect),
            )
        };
        let data = self.data.borrow().clone();
        let does = (self.handler)(
            self.window.0 as usize,
            phase,
            (f64::from(at.x) / scale, f64::from(at.y) / scale),
            data.as_ref()
                .map(Offer)
                .as_ref()
                .map(|offer| (offer, allowed)),
        );
        // SAFETY: as above.
        unsafe { *effect = does.code() };
        does
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.data.replace(data.cloned());
        let does = self.step(Phase::Entered, point, effect);
        if let (Some(picture), Ok(data)) = (&self.picture, data.ok()) {
            let at = POINT {
                x: point.x,
                y: point.y,
            };
            // SAFETY: the window and data are alive for the call.
            let _ = unsafe { picture.DragEnter(self.window, data, &at, does.code()) };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let does = self.step(Phase::Moved, point, effect);
        if let Some(picture) = &self.picture {
            // SAFETY: the point lives through the call.
            let _ = unsafe {
                picture.DragOver(
                    &POINT {
                        x: point.x,
                        y: point.y,
                    },
                    does.code(),
                )
            };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.data.replace(None);
        (self.handler)(self.window.0 as usize, Phase::Left, (0., 0.), None);
        if let Some(picture) = &self.picture {
            // SAFETY: no arguments.
            let _ = unsafe { picture.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.data.replace(data.cloned());
        let does = self.step(Phase::Dropped, point, effect);
        self.data.replace(None);
        if let (Some(picture), Ok(data)) = (&self.picture, data.ok()) {
            let at = POINT {
                x: point.x,
                y: point.y,
            };
            // SAFETY: the data and point live through the call.
            let _ = unsafe { picture.Drop(data, &at, does.code()) };
        }
        Ok(())
    }
}

/// Lets a window take drags. Call it on the window's own thread.
pub fn register(window: usize, handler: Handler) -> bool {
    let window = HWND(window as *mut _);
    // SAFETY: a live window of this thread; OLE keeps its own hold on the
    // target. A window has one target, so an earlier one goes first.
    unsafe {
        let _ = OleInitialize(None);
        let picture = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = Target {
            window,
            handler,
            data: RefCell::new(None),
            picture,
        }
        .into();
        let _ = RevokeDragDrop(window);
        RegisterDragDrop(window, &target).is_ok()
    }
}

/// Data lent to OLE: ours, and what the shell keeps beside it to draw the
/// picture under the pointer.
#[implement(IDataObject)]
struct Data {
    ours: Vec<(Format, Vec<u8>)>,
    theirs: Mutex<Vec<(FORMATETC, STGMEDIUM)>>,
}

impl Data {
    fn ours(&self, wanted: &FORMATETC) -> Option<&[u8]> {
        if wanted.tymed & MEMORY == 0 {
            return None;
        }
        let found = self
            .ours
            .iter()
            .find(|(format, _)| *format == wanted.cfFormat)?;
        Some(&found.1)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        for (_, medium) in self.theirs.get_mut().unwrap() {
            // SAFETY: taken over in SetData and given back once.
            unsafe { ReleaseStgMedium(medium) };
        }
    }
}

/// Windows' own copy. Were the program linked to its library, that would be
/// opened before `main`, and the ones it needs in turn looked for beside
/// the program.
fn copy_of(medium: &STGMEDIUM) -> windows::core::Result<STGMEDIUM> {
    type Copy = unsafe extern "system" fn(*const STGMEDIUM, *mut STGMEDIUM) -> HRESULT;
    // SAFETY: this is the function's documented form. Both media are valid
    // for the call, which gives a medium of its own.
    unsafe {
        let library = crate::system_library(w!("urlmon.dll"))?;
        let copy = GetProcAddress(library, s!("CopyStgMedium")).ok_or_else(Error::from_thread)?;
        let copy: Copy = std::mem::transmute(copy);
        let mut copied = std::mem::zeroed();
        copy(medium, &mut copied).ok()?;
        Ok(copied)
    }
}

impl IDataObject_Impl for Data_Impl {
    fn GetData(&self, wanted: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        // SAFETY: OLE passes a valid request.
        let Some(wanted) = (unsafe { wanted.as_ref() }) else {
            return Err(DV_E_FORMATETC.into());
        };
        if let Some(bytes) = self.ours(wanted) {
            return Ok(STGMEDIUM {
                tymed: MEMORY,
                u: STGMEDIUM_0 {
                    hGlobal: memory_of(bytes)?,
                },
                pUnkForRelease: ManuallyDrop::new(None),
            });
        }
        let theirs = self.theirs.lock().unwrap();
        theirs
            .iter()
            .find(|(format, _)| {
                format.cfFormat == wanted.cfFormat && format.tymed & wanted.tymed != 0
            })
            .map_or_else(|| Err(DV_E_FORMATETC.into()), |(_, medium)| copy_of(medium))
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, wanted: *const FORMATETC) -> HRESULT {
        // SAFETY: as in GetData.
        let Some(wanted) = (unsafe { wanted.as_ref() }) else {
            return DV_E_FORMATETC;
        };
        let theirs = || {
            self.theirs.lock().unwrap().iter().any(|(format, _)| {
                format.cfFormat == wanted.cfFormat && format.tymed & wanted.tymed != 0
            })
        };
        if self.ours(wanted).is_some() || theirs() {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }

    fn SetData(
        &self,
        format: *const FORMATETC,
        medium: *const STGMEDIUM,
        release: BOOL,
    ) -> windows::core::Result<()> {
        // SAFETY: OLE passes valid pointers. With `release` the medium is
        // ours to keep, so it is moved; without, it is copied.
        unsafe {
            let (Some(format), Some(lent)) = (format.as_ref(), medium.as_ref()) else {
                return Err(DV_E_FORMATETC.into());
            };
            let kept = if release.as_bool() {
                std::ptr::read(medium)
            } else {
                copy_of(lent)?
            };
            let mut theirs = self.theirs.lock().unwrap();
            if let Some(at) = theirs
                .iter()
                .position(|(known, _)| known.cfFormat == format.cfFormat)
            {
                ReleaseStgMedium(&mut theirs.swap_remove(at).1);
            }
            theirs.push((*format, kept));
        }
        Ok(())
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let mut formats: Vec<_> = self
            .ours
            .iter()
            .map(|(format, _)| request(*format, -1, MEMORY))
            .collect();
        formats.extend(
            self.theirs
                .lock()
                .unwrap()
                .iter()
                .map(|(format, _)| *format),
        );
        // SAFETY: the list lives through the call, which copies it.
        unsafe { SHCreateStdEnumFmtEtc(&formats) }
    }

    fn DAdvise(
        &self,
        _: *const FORMATETC,
        _: u32,
        _: Ref<IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(Error::from_hresult(OLE_E_ADVISENOTSUPPORTED))
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// A picture to show under the pointer.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and how solid, a byte each, colours not dimmed.
    pub rgba: Vec<u8>,
    /// Where in the picture the pointer holds it.
    pub held_at: (i32, i32),
}

/// Starts dragging `forms` with the button already down, and says at the
/// end what became of them. Windows keeps the thread that drags busy until
/// the button is let go, so it is one made for this drag, sharing the
/// window's mouse; the window goes on drawing. A finger or a pen in the
/// mouse's place drags nothing out: Windows would drop it at once, wherever
/// the mouse was left.
pub fn start(
    forms: Vec<(Format, Vec<u8>)>,
    allow_move: bool,
    picture: Option<Picture>,
    ended: impl FnOnce(Option<Effect>) + Send + 'static,
) -> bool {
    if forms.is_empty() || crate::pointer::stand_in().is_some() {
        return false;
    }
    // SAFETY: only a number.
    let window_thread = unsafe { GetCurrentThreadId() };
    std::thread::Builder::new()
        .name("drag".into())
        .spawn(move || ended(run(forms, allow_move, picture, window_thread)))
        .is_ok()
}

fn run(
    forms: Vec<(Format, Vec<u8>)>,
    allow_move: bool,
    picture: Option<Picture>,
    window_thread: u32,
) -> Option<Effect> {
    // SAFETY: OLE is set up and put away on this thread; both objects live
    // through the call that runs the drag.
    unsafe {
        OleInitialize(None).ok()?;
        let me = GetCurrentThreadId();
        let shared = AttachThreadInput(me, window_thread, true).as_bool();
        // The window took the mouse when the button went down.
        let _ = ReleaseCapture();
        let data: IDataObject = Data {
            ours: forms,
            theirs: Mutex::default(),
        }
        .into();
        if let Some(picture) = picture {
            let _ = show(&data, &picture);
        }
        let source: IDropSource = Source.into();
        let allowed = if allow_move {
            DROPEFFECT_COPY | DROPEFFECT_MOVE
        } else {
            DROPEFFECT_COPY
        };
        // This form shows Explorer's own picture when there is none.
        let done = SHDoDragDrop(None, &data, &source, allowed);
        drop(data);
        if shared {
            let _ = AttachThreadInput(me, window_thread, false);
        }
        OleUninitialize();
        match done {
            Ok(DROPEFFECT_MOVE) => Some(Effect::Move),
            Ok(DROPEFFECT_NONE) | Err(_) => None,
            Ok(_) => Some(Effect::Copy),
        }
    }
}

fn show(data: &IDataObject, picture: &Picture) -> windows::core::Result<()> {
    let bitmap = crate::bitmap::from_rgba(picture.width, picture.height, &picture.rgba)?;
    let image = SHDRAGIMAGE {
        sizeDragImage: SIZE {
            cx: picture.width as i32,
            cy: picture.height as i32,
        },
        ptOffset: POINT {
            x: picture.held_at.0,
            y: picture.held_at.1,
        },
        hbmpDragImage: bitmap,
        crColorKey: COLORREF(0xffff_ffff),
    };
    // SAFETY: the shell takes the bitmap over when it accepts the picture.
    unsafe {
        let helper: IDragSourceHelper =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
        if let Ok(helper) = helper.cast::<windows::Win32::UI::Shell::IDragSourceHelper2>() {
            // The effect's own words ("Copy to ...") beside the picture.
            let _ = helper.SetFlags(1);
        }
        let shown = helper.InitializeFromBitmap(&image, data);
        if shown.is_err() {
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(bitmap.into());
        }
        shown
    }
}
