//! Printing: the print box, and pages drawn on a printer.

use crate::{Wide, bitmap, clipboard::bytes_of, io_error};
use std::io;
use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError, GlobalFree, HWND};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DEVMODEW, DIB_RGB_COLORS, DM_ORIENTATION, DM_OUT_BUFFER, DMORIENT_LANDSCAPE,
    DMORIENT_PORTRAIT, DeleteDC, GetDeviceCaps, HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY,
    ResetDCW, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows::Win32::Graphics::Printing::{
    ClosePrinter, DocumentPropertiesW, OpenPrinterW, PRINTER_HANDLE,
};
use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Controls::Dialogs::{
    PD_HIDEPRINTTOFILE, PD_NOCURRENTPAGE, PD_NOSELECTION, PD_PAGENUMS, PD_RESULT_PRINT,
    PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGEXW, PRINTPAGERANGE, PrintDlgExW,
    START_PAGE_GENERAL,
};
use windows::core::{PCWSTR, w};

/// The most dots to an inch of paper pages are drawn at: sharp, at a few
/// tens of megabytes a page.
const MOST_DOTS: f32 = 300.;
const MOST_RANGES: usize = 16;

/// A printer ready to draw on.
pub struct Printer {
    canvas: HDC,
    /// Its settings, in the driver's own form.
    settings: Vec<u8>,
    /// Whether the reader chose it, and is there to change their mind.
    chosen: bool,
}

impl Drop for Printer {
    fn drop(&mut self) {
        // SAFETY: made for us and given back once.
        let _ = unsafe { DeleteDC(self.canvas) };
    }
}

/// Why nothing, or not all, was printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Windows did not take the job.
    NotStarted,
    /// The printer stopped part way.
    Stopped,
    /// A page could not be drawn.
    Page(String),
}

/// Asks which printer and pages, in front of `window`. Pages count from
/// zero; nothing when the reader changed their mind.
pub fn ask(window: usize, count: u32) -> io::Result<Option<(Printer, Vec<usize>)>> {
    let mut ranges = [PRINTPAGERANGE::default(); MOST_RANGES];
    ranges[0] = PRINTPAGERANGE {
        nFromPage: 1,
        nToPage: count,
    };
    let mut about = PRINTDLGEXW {
        lStructSize: size_of::<PRINTDLGEXW>() as u32,
        hwndOwner: HWND(window as *mut _),
        Flags: PD_RETURNDC
            | PD_NOSELECTION
            | PD_NOCURRENTPAGE
            | PD_HIDEPRINTTOFILE
            | PD_USEDEVMODECOPIESANDCOLLATE,
        nPageRanges: 1,
        nMaxPageRanges: MOST_RANGES as u32,
        lpPageRanges: ranges.as_mut_ptr(),
        nMinPage: 1,
        nMaxPage: count,
        nCopies: 1,
        nStartPage: START_PAGE_GENERAL,
        ..Default::default()
    };
    // SAFETY: the record and ranges live through the call; what it hands
    // back is copied or kept, and freed once.
    let printer = unsafe {
        let _ = OleInitialize(None);
        PrintDlgExW(&mut about).map_err(io_error)?;
        let settings = if about.hDevMode.is_invalid() {
            None
        } else {
            bytes_of(about.hDevMode)
        };
        let _ = GlobalFree(Some(about.hDevMode));
        let _ = GlobalFree(Some(about.hDevNames));
        (!about.hDC.is_invalid()).then(|| Printer {
            canvas: about.hDC,
            settings: settings.unwrap_or_default(),
            chosen: true,
        })
    };
    if about.dwResultAction != PD_RESULT_PRINT {
        return Ok(None);
    }
    let chosen: Vec<(u32, u32)> = if about.Flags.0 & PD_PAGENUMS.0 != 0 {
        ranges[..about.nPageRanges as usize]
            .iter()
            .map(|range| (range.nFromPage, range.nToPage))
            .collect()
    } else {
        vec![(1, count)]
    };
    Ok(printer.map(|printer| (printer, pages_in(&chosen, count))))
}

