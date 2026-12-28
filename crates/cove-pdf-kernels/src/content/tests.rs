use super::*;
use crate::test_rng::Rng;
use crate::vector::coverage;
use crate::vector::path::{Rule, Segment, flatten};
use std::fmt::Write as _;

const W: usize = 90;
const H: usize = 70;

#[derive(Default)]
struct Reference {
    states: Vec<State>,
    page: Vec<Rgba>,
    read: String,
    pictures: usize,
}

impl Reference {
    fn new() -> Self {
        let state = State {
            ctm: Matrix::new(0.1, 0.0, 0.0, -0.1, 0.0, H as f64),
            ..State::plain()
        };
        Self {
            states: vec![state],
            page: vec![[1.0; 4]; W * H],
            ..Self::default()
        }
    }

    fn state(&mut self) -> &mut State {
        let last = self.states.len() - 1;
        &mut self.states[last]
    }
}

impl Host for Reference {
    fn interpret(&mut self, content: &[u8]) -> Option<()> {
        let text = std::str::from_utf8(content).ok()?;
        self.read.push_str(text);
        let (mut args, mut path): (Vec<f64>, Vec<Segment>) = (Vec::new(), Vec::new());
        for word in text.split_ascii_whitespace() {
            if let Ok(v) = word.parse() {
                args.push(v);
                continue;
            }
            let a = std::mem::take(&mut args);
            match word {
                "q" => {
                    let state = self.state().clone();
                    self.states.push(state);
                }
                "Q" => drop(self.states.pop()),
                "cm" => {
                    let ctm = self.state().ctm;
                    self.state().ctm = Matrix::new(a[0], a[1], a[2], a[3], a[4], a[5]).then(&ctm);
                }
                "rg" => {
                    (self.state().fill, self.state().fill_space) =
                        (Some([a[0], a[1], a[2]].map(|v| v as f32)), 3)
                }
                "g" => (self.state().fill, self.state().fill_space) = (Some([a[0] as f32; 3]), 1),
                "RG" => {
                    (self.state().line, self.state().line_space) =
                        (Some([a[0], a[1], a[2]].map(|v| v as f32)), 3)
                }
                "w" => self.state().stroke.width = a[0],
                "Tf" => {}
                name if name.starts_with('/') => {}
                "J" => self.state().stroke.cap = Cap::Round,
                "m" => path.push(Segment::Move((a[0], a[1]))),
                "l" => path.push(Segment::Line((a[0], a[1]))),
                "h" => path.push(Segment::Close),
                "f" => {
                    let (ctm, colour) = (self.state().ctm, self.state().fill.unwrap());
                    let lines = flatten(&std::mem::take(&mut path), &ctm, 0.01)?;
                    let shares = coverage::fill(
                        &lines,
                        Rule::NonZero,
                        coverage::Window {
                            x: 0,
                            y: 0,
                            w: W,
                            h: H,
                        },
                    )?;
                    for (to, share) in self.page.iter_mut().zip(shares) {
                        for (to, from) in to.iter_mut().zip(colour) {
                            *to += (from - *to) * share;
                        }
                    }
                }
                "odd" | "W" => {}
                "n" => path.clear(),
                other => panic!(
                    "{other} was not simple: {}",
                    &text[text.len().saturating_sub(300)..]
                ),
            }
        }
        Some(())
    }

    fn state(&mut self) -> Option<State> {
        Some(self.states.last()?.clone())
    }

    fn font(&mut self, name: &[u8]) -> Option<Font> {
        let square = vec![Line {
            points: vec![(0.0, 0.0), (0.5, 0.0), (0.5, 0.5), (0.0, 0.5)],
            closed: true,
        }];
        (name == b"F").then(|| Font::new((0..256).map(|_| Some((0.5, square.clone())))))
    }

    fn cover(
        &mut self,
        path: &[Vec<Segment>],
        m: &Matrix,
        rule: Rule,
        w: usize,
        h: usize,
    ) -> Option<Vec<f32>> {
        assert!(path.len() > 1, "long enough for several pieces");
        coverage::fill(
            &flatten(&path.concat(), m, 0.01)?,
            rule,
            coverage::Window { x: 0, y: 0, w, h },
        )
    }

    fn picture(&mut self, pixels: Vec<Rgba>) -> Option<()> {
        self.pictures += 1;
        for (to, from) in self.page.iter_mut().zip(pixels) {
            for (to, v) in to.iter_mut().zip(from) {
                *to = v + *to * (1.0 - from[3]);
            }
        }
        Some(())
    }
}

