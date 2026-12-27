use mupdf::{
    ColorParams, Colorspace, Device, DisplayList, IRect, Matrix, NativeDevice, Path, Pixmap, Rect,
};

const AREA: IRect = IRect {
    x0: 0,
    y0: 0,
    x1: 50,
    y1: 50,
};

#[derive(Default)]
struct Seen {
    fills: Vec<Vec<f32>>,
    backdrops: Vec<Vec<f32>>,
}

impl NativeDevice for Seen {
    fn fill_path(
        &mut self,
        _: &Path,
        _: bool,
        _: Matrix,
        _: &Colorspace,
        color: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        self.fills.push(color.to_vec());
    }

    fn begin_mask(&mut self, _: Rect, _: bool, _: &Colorspace, bc: &[f32], _: ColorParams) {
        self.backdrops.push(bc.to_vec());
    }
}

fn area() -> Rect {
    Rect::new(0., 0., 50., 50.)
}

fn recorded(draw: impl FnOnce(&Device)) -> DisplayList {
    let device = Device::recording(area()).unwrap();
    draw(&device);
    device.finish_recording().unwrap()
}

#[test]
fn a_mask_without_a_backdrop_color_replays_and_can_be_drawn_again() {
    struct Again(Device);
    impl NativeDevice for Again {
        fn begin_mask(&mut self, r: Rect, l: bool, cs: &Colorspace, bc: &[f32], p: ColorParams) {
            self.0.begin_mask(r, l, cs, bc, p).unwrap();
        }
    }

    let rgb = Colorspace::device_rgb();
    for (luminosity, backdrop, seen) in [
        (true, &[0.25, 0.5, 0.75][..], &[0.25, 0.5, 0.75][..]),
        (true, &[], &[0.]),
        (false, &[], &[0.]),
    ] {
        let list = recorded(|device| {
            device
                .begin_mask(area(), luminosity, &rgb, backdrop, ColorParams::default())
                .unwrap();
        });
        let again = Again(Device::recording(area()).unwrap());
        let again = list.replay(again, &Matrix::IDENTITY).unwrap();
        for list in [list, again.0.finish_recording().unwrap()] {
            let pixels = Pixmap::new_with_rect(&rgb, AREA, true).unwrap();
            let screen = Device::from_pixmap(&pixels).unwrap();
            screen
                .begin_mask(area(), luminosity, &rgb, backdrop, ColorParams::default())
                .unwrap();
            let replayed = list.replay(Seen::default(), &Matrix::IDENTITY).unwrap();
            assert_eq!(replayed.backdrops, [seen]);
        }
    }
}

#[test]
fn a_color_shorter_than_its_color_space_is_refused() {
    let rgb = Colorspace::device_rgb();
    let mut path = Path::new().unwrap();
    path.rect(1., 1., 9., 9.).unwrap();
    let at = Matrix::IDENTITY;
    let color = [1., 0.5, 0.];
    let list = recorded(|device| {
        let cp = ColorParams::default;
        let fill = |color| device.fill_path(&path, false, &at, &rgb, color, 1., cp());
        for short in [&[][..], &color[..2]] {
            assert!(fill(short).is_err());
        }
        assert!(
            device
                .begin_mask(area(), true, &rgb, &color[..2], cp())
                .is_err()
        );
        fill(&color).unwrap();
    });
    let seen = list.replay(Seen::default(), &at).unwrap();
    assert_eq!(seen.fills, [color.to_vec()]);
    assert!(seen.backdrops.is_empty());
}
