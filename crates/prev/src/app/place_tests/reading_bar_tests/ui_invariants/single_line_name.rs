//! A name with nothing written under it sits on the bar's middle, level
//! with the tools, not above an empty second line.
use super::*;

/// Every format's top bar is 54 pt tall.
const MIDDLE: f32 = 27.;

#[test]
fn ui_invariant_a_photo_name_alone_sits_on_the_bars_middle() {
    let mut wide = photo_app(900.);
    let name = label_bounds(&mut wide, "lab-bench.png").expect("the photo's name");
    let details = label_bounds(&mut wide, "320 × 240 · PNG").expect("its size and format");
    let middle = (name.y + details.y + details.height) / 2.;
    assert!(
        (middle - MIDDLE).abs() <= 1.5,
        "a name over its details is centred on the bar: {name:?} over {details:?}"
    );

    // A narrow window leaves no room for the details.
    let mut narrow = photo_app(420.);
    assert!(label_bounds(&mut narrow, "320 × 240 · PNG").is_none());
    let name = label_bounds(&mut narrow, "lab-bench.png").expect("the photo's name");
    assert!(
        (name.center_y() - MIDDLE).abs() <= 1.,
        "the name alone sits {:.1} pt from the bar's middle: {name:?}",
        name.center_y() - MIDDLE
    );
}
