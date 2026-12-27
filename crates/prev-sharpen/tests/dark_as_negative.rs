use prev_sharpen::{Choice, Settings, restore};
use std::sync::atomic::AtomicBool;

const GREEN: [u8; 3] = [0, 204, 68];
const SIDE: usize = 48;

fn rescued(color: impl Fn(usize) -> [u8; 3]) -> Vec<[u8; 3]> {
    let bytes: Vec<u8> = (0..SIDE * SIDE).flat_map(|i| color(i % SIDE)).collect();
    let on = Settings {
        rescue: Choice::On,
        ..Default::default()
    };
    let out = restore::<3>(&bytes, SIDE, 1, on, &AtomicBool::new(false)).unwrap();
    assert_eq!(out.len(), bytes.len());
    out.as_chunks::<3>().0.to_vec()
}

#[test]
fn a_flat_color_stays_as_it_is() {
    for pixel in rescued(|_| GREEN) {
        let off = pixel.iter().zip(GREEN).map(|(a, b)| a.abs_diff(b)).max();
        assert!(off.unwrap() <= 2, "{pixel:?}");
    }
}

#[test]
fn as_much_black_as_white_keeps_its_order() {
    let out = rescued(|x| [[0; 3], GREEN, [255; 3]][x / 16]);
    let middle = SIDE * SIDE / 2;
    let (black, white) = (out[middle + 8][1], out[middle + 40][1]);
    assert!(white > black.saturating_add(100), "{black} {white}");
}
