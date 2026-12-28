fn main() {
    prev_test_kit::on_main_thread(|| {
        let main = objc2::MainThreadMarker::new().expect("test runs on the process main thread");
        objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(true, main);
        prev::title_bar_macos::disable_automatic_window_tabbing();
        assert!(!objc2_app_kit::NSWindow::allowsAutomaticWindowTabbing(main));
    });
}
