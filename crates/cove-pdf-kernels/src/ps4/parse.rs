//! Tokenizer and parser for Type 4 (PostScript calculator) functions: ISO 32000 §7.10.5, Table 42.
//!
//! Nesting deeper than `MAX_NESTING` is refused, which also bounds the recursion of everything downstream.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Abs,
    Add,
    Atan,
    Ceiling,
    Cos,
    Cvi,
    Cvr,
    Div,
    Exp,
    Floor,
    Idiv,
    Ln,
    Log,
    Mod,
    Mul,
    Neg,
    Round,
    Sin,
    Sqrt,
    Sub,
    Truncate,
    And,
    Bitshift,
    Eq,
    False,
    Ge,
    Gt,
    Le,
    Lt,
    Ne,
    Not,
    Or,
    True,
    Xor,
    Copy,
    Dup,
    Exch,
    Index,
    Pop,
    Roll,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Int(i32),
    Real(f64),
    Op(Op),
    If(usize),
    IfElse(usize, usize),
}

/// The function's blocks; `blocks[0]` is the outermost `{ ... }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub blocks: Vec<Vec<Item>>,
}

const MAX_NESTING: usize = 128;

fn operator(word: &[u8]) -> Option<Op> {
    use Op::*;
    Some(match word {
        b"abs" => Abs,
        b"add" => Add,
        b"atan" => Atan,
        b"ceiling" => Ceiling,
        b"cos" => Cos,
        b"cvi" => Cvi,
        b"cvr" => Cvr,
        b"div" => Div,
        b"exp" => Exp,
        b"floor" => Floor,
        b"idiv" => Idiv,
        b"ln" => Ln,
        b"log" => Log,
        b"mod" => Mod,
        b"mul" => Mul,
        b"neg" => Neg,
        b"round" => Round,
        b"sin" => Sin,
        b"sqrt" => Sqrt,
        b"sub" => Sub,
        b"truncate" => Truncate,
        b"and" => And,
        b"bitshift" => Bitshift,
        b"eq" => Eq,
        b"false" => False,
        b"ge" => Ge,
        b"gt" => Gt,
        b"le" => Le,
        b"lt" => Lt,
        b"ne" => Ne,
        b"not" => Not,
        b"or" => Or,
        b"true" => True,
        b"xor" => Xor,
        b"copy" => Copy,
        b"dup" => Dup,
        b"exch" => Exch,
        b"index" => Index,
        b"pop" => Pop,
        b"roll" => Roll,
        _ => return None,
    })
}

fn number(word: &[u8]) -> Option<Item> {
    let text = std::str::from_utf8(word).ok()?;
    let digits = text.trim_start_matches(['+', '-']);
    if text.len() - digits.len() > 1
        || !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
    {
        return None;
    }
    if let Some((base, rest)) = digits.split_once('#') {
        let base = base.parse().ok().filter(|b| (2..=36).contains(b))?;
        return u32::from_str_radix(rest, base)
            .ok()
            .filter(|_| digits.len() == text.len())
            .map(|v| Item::Int(v as i32));
    }
    if let Ok(v) = text.parse::<i32>() {
        return Some(Item::Int(v));
    }
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(Item::Real)
}

fn words(source: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(&c) = source.get(at) {
            match c {
                b'%' => {
                    at += source[at..]
                        .iter()
                        .position(|c| matches!(c, b'\n' | b'\r'))
                        .unwrap_or(source.len() - at)
                }
                0 | b'\t' | b'\n' | 12 | b'\r' | b' ' => at += 1,
                b'{' | b'}' => {
                    at += 1;
                    return Some(&source[at - 1..at]);
                }
                _ => {
                    let start = at;
                    while source.get(at).is_some_and(|c| {
                        !matches!(c, 0 | 9 | 10 | 12 | 13 | b' ' | b'{' | b'}' | b'%')
                    }) {
                        at += 1;
                    }
                    return Some(&source[start..at]);
                }
            }
        }
        None
    })
}

/// Parses a whole function. `None` for anything that is not a well-formed calculator function.
pub fn parse(source: &[u8]) -> Option<Program> {
    struct Open(usize, Vec<Item>, Vec<usize>);
    let mut blocks: Vec<Vec<Item>> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut done = false;
    for word in words(source) {
        if done {
            return None;
        }
        if word == b"{" {
            if open.len() >= MAX_NESTING || open.last().is_some_and(|o| o.2.len() == 2) {
                return None;
            }
            open.push(Open(blocks.len(), Vec::new(), Vec::new()));
            blocks.push(Vec::new());
            continue;
        }
        let top = open.last_mut()?;
        if word == b"}" {
            if !top.2.is_empty() {
                return None;
            }
            let Open(id, items, _) = open.pop()?;
            blocks[id] = items;
            match open.last_mut() {
                Some(parent) => parent.2.push(id),
                None => done = true,
            }
            continue;
        }
        let item = match (word, top.2.as_slice()) {
            (b"if", &[then]) => Item::If(then),
            (b"ifelse", &[then, other]) => Item::IfElse(then, other),
            (_, &[]) => operator(word).map(Item::Op).or_else(|| number(word))?,
            _ => return None,
        };
        top.2.clear();
        top.1.push(item);
    }
    done.then_some(Program { blocks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_comments_and_blocks() {
        let p = parse(b"{ 1 -2.5 .5 +3 16#ff 99999999999 % note }\n dup{pop}if {1}{2} ifelse}")
            .unwrap();
        assert_eq!(p.blocks.len(), 4);
        assert_eq!(
            p.blocks[0][..5],
            [
                Item::Int(1),
                Item::Real(-2.5),
                Item::Real(0.5),
                Item::Int(3),
                Item::Int(255)
            ]
        );
        assert_eq!(p.blocks[0][5], Item::Real(99999999999.0));
        assert_eq!(
            p.blocks[0][6..],
            [Item::Op(Op::Dup), Item::If(1), Item::IfElse(2, 3)]
        );
    }

    #[test]
    fn refuses_malformed_functions() {
        for bad in [
            "",
            "{",
            "}",
            "{ 1",
            "{ {1} }",
            "{ {1} dup }",
            "{ if }",
            "{ {1} ifelse }",
            "{ foo }",
            "{1} 2",
            "{ --1 }",
        ] {
            assert!(parse(bad.as_bytes()).is_none(), "{bad}");
        }
        assert!(parse("{ ".repeat(5000).as_bytes()).is_none());
    }
}
