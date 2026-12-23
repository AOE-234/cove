//! Navigation tools: go to a page or image, and scroll to a place on a PDF page.

use iced::Task;
use prev::control::Error;
use prev::image::window as image_window;
use prev::pdf::layout::Fit;
use prev::pdf::viewer::PdfMessage;
use prev::pdf::window as pdf_window;
use prev_pdf::geometry;
use serde::Deserialize;

use super::read::{Shown, invalid, not_for, page_num};
use super::{Answer, DocId, Kind, Output, Tool, tool, window_schema};
use crate::app::{Message, Prev};

pub(super) fn tools() -> Vec<Tool> {
    vec![
        tool(
            "go_to_page",
            "Go to a page",
            Kind::View,
            "Shows a PDF page from its top, or in an image window the image with that number.",
            || {
                window_schema(
                    &[(
                        "page",
                        "integer",
                        "The page, or the image in an image window, from 1.",
                    )],
                    &["page"],
                )
            },
            go_to_page,
        ),
        tool(
            "scroll_to",
            "Show a place on a page",
            Kind::View,
            "Centers a point of a PDF page, in points from its top-left corner, in the window, \
             optionally at a zoom, as when showing the user what is being talked about.",
            || {
                window_schema(
                    &[
                        ("page", "integer", "The page, from 1."),
                        ("x", "number", "Points from the page's left edge."),
                        ("y", "number", "Points from the page's top edge."),
                        (
                            "zoom_percent",
                            "number",
                            "A zoom in percent, such as 200; the zoom stays as it is if left out.",
                        ),
                    ],
                    &["page", "x", "y"],
                )
            },
            scroll_to,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GoToPage {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    page: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollTo {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    page: usize,
    x: f32,
    y: f32,
    zoom_percent: Option<f32>,
}

fn go_to_page(app: &mut Prev, input: GoToPage, answer: &Answer) -> Result<Task<Message>, Error> {
    let (id, target) = match app.shown(input.doc)? {
        (id, Shown::Pdf(viewer)) => (id, Ok(viewer.page_count())),
        (id, Shown::Image(images)) => (id, Err(images.paths().count())),
        (id, shown) => return Err(not_for(app, id, shown.what(), "go_to_page")),
    };
    let window = app.doc_window_number(id);
    match target {
        Ok(pages) => {
            let page = page_num(input.page, pages)?;
            answer.send(Ok(Output::Text(format!(
                "Window {window} shows page {}.",
                input.page
            ))));
            Ok(app.update(Message::Pdf(
                id,
                pdf_window::Message::Viewer(PdfMessage::GoTo { page, point: None }),
            )))
        }
        Err(count) => {
            if !(1..=count).contains(&input.page) {
                return Err(invalid(format!(
                    "The window has {count} images; there is no image {}.",
                    input.page
                )));
            }
            let index = app
                .images_mut(id)
                .and_then(|images| images.index_at(input.page - 1))
                .ok_or_else(|| invalid(format!("The window has no image {}.", input.page)))?;
            answer.send(Ok(Output::Text(format!(
                "Window {window} shows image {}.",
                input.page
            ))));
            Ok(app.update(Message::Image(id, image_window::Message::Select(index))))
        }
    }
}

fn scroll_to(app: &mut Prev, input: ScrollTo, answer: &Answer) -> Result<Task<Message>, Error> {
    let (id, pages) = match app.shown(input.doc)? {
        (id, Shown::Pdf(viewer)) => (id, viewer.page_count()),
        (id, shown) => return Err(not_for(app, id, shown.what(), "scroll_to")),
    };
    let page = page_num(input.page, pages)?;
    let fit = input
        .zoom_percent
        .map(|percent| Fit::Zoom(percent.clamp(10.0, 6400.0) / 100.0));
    answer.send(Ok(Output::Text(format!(
        "Window {} shows page {} around ({}, {}).",
        app.doc_window_number(id),
        input.page,
        input.x,
        input.y
    ))));
    Ok(app.update(Message::Pdf(
        id,
        pdf_window::Message::Viewer(PdfMessage::Show {
            page,
            point: geometry::Point::new(input.x, input.y),
            fit,
        }),
    )))
}