/// The pages, from zero, in ranges that count from one, in their order.
fn pages_in(ranges: &[(u32, u32)], count: u32) -> Vec<usize> {
    ranges
        .iter()
        .flat_map(|&(from, to)| from.min(to).max(1)..=from.max(to).min(count))
        .map(|page| page as usize - 1)
        .collect()
}

/// A printer by its name, with its own settings.
pub fn named(name: &str) -> Option<Printer> {
    let name = Wide::new(name);
    // SAFETY: the settings get the room the driver asks for, and the
    // printer is let go again.
    unsafe {
        let mut settings = Vec::new();
        let mut printer = PRINTER_HANDLE::default();
        if OpenPrinterW(name.as_ptr(), &mut printer, None).is_ok() {
            let size = DocumentPropertiesW(None, printer, name.as_ptr(), None, None, 0);
            if size > 0 {
                // Whole numbers, so the record sits as it should.
                let mut room = vec![0u64; (size as usize).div_ceil(8)];
                let mode = room.as_mut_ptr().cast::<DEVMODEW>();
                let got = DocumentPropertiesW(
                    None,
                    printer,
                    name.as_ptr(),
                    Some(mode),
                    None,
                    DM_OUT_BUFFER.0,
                );
                if got >= 0 {
                    settings =
                        std::slice::from_raw_parts(room.as_ptr().cast(), size as usize).to_vec();
                }
            }
            let _ = ClosePrinter(printer);
        }
        let canvas = CreateDCW(w!("WINSPOOL"), name.as_ptr(), PCWSTR::null(), None);
        (!canvas.is_invalid()).then_some(Printer {
            canvas,
            settings,
            chosen: false,
        })
    }
}

/// Where a page goes in the room a sheet has, keeping its shape: left,
/// top, width, height. `dots` are the printer's to the inch, across and
/// down, which some printers have more of one way.
fn fit(
    (width, height): (f32, f32),
    room: (i32, i32),
    (across, down): (f32, f32),
) -> (i32, i32, i32, i32) {
    let scale = (room.0 as f32 / across / width).min(room.1 as f32 / down / height);
    let (w, h) = (
        (width * scale * across).round() as i32,
        (height * scale * down).round() as i32,
    );
    ((room.0 - w) / 2, (room.1 - h) / 2, w, h)
}

/// Turns red, green, blue and how solid into what the printer takes, on
/// white.
fn on_white(rgba: &mut [u8]) {
    let over = |c: u8, a: u8| {
        ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a)) + 127) / 255) as u8
    };
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        *pixel = [over(b, a), over(g, a), over(r, a), 0];
    }
}

impl Printer {
    /// Turns the sheet to a page's own way round.
    unsafe fn turn(&mut self, landscape: bool) {
        if self.settings.len() < size_of::<DEVMODEW>() {
            return;
        }
        let mut room = vec![0u64; self.settings.len().div_ceil(8)];
        // SAFETY: the driver's record, copied to where it sits as it
        // should, changed and copied back.
        unsafe {
            let bytes = room.as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(self.settings.as_ptr(), bytes, self.settings.len());
            let mode = room.as_mut_ptr().cast::<DEVMODEW>();
            let way = if landscape {
                DMORIENT_LANDSCAPE
            } else {
                DMORIENT_PORTRAIT
            };
            let now = &mut (*mode).Anonymous1.Anonymous1.dmOrientation;
            if (*mode).dmFields.0 & DM_ORIENTATION.0 == 0 || *now == way as i16 {
                return;
            }
            *now = way as i16;
            ResetDCW(self.canvas, mode);
            std::ptr::copy_nonoverlapping(
                bytes.cast_const(),
                self.settings.as_mut_ptr(),
                self.settings.len(),
            );
        }
    }

