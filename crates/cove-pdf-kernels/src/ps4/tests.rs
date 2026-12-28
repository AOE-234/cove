use super::Calculator;
use crate::test_rng::Rng;
use std::fmt::Write;

fn agree(
    source: &str,
    domain: &[(f64, f64)],
    outputs: usize,
    points: usize,
    rng: &mut Rng,
) -> bool {
    let range = vec![(-1e300, 1e300); outputs];
    let Some(c) = Calculator::new(source.as_bytes(), domain, &range) else {
        panic!("does not parse: {source}")
    };
    let inputs: Vec<Vec<f64>> = domain
        .iter()
        .map(|&(lo, hi)| {
            (0..points)
                .map(|i| match i % 11 {
                    0 => lo,
                    1 => hi,
                    2 => (lo + hi) / 2.0,
                    3 => rng.real(lo, hi).round().clamp(lo, hi),
                    _ => rng.real(lo, hi),
                })
                .collect()
        })
        .collect();
    let Some(got) = c.eval_all(&inputs) else {
        assert!(
            (0..points).any(|p| c
                .eval(&inputs.iter().map(|v| v[p]).collect::<Vec<_>>())
                .is_none()),
            "{source}"
        );
        return false;
    };
    for p in 0..points {
        let input: Vec<f64> = inputs.iter().map(|v| v[p]).collect();
        let want = c.eval(&input).expect("the compiled function ran");
        let got: Vec<f64> = got.iter().map(|v| v[p]).collect();
        assert_eq!(got, want, "at {input:?}: {source}");
    }
    c.shape().is_some()
}

struct Writer<'a> {
    rng: &'a mut Rng,
    out: String,
    stack: Vec<bool>,
}

impl Writer<'_> {
    fn word(&mut self, w: &str) {
        let _ = write!(self.out, "{w} ");
    }

    fn literal(&mut self) {
        let w = match self.rng.below(6) {
            0 => self.rng.int(-9, 9).to_string(),
            1 => self.rng.int(-70000, 70000).to_string(),
            2 => ["0", "1", "-1", "2147483647", "-2147483648", "360", "90"][self.rng.below(7)]
                .to_string(),
            _ => format!("{:.4}", self.rng.real(-20.0, 20.0)),
        };
        self.word(&w);
        self.stack.push(false);
    }

    fn numbers(&mut self, n: usize) {
        while self.stack.len() < n || self.stack[self.stack.len() - n..].contains(&true) {
            if self.stack.last() == Some(&true) {
                self.word("pop");
                self.stack.pop();
            } else {
                self.literal();
            }
        }
    }

    fn condition(&mut self) {
        self.numbers(2);
        let op = ["lt", "le", "gt", "ge", "eq", "ne"][self.rng.below(6)];
        self.word(op);
        self.stack.truncate(self.stack.len() - 2);
        self.stack.push(true);
        if self.rng.below(4) == 0 {
            self.word("not");
        }
        if self.rng.below(4) == 0 {
            let b = ["true", "false"][self.rng.below(2)];
            let op = ["and", "or", "xor", "eq", "ne"][self.rng.below(5)];
            self.word(b);
            self.word(op);
        }
    }

    fn step(&mut self, depth: usize) {
        match self.rng.below(24) {
            0..=3 => self.literal(),
            4..=9 => {
                self.numbers(2);
                let op =
                    ["add", "sub", "mul", "add", "sub", "mul", "div", "atan"][self.rng.below(8)];
                self.word(op);
                self.stack.pop();
            }
            10..=12 => {
                self.numbers(1);
                let op = [
                    "neg", "abs", "ceiling", "floor", "round", "truncate", "sin", "cos", "cvi",
                    "cvr", "sqrt", "ln", "log",
                ][self.rng.below(13)];
                self.word(op);
            }
            13..=14 => {
                self.numbers(2);
                let op = ["idiv", "mod", "and", "or", "xor", "bitshift"][self.rng.below(6)];
                let k = self.rng.below(9).to_string();
                self.word(&format!("cvi exch cvi exch {op} dup {k} mod add"));
                self.stack.pop();
            }
            15 => {
                self.numbers(1);
                self.word("abs 0.5 exp");
            }
            16..=18 if self.stack.len() >= 2 && self.stack.len() < 40 => {
                let n = self.rng.below(self.stack.len().min(5)) + 1;
                match self.rng.below(5) {
                    0 => {
                        self.word("dup");
                        self.stack.push(self.stack[self.stack.len() - 1]);
                    }
                    1 => {
                        self.word("exch");
                        let l = self.stack.len();
                        self.stack.swap(l - 1, l - 2);
                    }
                    2 => {
                        self.word(&format!("{} index", n - 1));
                        self.stack.push(self.stack[self.stack.len() - n]);
                    }
                    3 => {
                        self.word(&format!("{n} copy"));
                        self.stack.extend_from_within(self.stack.len() - n..);
                    }
                    _ => {
                        let j = self.rng.int(-7, 7);
                        self.word(&format!("{n} {j} roll"));
                        let l = self.stack.len();
                        self.stack[l - n..].rotate_right(j.rem_euclid(n as i64) as usize);
                    }
                }
            }
            _ if depth > 0 => {
                self.condition();
                self.stack.pop();
                let before = self.stack.clone();
                let both = self.rng.below(2) == 0;
                self.word("{");
                self.steps(depth - 1);
                if !both {
                    self.level(&before);
                    self.word("} if");
                    return;
                }
                let after = self.stack.clone();
                self.word("} {");
                self.stack = before;
                self.steps(depth - 1);
                self.level(&after);
                self.word("} ifelse");
            }
            _ => {}
        }
    }

    fn steps(&mut self, depth: usize) {
        for _ in 0..self.rng.below(9) + 1 {
            self.step(depth);
        }
    }

    fn level(&mut self, want: &[bool]) {
        let common = self
            .stack
            .iter()
            .zip(want)
            .take_while(|(a, b)| a == b)
            .count();
        while self.stack.len() > common {
            self.word("pop");
            self.stack.pop();
        }
        for &b in &want[common..] {
            if b {
                self.word("true")
            } else {
                self.literal();
                self.stack.pop();
            }
            self.stack.push(b);
        }
    }
}

