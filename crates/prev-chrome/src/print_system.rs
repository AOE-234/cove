//! Printing: Windows' print box, then each chosen page drawn by MuPDF at the
//! printer's own sharpness.

use std::path::Path;

use prev_pdf::engine::{Document, Engine, PageDisplay};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_windows::print::{self as system, Printer, Trouble};

use crate::i18n::Describe;

fn failed(error: String) -> String {
    crate::fl!("print-failed", error = error)
}

fn open(path: &Path) -> Result<(Box<dyn Document>, usize), String> {
    let document = MupdfEngine
        .open(path)
        .map_err(|error| failed(error.describe()))?;
    let count = document
        .page_count()
        .map_err(|error| failed(error.describe()))?;
    Ok((document, count))
}

/// Prints the PDF at `path` through the print box, named `title` in the
/// queue. Returns once Windows has the job or the reader called it off, so
/// it runs on a thread of its own.
pub fn print(path: &Path, title: &str) -> Result<(), String> {
    let (document, count) = open(path)?;
    if count == 0 {
        return Ok(());
    }
    let window = prev_windows::window::in_use().ok_or_else(|| crate::fl!("print-no-window"))?;
    let asked = system::ask(window, count as u32)
        .map_err(|error| crate::fl!("print-dialog-failed", error = error.to_string()))?;
    match asked {
        Some((printer, pages)) => run(&*document, printer, title, &pages),
        None => Ok(()),
    }
}

fn run(document: &dyn Document, on: Printer, title: &str, pages: &[usize]) -> Result<(), String> {
    let open = |page| {
        let display = document.display(page).map_err(|error| error.describe())?;
        Ok(((display.size().width, display.size().height), display))
    };
    let draw = |display: std::sync::Arc<dyn PageDisplay>, scale: f32| {
        let size = display.size();
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: (size.width * scale).ceil() as u32,
            height: (size.height * scale).ceil() as u32,
        };
        let drawn = display
            .render(scale, whole)
            .map_err(|error| error.describe())?;
        Ok((drawn.width, drawn.height, drawn.pixels))
    };
    on.print(title, pages, open, draw).map_err(|trouble| {
        failed(match trouble {
            Trouble::NotStarted => crate::fl!("print-job-not-started"),
            Trouble::Stopped => crate::fl!("print-printer-stopped"),
            Trouble::Page(error) => error,
        })
    })
}
