use super::*;

#[test]
fn a_window_gone_mid_drag_drops_nothing() {
    let mut s = setup("Student A.pdf", None);
    let before = std::fs::read(&s.target_path).unwrap();
    let add = s.card(true);
    s.move_on(add);
    s.settle();
    s.driver.prev.windows.remove(&s.source);
    s.move_to(add);
    s.let_go();
    s.save_target();
    assert_eq!(s.pages(s.target), 1);
    assert_eq!(std::fs::read(&s.target_path).unwrap(), before);
}

#[test]
fn release_rejects_a_newly_hidden_target_for_add_and_join() {
    for row in [false, true] {
        let mut s = setup("Release.pdf", None);
        let source_before = std::fs::read(&s.source_path).unwrap();
        let target_before = std::fs::read(&s.target_path).unwrap();
        let pointer = if row {
            draw_target_row(&s);
            s.on_target(Point::new(220.0, 70.0))
        } else {
            s.card(true)
        };
        s.move_to(pointer);
        wait_for_choice(&mut s.driver, s.target);
        TEST_HIDDEN.with(|h| h.borrow_mut().push(s.target));
        TEST_BUTTON.set(false);
        let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
        s.driver.send(Message::WindowDropTick(serial));
        assert!(s.driver.run_until(Duration::from_secs(30), |d| {
            d.prev.window_drop.is_none() && d.prev.motions.is_empty()
        }));
        TEST_HIDDEN.with(|h| h.borrow_mut().clear());
        assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);
        assert_eq!(s.driver.tabs(s.target).len(), 1);
        assert_eq!(s.pages(s.target), 1);
        assert_eq!(std::fs::read(&s.source_path).unwrap(), source_before);
        assert_eq!(std::fs::read(&s.target_path).unwrap(), target_before);
        assert!(s.driver.prev.window_drop.is_none() && s.driver.prev.motions.is_empty());
        TEST_POINTER.set(None);
    }
}
