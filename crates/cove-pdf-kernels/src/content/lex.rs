//! Content streams, word by word (ISO 32000, 7.2 and 7.8.2).
//!
//! Four digits are read at once: a byte that is not one has its high bit set before or after adding 118. More
//! digits than a double can hold do not change a number, and one with ten digits or more before the point is
//! strange, as MuPDF reads it in its own way. The last word only counts once it is known to be whole.

/// Something that is left to a reader that knows how to repair files.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Odd;

/// - `Name`: Without the slash.
/// - `String`: With its parentheses or brackets.
/// - `Array`: With its brackets.
/// - `Strange`: A name with a `#`, or a number that readers do not agree on.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Token<'a> {
    Number(f64),
    Name(&'a [u8]),
    String(&'a [u8]),
    Array(&'a [u8]),
    Dictionary(&'a [u8]),
    Word(&'a [u8]),
    Strange,
    End,
}

const SPACE: u8 = 1;
const DELIMITER: u8 = 2;
const NUMBER: u8 = 4;

const CLASS: [u8; 256] = {
    let mut class = [0; 256];
    let mut i = 0;
    while i < 256 {
        class[i] = match i as u8 {
            0 | 9 | 10 | 12 | 13 | 32 => SPACE,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%' => DELIMITER,
            b'0'..=b'9' | b'+' | b'-' | b'.' => NUMBER,
            _ => 0,
        };
        i += 1;
    }
    class
};

const TENTHS: [f64; 23] = [
    1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

pub fn is_space(c: u8) -> bool {
    CLASS[usize::from(c)] == SPACE
}

pub struct Lexer<'a> {
    pub data: &'a [u8],
    pub at: usize,
}

impl<'a> Lexer<'a> {
    fn class(&self) -> u8 {
        self.data
            .get(self.at)
            .map_or(SPACE, |c| CLASS[usize::from(*c)])
    }

    /// Skips white space and comments.
    #[inline]
    pub fn skip(&mut self) {
        while let Some(&c) = self.data.get(self.at) {
            if CLASS[usize::from(c)] == SPACE {
                self.at += 1;
            } else if c == b'%' {
                let rest = &self.data[self.at..];
                self.at += rest
                    .iter()
                    .position(|c| matches!(c, b'\n' | b'\r'))
                    .unwrap_or(rest.len());
            } else {
                break;
            }
        }
    }

    #[inline]
    fn number(&mut self) -> Token<'a> {
        let sign = self.data[self.at];
        self.at += usize::from(matches!(sign, b'+' | b'-'));
        if let Some(bytes) = self.data[self.at..].first_chunk::<18>() {
            let mut value = 0u64;
            let mut digits = |from: usize| {
                let mut at = from;
                if let Some(raw) = bytes[from..].first_chunk() {
                    let v = u32::from_le_bytes(*raw) ^ 0x3030_3030;
                    if (v | v.wrapping_add(0x7676_7676)) & 0x8080_8080 == 0 {
                        let pairs = (v * 10 + (v >> 8)) & 0x00ff_00ff;
                        value = value * 10_000 + u64::from((pairs & 255) * 100 + (pairs >> 16));
                        at += 4;
                    }
                }
                while at < bytes.len() && bytes[at].wrapping_sub(b'0') < 10 {
                    value = value * 10 + u64::from(bytes[at] - b'0');
                    at += 1;
                }
                at
            };
            let whole = digits(0);
            let (end, places) = if bytes.get(whole) == Some(&b'.') {
                (digits(whole + 1), true)
            } else {
                (whole, false)
            };
            let used = if places { end - whole - 1 } else { 0 };
            if whole <= 9
                && whole + used > 0
                && bytes
                    .get(end)
                    .is_some_and(|c| CLASS[usize::from(*c)] & (SPACE | DELIMITER) != 0)
            {
                self.at += end;
                let value = value as f64 / TENTHS[used];
                return Token::Number(if sign == b'-' { -value } else { value });
            }
        }
        let start = self.at;
        let mut value = 0u64;
        let mut digits = |lexer: &mut Self| {
            let from = lexer.at;
            let mut used = 0;
            while let Some(d) = lexer
                .data
                .get(lexer.at)
                .map(|c| c.wrapping_sub(b'0'))
                .filter(|d| *d < 10)
            {
                if value < 1_000_000_000_000_000_000 {
                    value = value * 10 + u64::from(d);
                    used += 1;
                }
                lexer.at += 1;
            }
            (lexer.at - from, used)
        };
        let (whole, _) = digits(self);
        let (mut places, mut used) = (0, 0);
        if self.data.get(self.at) == Some(&b'.') {
            self.at += 1;
            (places, used) = digits(self);
        }
        if self.class() & (SPACE | DELIMITER) == 0
            || whole > 9
            || whole + places == 0
            || used >= TENTHS.len()
        {
            self.regular();
            return Token::Strange;
        }
        debug_assert!(self.at > start);
        let value = value as f64 / TENTHS[used];
        Token::Number(if sign == b'-' { -value } else { value })
    }

    fn regular(&mut self) {
        while self.class() & (SPACE | DELIMITER) == 0 {
            self.at += 1;
        }
    }

    fn string(&mut self) -> Result<(), Odd> {
        let mut depth = 0;
        while let Some(c) = self.data.get(self.at) {
            match c {
                b'\\' => self.at += 1,
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(());
            }
        }
        Err(Odd)
    }

    fn nested(&mut self) -> Result<(), Odd> {
        let mut depth = 0;
        loop {
            self.skip();
            let two = self.data.get(self.at + 1);
            match *self.data.get(self.at).ok_or(Odd)? {
                b'(' => {
                    self.string()?;
                    continue;
                }
                b'<' if two == Some(&b'<') => {
                    depth += 1;
                    self.at += 1;
                }
                b'>' if two == Some(&b'>') => {
                    depth -= 1;
                    self.at += 1;
                }
                b'<' => {
                    let rest = &self.data[self.at..];
                    self.at += rest.iter().position(|c| *c == b'>').ok_or(Odd)?;
                }
                b'[' => depth += 1,
                b']' => depth -= 1,
                b'>' | b')' | b'{' | b'}' => return Err(Odd),
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(());
            }
        }
    }

    #[inline]
    pub fn next(&mut self) -> Result<Token<'a>, Odd> {
        self.skip();
        self.here()
    }

    #[inline]
    pub fn here(&mut self) -> Result<Token<'a>, Odd> {
        let start = self.at;
        let Some(&c) = self.data.get(start) else {
            return Ok(Token::End);
        };
        match CLASS[usize::from(c)] {
            NUMBER => Ok(self.number()),
            DELIMITER => match c {
                b'/' => {
                    self.at += 1;
                    self.regular();
                    let name = &self.data[start + 1..self.at];
                    Ok(if name.contains(&b'#') {
                        Token::Strange
                    } else {
                        Token::Name(name)
                    })
                }
                b'(' => self
                    .string()
                    .map(|()| Token::String(&self.data[start..self.at])),
                b'<' if self.data.get(start + 1) == Some(&b'<') => self
                    .nested()
                    .map(|()| Token::Dictionary(&self.data[start..self.at])),
                b'<' => {
                    self.at += self.data[start..]
                        .iter()
                        .position(|c| *c == b'>')
                        .ok_or(Odd)?
                        + 1;
                    Ok(Token::String(&self.data[start..self.at]))
                }
                b'[' => self
                    .nested()
                    .map(|()| Token::Array(&self.data[start..self.at])),
                _ => Err(Odd),
            },
            _ => {
                self.regular();
                if self.at == self.data.len() {
                    Err(Odd)
                } else {
                    Ok(Token::Word(&self.data[start..self.at]))
                }
            }
        }
    }
}

/// The bytes of a string token, added to `out`.
pub fn unescape(token: &[u8], out: &mut Vec<u8>) -> Result<(), Odd> {
    let inside = &token[1..token.len() - 1];
    if token[0] == b'<' {
        let mut high = None;
        for c in inside.iter().filter(|c| !is_space(**c)) {
            let v = char::from(*c).to_digit(16).ok_or(Odd)? as u8;
            match high.take() {
                None => high = Some(v),
                Some(h) => out.push(h << 4 | v),
            }
        }
        out.extend(high.map(|h| h << 4));
        return Ok(());
    }
    if !inside.iter().any(|c| matches!(c, b'\\' | b'\r')) {
        out.extend_from_slice(inside);
        return Ok(());
    }
    let mut bytes = inside.iter().copied().peekable();
    while let Some(c) = bytes.next() {
        match c {
            b'\r' => {
                bytes.next_if_eq(&b'\n');
                out.push(b'\n');
            }
            b'\\' => match bytes.next().ok_or(Odd)? {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'\n' => {}
                b'\r' => {
                    bytes.next_if_eq(&b'\n');
                }
                d @ b'0'..=b'7' => {
                    let mut v = u32::from(d - b'0');
                    for _ in 0..2 {
                        let Some(d) = bytes.next_if(|d| (b'0'..=b'7').contains(d)) else {
                            break;
                        };
                        v = v * 8 + u32::from(d - b'0');
                    }
                    out.push(v as u8);
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Result<Vec<Token<'_>>, Odd> {
        let mut lexer = Lexer {
            data: text.as_bytes(),
            at: 0,
        };
        let mut out = Vec::new();
        loop {
            match lexer.next()? {
                Token::End => return Ok(out),
                t => out.push(t),
            }
        }
    }

    #[test]
    fn words_come_out_one_by_one() {
        use Token::*;
        let got = all("+.5 -0012.50 7. 8901.562500000000000000000001 %a) comment\r/Name[1 (a]\\)) <</K[(])]>>]<4 1>/A<</B(>>)>>T* ").unwrap();
        let want = [
            Number(0.5),
            Number(-12.5),
            Number(7.0),
            Number(8901.5625),
            Name(b"Name"),
            Array(b"[1 (a]\\)) <</K[(])]>>]"),
            String(b"<4 1>"),
            Name(b"A"),
            Dictionary(b"<</B(>>)>>"),
            Word(b"T*"),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn short_numbers_read_the_same_with_or_without_lookahead() {
        for number in [
            "0",
            "+0.",
            "-.01",
            "12345",
            "12345678.12345678",
            "123456789",
            "-1.123456789",
            "99999999.99999999",
            "1234567890",
            ".x",
            "--1",
            "1e3",
            ".",
        ] {
            assert_eq!(
                all(&format!("{number}                    ")),
                all(number),
                "{number}"
            );
        }
    }

    #[test]
    fn what_needs_repair_is_odd() {
        for text in ["1-2 ", "--1 ", "1e5 ", "- ", ". ", "1234567890 ", "/A#20 "] {
            assert_eq!(all(text), Ok(vec![Token::Strange]), "{text}");
        }
        for text in ["(a", "[1 ", "<<1> ", ") ", "Tj"] {
            assert_eq!(all(text), Err(Odd), "{text}");
        }
    }

    #[test]
    fn strings_lose_their_escapes() {
        for (text, want) in [
            ("(a\\(b\\)\\101\\7x\\\ny\\n\r\nz)", &b"a(b)A\x07xy\n\nz"[..]),
            ("<4 14>", b"A@"),
            ("((a))", b"(a)"),
        ] {
            let mut out = Vec::new();
            assert_eq!(unescape(text.as_bytes(), &mut out), Ok(()));
            assert_eq!(out, want);
        }
    }
}