fn read(content: &str, step: usize) -> Reference {
    let mut host = Reference::new();
    let mut reader = Content::new(&mut host, W, H);
    let mut memory = Vec::new();
    for (i, part) in content.as_bytes().chunks(step).enumerate() {
        if i % 4 == 3 {
            reader.push(part);
        } else {
            const ROOM: usize = 500;
            memory.resize(ROOM, b'?');
            memory.extend_from_slice(part);
            memory = reader.take(memory, ROOM);
            memory.clear();
        }
        reader.read(false).unwrap();
    }
    reader.read(true).unwrap();
    host
}

fn plain(content: &str) -> Reference {
    let mut host = Reference::new();
    host.interpret(content.as_bytes()).unwrap();
    host
}

fn worst(a: &Reference, b: &Reference) -> f32 {
    a.page
        .iter()
        .zip(&b.page)
        .flat_map(|(a, b)| a.iter().zip(b))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

fn houses(count: usize, rng: &mut Rng) -> String {
    let mut out = String::new();
    for i in 0..count {
        let (x, y) = (rng.real(0.0, 900.0), rng.real(0.0, 700.0));
        if i % 97 == 0 {
            let _ = write!(
                out,
                "q 0.5 0.1 -0.1 0.5 {:.2} {:.2} cm ",
                rng.real(0.0, 300.0),
                rng.real(0.0, 300.0)
            );
        }
        if i % 5 != 0 {
            let _ = write!(
                out,
                "{:.3} {:.3} {:.3} rg ",
                rng.real(0.0, 1.0),
                rng.real(0.0, 1.0),
                rng.real(0.0, 1.0)
            );
        }
        let corners = 3 + rng.below(6);
        for k in 0..corners {
            let (a, r) = (
                k as f64 / corners as f64 * std::f64::consts::TAU,
                rng.real(10.0, 30.0),
            );
            let _ = write!(
                out,
                "{:.4} {:.4} {} ",
                x + r * a.cos(),
                y + r * a.sin(),
                if k == 0 { "m" } else { "l" }
            );
        }
        out.push_str("h f\n");
        if i % 97 == 50 {
            out.push_str("Q ");
        }
    }
    out
}

#[test]
fn many_small_shapes_come_out_as_one_reader_draws_them() {
    let content = houses(9700, &mut Rng::new(5));
    assert!(content.len() > 2 * WORTH);
    let want = plain(&content);
    for step in [usize::MAX, 300_000, 77_777] {
        let got = read(&content, step);
        assert_eq!(got.pictures, 1);
        assert!(got.read.len() < 200, "{}", got.read.len());
        assert!(worst(&got, &want) < 0.03, "{}", worst(&got, &want));
    }
}

#[test]
fn the_state_goes_there_and_back() {
    let mut rng = Rng::new(6);
    let parts: Vec<String> = (0..2).map(|_| houses(3880, &mut rng)).collect();
    let shape = "100 100 m 300 120 l 250 400 l h f";
    let content = format!(
        "0.9 0.1 0.1 rg q 0.8 0 0 0.8 10 10 cm {} q 0.2 0.4 0.6 rg odd {shape} Q {shape} {} Q {shape}",
        parts[0], parts[1]
    );
    let (got, want) = (read(&content, 100_000), plain(&content));
    assert_eq!(got.pictures, 2);
    assert!(got.read.contains("odd"));
    assert_eq!(got.states.len(), 1);
    assert_eq!(got.states[0].fill, want.states[0].fill);
    assert!(worst(&got, &want) < 0.03, "{}", worst(&got, &want));
}

#[test]
fn a_colour_stays_until_the_state_does() {
    let mut rng = Rng::new(8);
    let mut content = String::from("0.4 g q 0.1 0.2 0.9 rg ");
    for i in 0..30_000 {
        if i == 9000 {
            content.push_str("0.9 0.3 0.1 rg ");
        }
        let (x, y) = (rng.real(0.0, 850.0), rng.real(0.0, 650.0));
        let _ = writeln!(
            content,
            "{x:.3} {y:.3} m {:.3} {y:.3} l {x:.3} {:.3} l h f",
            x + 14.0,
            y + 14.0
        );
    }
    content.push_str("Q 100 100 m 300 120 l 250 400 l h f");
    let want = plain(&content);
    for step in [usize::MAX, 700_000] {
        let got = read(&content, step);
        assert_eq!((got.pictures, got.states.len()), (1, 1));
        assert!(got.read.len() < 200, "{}", got.read);
        assert!(worst(&got, &want) < 0.03, "{}", worst(&got, &want));
    }
}

#[test]
fn blanks_take_no_room() {
    let shapes = houses(4000, &mut Rng::new(9));
    let blanks = " ".repeat(3_000_000);
    let mut host = Reference::new();
    let mut reader = Content::new(&mut host, W, H);
    for part in [&*shapes, &*blanks, &*blanks, &*blanks, &*shapes, &*blanks] {
        reader.push(part.as_bytes());
        reader.read(false).unwrap();
        assert!(reader.buffer.len() < 4_000_000);
    }
    reader.read(true).unwrap();
    assert_eq!(host.pictures, 1);
    assert!(worst(&host, &plain(&format!("{shapes}{shapes}"))) < 0.03);
}

#[test]
fn short_or_strange_content_is_left_alone() {
    let mut rng = Rng::new(7);
    let short = houses(97, &mut rng);
    let long = houses(4000, &mut rng);
    for content in [short, format!("odd ( {long}")] {
        let mut host = Unread::default();
        let mut reader = Content::new(&mut host, W, H);
        for part in content.as_bytes().chunks(50_000) {
            reader.push(part);
            reader.read(false).unwrap();
        }
        reader.read(true).unwrap();
        assert_eq!(host.0.trim_end(), content.trim_end());
    }
}

#[derive(Default)]
struct Unread(String, bool);

impl Host for Unread {
    fn interpret(&mut self, content: &[u8]) -> Option<()> {
        if self.1 {
            self.0.push('\n');
        }
        self.0.push_str(std::str::from_utf8(content).ok()?);
        Some(())
    }

    fn state(&mut self) -> Option<State> {
        self.1.then(State::plain)
    }

    fn font(&mut self, _: &[u8]) -> Option<Font> {
        None
    }

    fn picture(&mut self, _: Vec<Rgba>) -> Option<()> {
        None
    }

    fn cover(
        &mut self,
        _: &[Vec<Segment>],
        _: &Matrix,
        _: Rule,
        _: usize,
        _: usize,
    ) -> Option<Vec<f32>> {
        None
    }
}

fn ink(host: &Reference) -> f64 {
    host.page.iter().map(|p| f64::from(1.0 - p[0])).sum()
}

#[test]
fn a_long_path_of_hairlines_leaves_its_ink() {
    let mut content = String::from("0.02 w ");
    for i in 0..40_000 {
        let (x, y) = (
            f64::from(i % 200) * 4.4 + 5.0,
            f64::from(i / 200) * 3.4 + 5.0,
        );
        let _ = writeln!(
            content,
            "{x:.2} {y:.2} m {:.2} {y:.2} l {:.2} {:.2} l {x:.2} {:.2} l h",
            x + 4.0,
            x + 4.0,
            y + 3.0,
            y + 3.0
        );
    }
    content.push_str("S\n");
    for step in [usize::MAX, 333_333] {
        let got = read(&content, step);
        assert_eq!(got.pictures, 1);
        let want = 40_000.0 * 14.0 * 0.02 * 0.01;
        assert!(
            (ink(&got) / want - 1.0).abs() < 0.02,
            "{} for {want}",
            ink(&got)
        );
    }
    for step in [usize::MAX, 333_333] {
        let got = read(&content.replace("S\n", "f\n"), step);
        assert_eq!(got.pictures, 1);
        assert!(
            (ink(&got) / (40_000.0 * 0.12) - 1.0).abs() < 0.001,
            "{}",
            ink(&got)
        );
    }
    let filled = content.replace("S\n", "odd\n");
    let mut host = Unread::default();
    let mut reader = Content::new(&mut host, W, H);
    reader.push(filled.as_bytes());
    reader.read(true).unwrap();
    assert_eq!(host.0.trim_end(), filled.trim_end());
    let shapes = houses(4000, &mut Rng::new(12));
    for step in [usize::MAX, 333_333, 100_000] {
        let got = read(&format!("{shapes}{filled}{shapes}"), step);
        assert_eq!(got.pictures, 2);
        let path = filled.split_once("w ").unwrap().1.trim_end();
        assert!(
            got.read.contains(path) && got.read.len() < path.len() + 1000,
            "parts of {step}"
        );
    }
}

#[test]
fn dots_of_one_colour_unite() {
    let mut content = String::from("8 w 1 J ");
    for i in 0..6000 {
        let (x, y) = (
            f64::from(i % 100) * 3.0 + 100.0,
            f64::from(i / 100) * 3.0 + 100.0,
        );
        let _ = writeln!(content, "{x} {y} m {x} {y} l S");
        let _ = writeln!(
            content,
            "{x} {y} m {} {y} l {} {} l {x} {} l h f",
            x + 7.0,
            x + 7.0,
            y + 7.0,
            y + 7.0
        );
    }
    let got = read(&content, 100_000);
    assert_eq!(got.pictures, 1);
    let covered = got.page.iter().filter(|p| p[0] < 0.001).count();
    assert!((480..=600).contains(&covered), "{covered}");
    let want = (297.0 + 11.0) * (177.0 + 11.0) * 0.01;
    assert!(
        (ink(&got) / want - 1.0).abs() < 0.02,
        "{} for {want}",
        ink(&got)
    );
}

#[test]
fn tiny_letters_leave_their_ink() {
    let mut content = String::new();
    for i in 0..3000 {
        let (x, y) = (i % 60 * 15, i / 60 * 14);
        let _ = writeln!(
            content,
            "BT /F 2 Tf {} Tc 1 0 0 1 {x} {y} Tm [(ab) -500 (c\\051)] TJ ET",
            0
        );
    }
    let got = read(&content, usize::MAX);
    assert_eq!(got.pictures, 1);
    let want = 3000.0 * 4.0 * 0.01;
    assert!(
        (ink(&got) / want - 1.0).abs() < 0.01,
        "{} for {want}",
        ink(&got)
    );
}

#[test]
fn a_chain_of_clips_keeps_the_last_colour_inside() {
    let mut content = String::from("q ");
    for i in 0..3000 {
        let r = 340.0 - f64::from(i) * 0.1;
        let grey = f64::from(i % 10) / 10.0;
        let _ = writeln!(
            content,
            "{0:.2} {1:.2} m {2:.2} {1:.2} l {2:.2} {3:.2} l {0:.2} {3:.2} l h W n {grey} g -9 -9 m 2000 -9 l 2000 2000 l -9 2000 l h f",
            450.0 - r,
            350.0 - r,
            450.0 + r,
            350.0 + r
        );
    }
    content.push_str("Q 0 0 1 rg 0 0 m 100 0 l 100 100 l 0 100 l h f ");
    for step in [usize::MAX, 99_999] {
        let got = read(&content, step);
        assert_eq!(got.pictures, 1);
        assert!((got.page[35 * W + 45][0] - 0.9).abs() < 1e-5);
        assert_eq!(got.page[(H - 5) * W + 5], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(got.page[5 * W + 85], [1.0; 4]);
    }
}

#[test]
fn a_chain_of_clips_ends_with_a_state_it_does_not_know() {
    let mut chain = String::new();
    for i in 0..4000 {
        let r = 4000.0 - f64::from(i) * 0.9;
        let grey = f64::from(i % 10) / 10.0;
        let _ = writeln!(
            chain,
            "{} -10 m {} -10 l 450 {r} l h W n {grey} g -9 -9 m 2000 -9 l 2000 2000 l -9 2000 l h f",
            450.0 - r,
            450.0 + r,
        );
    }
    let around = "-9000 -100 m 9000 -100 l 450 9000 l h W n q ";
    for (begin, end, clips) in [("q odd ", "Q", 0), (&*format!("odd q {around}"), "Q Q", 1)] {
        let content = format!("{begin}{chain}{end} 0 0 1 rg 0 0 m 100 0 l 100 100 l 0 100 l h f ");
        for step in [usize::MAX, 99_999] {
            let got = read(&content, step);
            assert_eq!(got.read.matches('W').count(), clips, "{begin} {step}");
            assert!((got.page[60 * W + 45][0] - 0.9).abs() < 1e-5);
            assert_eq!(got.page[(H - 5) * W + 5], [0.0, 0.0, 1.0, 1.0]);
        }
    }
}

#[test]
fn inline_image_pixels_and_optional_content_reach_the_host_intact() {
    let simple = "0 g ".repeat(WORTH / 3);
    let image = format!("BI /W {} /H 1 /BPC 8 /CS /G ID {simple} EI", simple.len());
    for fragment in [
        &*image,
        "/OC << /Type /OCMD >> BDC",
        "/#4FC << /Type /OCMD >> BDC",
        "/OC << /Type /OCMD >> DP",
    ] {
        let data = format!("{simple}{fragment} {simple}");
        let mut host = Unread(String::new(), true);
        let mut reader = Content::new(&mut host, W, H);
        reader.push(data.as_bytes());
        reader.read(true).unwrap();
        assert!(
            host.0.contains(fragment),
            "lost part of {:?}",
            &fragment[..10]
        );
    }
}

#[test]
fn disjoint_and_touching_clips_hand_the_empty_intersection_to_the_host() {
    for second in ["10 0 5 5 re W n", "0 15 5 5 re W n"] {
        let data = format!(
            "{} 0 0 10 10 re W n {second} 0 0 20 20 re f",
            "0 g ".repeat(WORTH / 3)
        );
        let mut host = Unread(String::new(), true);
        let mut reader = Content::new(&mut host, W, H);
        reader.push(data.as_bytes());
        reader.read(true).unwrap();
        assert!(host.0.contains(second));
    }
}
