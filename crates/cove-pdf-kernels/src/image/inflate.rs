//! Deflate (RFC 1951) in a zlib wrapper, decoded by many threads.
//!
//! A deflate stream has no index, but its blocks can be recognised: the header of a block with its own codes has to
//! describe complete prefix codes, which random bits practically never do. So each thread takes a piece of the
//! stream, finds the first block in it and decodes from there. It does not know the 32 KiB before its start, so it
//! writes markers for the bytes copied from there, and they are filled in once the piece before is done. If a
//! piece did not start where the one before ended, the guess was wrong and the piece is decoded again from the
//! right bit: the result never depends on luck.
//!
//! A marker is a symbol from `MARKER` up: it stands for byte `symbol - MARKER` of the window before the piece.
//!
//! To get memory from the system costs as much as to fill it, so the memory of pieces that are no longer needed is
//! used again, up to `REUSED` bytes. Fresh memory is empty already, and the threads that fill it are the ones that
//! get it.

mod decoder;
mod pieces;
mod tables;

use crate::par;
use decoder::{Decoder, Output, Stop};
use pieces::{MAX_PIECE, STEP, Stream, gather, rounds};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use tables::{
    Bits, DISTANCE_BITS, END, LITERAL, LITERAL_BITS, MORE, Tables, distance_entry, lengths,
    literal_entry, pair, table,
};

/// Why a stream could not be used. The caller falls back to its own decoder, which may still salvage part of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Broken;

const WINDOW: usize = 1 << 15;

const MARKER: u16 = 1 << 15;

fn header(data: &[u8]) -> Option<usize> {
    let &[method, flags, ..] = data else {
        return None;
    };
    let ok = method & 15 == 8
        && method >> 4 <= 7
        && flags & 32 == 0
        && (u16::from(method) << 8 | u16::from(flags)) % 31 == 0;
    ok.then_some(2)
}

/// Decodes a zlib stream in pieces of `piece` compressed bytes, a few per thread at a time. `round` gets the bytes in
/// order, in parts of any length, and says whether it wants more; the rest of the stream is then not looked at.
/// Memory stays at one round, whatever the size of the stream. The checksum at the end is not compared.
pub fn stream(
    data: &[u8],
    piece: usize,
    mut round: impl FnMut(Vec<Vec<u8>>) -> Result<bool, Broken>,
) -> Result<(), Broken> {
    rounds(data, piece, 2 * par::threads(), usize::MAX, |pieces| {
        let mut jobs = pieces;
        par::chunks_mut(
            &mut jobs,
            1,
            || (),
            |(), _, job| {
                let (piece, before) = &mut job[0];
                let head = piece.marked.len - WINDOW;
                let mut bytes = std::mem::take(&mut piece.plain.room);
                bytes.resize(piece.plain.len.max(head), 0);
                piece.head(before, &mut bytes[..head]);
                piece.plain.room = bytes;
            },
        );
        round(
            jobs.into_iter()
                .map(|(piece, _)| piece.plain.room)
                .collect(),
        )
    })
}

/// What [`ahead`] finds in a stream, in order.
///
/// - `Bytes`: The next bytes, behind some room.
pub enum Found {
    Bytes(Vec<u8>),
    Damage,
    End,
}

const REUSED: usize = 1 << 27;

/// Decodes one stream after the other. `each` is told the number of the stream and what was found in it, and gives back
/// memory that it no longer needs, or `None` to end; while it is busy, the next bytes are decoded. There are `room`
/// zeros or old bytes before those of each part.
pub fn ahead(
    streams: &[&[u8]],
    piece: usize,
    room: usize,
    mut each: impl FnMut(usize, Found) -> Option<Vec<u8>>,
) {
    let (give, take) = mpsc::sync_channel(1);
    let (back, old) = mpsc::channel::<Vec<u8>>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut kept = Vec::new();
            for (i, data) in streams.iter().enumerate() {
                let mut stream = Stream::new(data, piece, par::threads(), usize::MAX);
                loop {
                    let found = match &mut stream {
                        Ok(stream) if stream.ended => Found::End,
                        Ok(stream) => stream.round().map_or(Found::Damage, |pieces| {
                            let len = room + pieces.iter().map(|p| p.0.len()).sum::<usize>();
                            kept.extend(old.try_iter());
                            let mut bytes =
                                match kept.iter().position(|v: &Vec<u8>| v.capacity() >= len) {
                                    Some(i) => kept.swap_remove(i),
                                    None => vec![0; len + len / 8],
                                };
                            kept.truncate(2);
                            bytes.resize(len, 0);
                            gather(&pieces, &mut bytes[room..]);
                            stream.reuse(pieces);
                            Found::Bytes(bytes)
                        }),
                        Err(Broken) => Found::Damage,
                    };
                    let more = matches!(found, Found::Bytes(_));
                    if give.send((i, found)).is_err() {
                        return;
                    }
                    if !more {
                        break;
                    }
                }
            }
        });
        for (i, found) in take {
            let Some(memory) = each(i, found) else { break };
            if memory.capacity() <= REUSED {
                let _ = back.send(memory);
            }
        }
    });
}

/// Takes the bytes of a stream in large parts: `room` makes room for some, and `full` is told that it has been filled.
pub trait Sink {
    fn room(&mut self, len: usize) -> &mut [u8];
    fn full(&mut self) -> bool;
}

/// Decodes a whole stream on all threads. `None` if it is damaged or longer than `limit`.
pub fn whole(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let piece = data
        .len()
        .div_ceil(6 * par::threads())
        .clamp(1 << 16, 1 << 20);
    let mut out = Vec::new();
    rounds(data, piece, usize::MAX, limit, |pieces| {
        let (from, len) = (out.len(), pieces.iter().map(|p| p.0.len()).sum());
        if from == 0 {
            out = vec![0; len];
        } else {
            out.resize(from + len, 0);
        }
        gather(&pieces, &mut out[from..]);
        Ok(true)
    })
    .ok()?;
    Some(out)
}

/// What can be read of a damaged stream behind the first `skip` bytes, but for the last kilobyte before the damage. In
/// large parts for `sink`, on this thread.
pub fn salvage(data: &[u8], mut skip: usize, sink: &mut impl Sink) {
    const PART: usize = 1 << 26;
    let mut out = Output::new();
    let Some(start) = header(data) else { return };
    let mut d = Decoder::new(data, start * 8);
    let mut given = 0;
    loop {
        let before = out.len;
        let stop = d.run(&mut out, usize::MAX, before + (1 << 10));
        if stop.is_err() {
            out.len = before;
        }
        let ended = stop != Ok(Stop::Full);
        if ended || out.len >= PART {
            let new = &out.room[given..out.len];
            let new = &new[skip.min(new.len())..];
            skip -= out.len - given - new.len();
            if !new.is_empty() {
                sink.room(new.len()).copy_from_slice(new);
                if !sink.full() {
                    return;
                }
            }
            if ended {
                return;
            }
            out.room.copy_within(out.len - WINDOW..out.len, 0);
            (out.len, given) = (WINDOW, WINDOW);
        }
    }
}

/// Decodes a whole stream in order on this thread: what the parallel decoder must equal.
pub fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>, Broken> {
    let mut d = Decoder::new(data, header(data).ok_or(Broken)? * 8);
    let mut out = Output::new();
    while out.len <= limit {
        let room = out.len + (1 << 20);
        if d.run(&mut out, usize::MAX, room)? == Stop::End {
            return Ok(out.into_vec());
        }
    }
    Err(Broken)
}

#[path = "native.rs"]
mod native;
