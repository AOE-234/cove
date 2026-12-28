//! Long page contents, with the reader that MuPDF lends for what is not simple.
//! Words do not go on from one content stream to the next. An outline drawn for
//! a size of 1 may stray `GLYPH_TOLERANCE` from its curves.

use super::*;

struct Reader {
    raw: *const fz_cove_reader,
    page: (usize, usize),
}

const GLYPH_TOLERANCE: f64 = 0.001;

pub(super) unsafe extern "C" fn glyph(
    font: *mut std::ffi::c_void,
    advance: f64,
    outline: *const fz_cove_path,
) {
    answer((), || {
        // SAFETY: `font` is what `Reader::font` passed, and the outline is whole.
        let (glyphs, path) = unsafe {
            (
                &mut *font.cast::<Vec<Option<(f64, Vec<Line>)>>>(),
                segments(outline)?,
            )
        };
        let lines = flatten(&path, &Matrix::IDENTITY, GLYPH_TOLERANCE)?;
        glyphs.push((advance > -1e8).then_some((advance, lines)));
        Some(())
    });
}

impl Host for Reader {
    fn interpret(&mut self, content: &[u8]) -> Option<()> {
        // SAFETY: `pdf-cove-content.c` passes a reader that lasts until the end.
        let done = unsafe {
            let reader = &*self.raw;
            (reader.read?)(reader.reader, content.as_ptr(), content.len())
        };
        (done != 0).then_some(())
    }

    fn state(&mut self) -> Option<State> {
        let mut s = std::mem::MaybeUninit::zeroed();
        // SAFETY: the same, and zeros are a state too.
        let (done, s): (_, fz_cove_state) = unsafe {
            let reader = &*self.raw;
            let done = (reader.state?)(reader.reader, s.as_mut_ptr());
            (done, s.assume_init())
        };
        if done == 0 {
            return None;
        }
        let dashes: Vec<f64> = s
            .dash
            .iter()
            .take(usize::try_from(s.dashes).ok()?)
            .map(|v| f64::from(*v))
            .collect();
        Some(State {
            ctm: matrix(&s.ctm),
            fill: (s.fill_space != 0).then_some(s.fill),
            line: (s.line_space != 0).then_some(s.line),
            fill_space: usize::try_from(s.fill_space).ok()?,
            line_space: usize::try_from(s.line_space).ok()?,
            stroke: Stroke {
                width: s.width,
                cap: [Cap::Butt, Cap::Round, Cap::Square][usize::try_from(s.cap).ok()?],
                join: [Join::Miter, Join::Round, Join::Bevel][usize::try_from(s.join).ok()?],
                miter: s.miter,
            },
            dash: if dashes.is_empty() {
                None
            } else {
                Some(Dash::new(&dashes, s.phase)?)
            },
            text: Text {
                font: None,
                size: 0.0,
                spacing: s.spacing,
                word: s.word,
                scale: s.scale,
                leading: s.leading,
                rise: s.rise,
            },
            clips: 0,
            frame: None,
        })
    }

    fn font(&mut self, name: &[u8]) -> Option<Font> {
        let name = std::ffi::CString::new(name).ok()?;
        let mut glyphs: Vec<Option<(f64, Vec<Line>)>> = Vec::with_capacity(256);
        // SAFETY: the same, and `glyph` gets the list back.
        let done = unsafe {
            let reader = &*self.raw;
            (reader.font?)(reader.reader, name.as_ptr(), (&raw mut glyphs).cast())
        };
        (done != 0 && glyphs.len() == 256).then(|| Font::new(glyphs.into_iter()))
    }

    fn cover(
        &mut self,
        path: &[Vec<Segment>],
        m: &Matrix,
        rule: Rule,
        w: usize,
        h: usize,
    ) -> Option<Vec<f32>> {
        measure(path, m, rule, w, h)
    }

    fn picture(&mut self, pixels: Vec<Rgba>) -> Option<()> {
        if pixels.len() != self.page.0 * self.page.1 {
            return None;
        }
        let mut bytes = vec![[0; 4]; pixels.len()];
        let rows = self.page.0.max(1) * 16;
        par::chunks_mut(
            &mut bytes,
            rows,
            || (),
            |(), i, bytes| {
                for (to, color) in bytes.iter_mut().zip(&pixels[i * rows..]) {
                    *to = pixel(*color);
                }
            },
        );
        // SAFETY: the same, with as many pixels as the page has.
        let done = unsafe {
            let reader = &*self.raw;
            (reader.picture?)(reader.reader, bytes.as_ptr().cast())
        };
        (done != 0).then_some(())
    }
}

const CONTENT_PIECE: usize = 1 << 19;

const ROOM: usize = 1 << 20;

struct Rounds<'h> {
    content: Content<'h, Reader>,
    going: bool,
}

impl inflate::Sink for Rounds<'_> {
    fn room(&mut self, len: usize) -> &mut [u8] {
        self.content.room(len)
    }

    fn full(&mut self) -> bool {
        self.going = self.content.read(false).is_some();
        self.going
    }
}

pub(super) unsafe extern "C" fn content(
    parts: *const fz_cove_bytes,
    count: i32,
    w: i32,
    h: i32,
    reader: *const fz_cove_reader,
) -> i32 {
    guard(|| {
        let page = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-content.c` passes `count` parts and a whole reader.
        let parts = unsafe { std::slice::from_raw_parts(parts, usize::try_from(count).ok()?) };
        // SAFETY: the same.
        let data =
            |part: &fz_cove_bytes| unsafe { std::slice::from_raw_parts(part.data, part.length) };
        let mut host = Reader { raw: reader, page };
        let mut rounds = Rounds {
            content: Content::new(&mut host, page.0, page.1),
            going: true,
        };
        let plain = |content: &mut Content<Reader>, parts: &[fz_cove_bytes]| {
            for part in parts {
                content.push(data(part));
                content.push(b"\n");
            }
        };
        let packed: Vec<_> = parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.flate != 0)
            .collect();
        let streams: Vec<_> = packed.iter().map(|(_, part)| data(part)).collect();
        plain(
            &mut rounds.content,
            &parts[..packed.first().map_or(parts.len(), |p| p.0)],
        );
        let mut given = 0;
        inflate::ahead(&streams, CONTENT_PIECE, ROOM, |i, found| {
            let mut memory = Vec::new();
            match found {
                Found::Bytes(bytes) => {
                    given += bytes.len() - ROOM;
                    memory = rounds.content.take(bytes, ROOM);
                    rounds.going = rounds.content.read(false).is_some();
                }
                Found::Damage | Found::End => {
                    if matches!(found, Found::Damage) {
                        inflate::salvage(streams[i], given, &mut rounds);
                    }
                    given = 0;
                    rounds.content.push(b"\n");
                    let next = packed.get(i + 1).map_or(parts.len(), |p| p.0);
                    plain(&mut rounds.content, &parts[packed[i].0 + 1..next]);
                }
            }
            rounds.going.then_some(memory)
        });
        if !rounds.going {
            return None;
        }
        rounds.content.read(true)
    })
}
