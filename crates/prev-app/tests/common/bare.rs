/// prev with previews of recent files on or off, without its menu bar,
/// settings file or windows.
pub(super) fn bare(recent_previews: bool) -> Prev {
    let mut prev = Prev::with_settings(prev_test_kit::settings(), None, None);
    prev.settings.show_recent_previews = recent_previews;
    prev
}
