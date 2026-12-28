use super::*;

#[test]
fn pages_put_in_before_a_failure_go_again() {
    let mut document = PdfDocument::new().unwrap();
    for width in [100., 200., 300.] {
        let at = page_count(&document).unwrap();
        document.new_page_at(at as i32, width, 90.).unwrap();
    }
    let widths = |document: &PdfDocument| -> Vec<f32> {
        (0..page_count(document).unwrap())
            .map(|at| document.load_page(at as i32).unwrap().bounds().unwrap())
            .map(|page| page.width())
            .collect()
    };
    let stopped = adding_pages(&mut document, 1, |document| {
        document.new_page_at(1, 10., 10.)?;
        document.new_page_at(2, 20., 20.)?;
        Err(Error::Engine("the third page is damaged".into()))
    });
    assert!(stopped.is_err());
    assert_eq!(widths(&document), [100., 200., 300.]);
}
