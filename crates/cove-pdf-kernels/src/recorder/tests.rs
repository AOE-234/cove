use super::*;

fn zigzag(recorder: &mut Recorder, sides: usize, fill: Option<Rule>) -> Option<()> {
    recorder.segment(Segment::Move((0.0, 0.0)))?;
    for i in 1..sides {
        recorder.segment(Segment::Line((i as f64, (i % 2) as f64)))?;
    }
    recorder.segment(Segment::Close)?;
    recorder.paint(fill, false)
}

#[test]
fn a_large_clip_is_not_copied_for_thousands_of_shapes() {
    for (sides, whole) in [(20, true), (2000, false)] {
        let mut recorder = Recorder::default();
        let bbox = Rect::new(0.0, 0.0, 2000.0, 2000.0);
        recorder.begin(1, bbox, None, None).unwrap();
        recorder.clip(Rule::NonZero).unwrap();
        zigzag(&mut recorder, sides, None).unwrap();
        let all = (0..2000).all(|_| zigzag(&mut recorder, 4, Some(Rule::NonZero)).is_some());
        assert_eq!(all, whole, "{sides}");
    }
}