fn random_function(rng: &mut Rng, inputs: usize, outputs: usize) -> String {
    let mut w = Writer {
        rng,
        out: "{ ".into(),
        stack: vec![false; inputs],
    };
    for _ in 0..w.rng.below(12) + 2 {
        w.steps(3);
    }
    w.numbers(outputs);
    w.out + "}"
}

#[test]
fn random_functions_match_the_interpreter() {
    let mut rng = Rng::new(20261226);
    let mut compiled = 0;
    for i in 0..3000 {
        let inputs = rng.below(3) + 1;
        let domain: Vec<(f64, f64)> = (0..inputs)
            .map(|_| {
                let a = rng.real(-50.0, 50.0);
                (a, a + rng.real(0.0, 200.0))
            })
            .collect();
        let outputs = rng.below(4) + 1;
        let source = random_function(&mut rng, inputs, outputs);
        let points = if i % 100 == 0 { 5000 } else { 130 };
        compiled += usize::from(agree(&source, &domain, outputs, points, &mut rng));
    }
    assert!(
        compiled > 2900,
        "only {compiled} of 3000 random functions were compiled"
    );
}

#[test]
fn every_operator_matches_on_edges() {
    let mut rng = Rng::new(7);
    let wide = [(-4e9, 4e9), (-3.0, 3.0)];
    for op in [
        "add", "sub", "mul", "div", "idiv", "mod", "atan", "and", "or", "xor", "bitshift", "exp",
    ] {
        assert!(
            agree(&format!("{{ {op} }}"), &wide, 1, 3000, &mut rng),
            "{op}"
        );
        assert!(
            agree(
                &format!("{{ cvi exch cvi exch {op} }}"),
                &wide,
                1,
                3000,
                &mut rng
            ),
            "{op}"
        );
        assert!(
            agree(
                &format!("{{ exch cvi 7 {op} exch cvi 3 exch {op} }}"),
                &wide,
                2,
                3000,
                &mut rng
            ),
            "{op}"
        );
    }
    for op in [
        "abs", "neg", "ceiling", "floor", "round", "truncate", "sqrt", "sin", "cos", "ln", "log",
        "cvi", "cvr", "not",
    ] {
        assert!(
            agree(&format!("{{ {op} exch {op} }}"), &wide, 2, 3000, &mut rng),
            "{op}"
        );
    }
    for op in ["eq", "ne", "lt", "le", "gt", "ge"] {
        assert!(
            agree(
                &format!("{{ {op} {{1}} {{0}} ifelse }}"),
                &[(0.0, 4.0), (0.0, 4.0)],
                1,
                3000,
                &mut rng
            ),
            "{op}"
        );
        assert!(
            agree(
                &format!("{{ cvi exch cvi {op} {{1}} {{0}} ifelse }}"),
                &[(0.0, 4.0), (0.0, 4.0)],
                1,
                3000,
                &mut rng
            ),
            "{op}"
        );
    }
}

#[test]
fn overflowing_values_come_from_the_interpreter() {
    let mut rng = Rng::new(3);
    let squares = "dup mul ".repeat(14);
    assert!(agree(
        &format!("{{ {squares} 1 exch div }}"),
        &[(0.0, 9.0)],
        1,
        3000,
        &mut rng
    ));
    assert!(agree(
        &format!("{{ {squares} dup 5 gt {{ pop 2 }} if }}"),
        &[(-9.0, 9.0)],
        1,
        3000,
        &mut rng
    ));
    assert!(agree(
        &format!("{{ {squares} dup sub }}"),
        &[(-9.0, 9.0)],
        1,
        3000,
        &mut rng
    ));
}

