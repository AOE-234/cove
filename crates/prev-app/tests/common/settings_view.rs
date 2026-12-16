use prev::ui;
pub(crate) use prev_app::app::settings_view::*;

#[cfg(test)]
mod premium_c_tests {
    use super::*;

    #[test]
    fn storage_paths_shorten_in_the_middle_never_at_the_end() {
        let path = "~/Library/Application Support/prev-dev/signatures";
        let by = |most: usize| move |s: &str| s.chars().count() <= most;
        assert_eq!(fit_path(path, by(80)), path);
        assert_eq!(fit_path(path, by(42)), "~/Library/…/prev-dev/signatures");
        assert_eq!(fit_path(path, by(30)), "~/Library/…/signatures");
        assert_eq!(fit_path(path, by(15)), "~/…/signatures");
        let tiny = fit_path(path, by(10));
        assert!(tiny.contains('…') && tiny.chars().count() <= 10, "{tiny:?}");
        for most in 4..60 {
            let shown = fit_path(path, by(most));
            // The end of the path is always there: never cut mid-letter.
            assert!(shown == path || shown.contains('…'), "{most}: {shown:?}");
            assert!(!shown.ends_with('…'), "{most}: {shown:?}");
        }
    }

    fn contrast(a: iced::Color, b: iced::Color) -> f32 {
        let l = |c: iced::Color| {
            let f = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (x, y) = (l(a) + 0.05, l(b) + 0.05);
        x.max(y) / x.min(y)
    }

    #[test]
    fn settings_popups_and_dark_segments_have_a_visible_edge() {
        use prev::ui::scheme::{COVE_SEED, DEFAULT_SEED, theme};
        for (cove, seed) in [(true, COVE_SEED), (false, DEFAULT_SEED)] {
            for dark in [false, true] {
                let t = theme("Check".into(), seed, dark, cove);
                let scheme = ui::Scheme::of(&t);
                let edge = contrast(field_edge(&t), scheme.chrome);
                assert!(
                    edge >= 3.0,
                    "pop-up edge cove={cove} dark={dark}: {edge:.2}"
                );
                if dark {
                    let well = scheme.surface_container_highest;
                    let chosen = prev::ui::reading::chosen_segment_edge(&t);
                    let segment = contrast(chosen, well);
                    assert!(segment >= 3.0, "segment edge cove={cove}: {segment:.2}");
                }
            }
        }
    }
}
