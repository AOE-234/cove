use super::*;

pub fn hold_worker(pdf: &PdfWindow, limit: Duration) -> impl FnOnce() + use<> {
    hold_document(pdf.document().unwrap(), limit)
}

pub fn hold_document(
    document: &prev_pdf::worker::DocumentHandle,
    limit: Duration,
) -> impl FnOnce() + use<> {
    let (entered, busy) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let hold = document.export(
        prev_pdf::engine::ExportOptions::default(),
        Box::new(move |_| {
            entered.send(()).unwrap();
            released
                .recv_timeout(limit)
                .map_err(|error| error.to_string())
        }),
    );
    busy.recv_timeout(limit).unwrap();
    move || {
        release.send(()).unwrap();
        prev_pdf::worker::flatten(iced::futures::executor::block_on(hold)).unwrap();
    }
}