#[test]
fn unrolled_loops_match_and_are_found() {
    let mut rng = Rng::new(11);
    let cases: [(&str, &[&str], &str, &[(f64, f64)], usize, usize); 5] = [
        (
            "0 0 0",
            &[
                "2 copy dup mul exch abs 2 mul add 3 lt {2 copy exch 0.7 mul exch sub 5 index add 3 1 roll mul 3 index add 3 -1 roll 1 add 3 1 roll} if",
                "1 index 1 index dup mul 2 1 roll abs dup add add 3 ge not {1 index 0.7 mul 1 index exch sub neg 5 index add 3 -2 roll exch mul 3 index add 3 2 roll -1 sub 3 -2 roll} if",
            ],
            "",
            &[(-2.1, 0.7), (-1.4, 1.4)],
            5,
            1,
        ),
        (
            "cvi exch cvi",
            &[
                "dup 3 1 roll add 1009 mod",
                "2 copy add 1009 mod 3 -1 roll pop",
            ],
            "",
            &[(0.0, 1000.0), (0.0, 1000.0)],
            2,
            0,
        ),
        (
            "0 exch cvi",
            &["5 mul 3 add 64 mod dup 10 lt {exch 7 add exch} if"],
            "",
            &[(0.0, 63.0)],
            2,
            1,
        ),
        ("", &["dup 1 exch sub mul 3.2 mul"], "", &[(0.0, 1.0)], 1, 0),
        ("dup cvi", &["3 add"], "", &[(0.0, 1.0)], 2, 1),
    ];
    for (start, bodies, end, domain, outputs, counters) in cases {
        for count in [40, 333, 5000] {
            let mut s = format!("{{ {start} ");
            for _ in 0..count {
                s += bodies[rng.below(bodies.len())];
                s += "\n";
            }
            s += end;
            s += "}";
            assert!(agree(
                &s,
                domain,
                outputs,
                if count == 5000 { 300 } else { 2300 },
                &mut rng
            ));
            let c =
                Calculator::new(s.as_bytes(), domain, &vec![(0.0, 1.0); outputs]).expect("parses");
            let shape = c.shape().expect("compiled");
            assert_eq!(shape.loops.len(), 1, "{bodies:?} x {count}");
            assert!(shape.loops[0].0 as usize >= count - 12, "{shape:?}");
            assert_eq!(shape.loops[0].2, counters, "{bodies:?}");
        }
    }
}

#[test]
fn rounds_with_different_constants_match() {
    let mut rng = Rng::new(5);
    let mut s = String::from("{ cvi exch cvi exch ");
    for i in 0..400 {
        let (c, k, p) = (
            rng.int(2, 4000),
            rng.int(0, 4000),
            [4093, 3001, 4096, 977][i / 100],
        );
        let _ = write!(
            s,
            "dup {} {k} add 3 -1 roll {} {p} mod ",
            if i % 3 == 0 {
                "dup mul".into()
            } else {
                format!("{c} mul")
            },
            ["add", "xor"][i % 2]
        );
    }
    s += "}";
    assert!(agree(
        &s,
        &[(0.0, 1000.0), (0.0, 1000.0)],
        2,
        5000,
        &mut rng
    ));
}

#[test]
fn functions_that_cannot_compile_still_run() {
    let mut rng = Rng::new(9);
    assert!(!agree(
        "{ dup 0 gt { 5 exch } if }",
        &[(-1.0, 1.0)],
        1,
        500,
        &mut rng
    ));
    assert!(!agree(
        "{ 1 2 3 4 5 6 cvi 6 index cvi 3 mod roll }",
        &[(0.0, 9.0)],
        1,
        500,
        &mut rng
    ));
    let c = Calculator::new(b"{ pop pop }", &[(0.0, 1.0)], &[(0.0, 1.0)]).expect("well formed");
    assert!(c.eval_all(&[vec![0.5; 9]]).is_none());
    assert!(Calculator::new(b"{ 1 }", &[(1.0, 0.0)], &[(0.0, 1.0)]).is_none());
}

#[test]
fn domain_and_range_are_clamped() {
    let c = Calculator::new(b"{ 10 mul }", &[(0.0, 1.0)], &[(2.0, 5.0)]).expect("parses");
    assert_eq!(
        c.eval_all(&[vec![-4.0, 0.3, 0.9, f64::NAN]]),
        Some(vec![vec![2.0, 3.0, 5.0, 2.0]])
    );
}