    /// Prints `pages`. Each is opened by `open`, which also gives its size in
    /// points, once its turn comes, and drawn by `draw` at so many pixels to
    /// the point. Returns once Windows has the whole job, or the reader
    /// called it off where a printer that makes files asks for a name.
    pub fn print<P>(
        mut self,
        title: &str,
        pages: &[usize],
        open: impl Fn(usize) -> Result<((f32, f32), P), String>,
        draw: impl Fn(P, f32) -> Result<(u32, u32, Vec<u8>), String>,
    ) -> Result<(), Trouble> {
        let title = Wide::new(title);
        let about = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: title.as_ptr(),
            ..Default::default()
        };
        // SAFETY: the calls follow the order printing goes in, and each
        // picture lives through the call that draws it.
        unsafe {
            if StartDocW(self.canvas, &about) <= 0 {
                return if self.chosen && GetLastError() == ERROR_CANCELLED {
                    Ok(())
                } else {
                    Err(Trouble::NotStarted)
                };
            }
            let stop = |canvas, trouble| {
                AbortDoc(canvas);
                Err(trouble)
            };
            for &page in pages {
                let (size, page) = match open(page) {
                    Ok(page) => page,
                    Err(error) => return stop(self.canvas, Trouble::Page(error)),
                };
                self.turn(size.0 > size.1);
                let canvas = self.canvas;
                let can = |what| GetDeviceCaps(Some(canvas), what);
                let dots = (can(LOGPIXELSX) as f32, can(LOGPIXELSY) as f32);
                let (x, y, w, h) = fit(size, (can(HORZRES), can(VERTRES)), dots);
                // As fine as the sheet shows it: a photo's own page can be a
                // yard wide.
                let sharpness = dots.0.min(dots.1).clamp(72., MOST_DOTS);
                let scale = w as f32 / dots.0 * sharpness / size.0;
                let (across, down, mut pixels) = match draw(page, scale) {
                    Ok(picture) => picture,
                    Err(error) => return stop(canvas, Trouble::Page(error)),
                };
                if StartPage(canvas) <= 0 {
                    return stop(canvas, Trouble::Stopped);
                }
                SetStretchBltMode(canvas, HALFTONE);
                let (across, down) = (across as i32, down as i32);
                let info = bitmap::header(across, down);
                on_white(&mut pixels);
                let drawn = StretchDIBits(
                    canvas,
                    x,
                    y,
                    w,
                    h,
                    0,
                    0,
                    across,
                    down,
                    Some(pixels.as_ptr().cast()),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                if drawn <= 0 || EndPage(canvas) <= 0 {
                    return stop(canvas, Trouble::Stopped);
                }
            }
            if EndDoc(self.canvas) <= 0 {
                return Err(Trouble::Stopped);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_ranges_become_pages_in_order() {
        assert_eq!(pages_in(&[(1, 3)], 10), [0, 1, 2]);
        assert_eq!(pages_in(&[(5, 5), (3, 2)], 10), [4, 1, 2]);
        assert_eq!(pages_in(&[(8, 20)], 10), [7, 8, 9]);
    }

    #[test]
    fn a_page_keeps_its_shape_in_the_middle_of_the_sheet() {
        // Letter on a sheet of A4's shape is as wide as it can be.
        let (x, y, width, height) = fit((612., 792.), (4800, 7000), (600., 600.));
        assert_eq!((x, width), (0, 4800));
        assert!(height <= 7000 && y * 2 + height == 7000);
        // A printer with twice the dots down as across.
        let sheet = fit((612., 792.), (2400, 6600), (300., 600.));
        assert_eq!(sheet, (0, 194, 2400, 6212));
    }

    #[test]
    fn clear_parts_print_white() {
        let mut pixels = [10, 20, 30, 255, 0, 0, 0, 0];
        on_white(&mut pixels);
        assert_eq!(pixels, [30, 20, 10, 0, 255, 255, 255, 0]);
    }
}
