//! Tables of a large file: what `fz_cove_readers` in `cove.h` asks for. An
//! `Entry` is a `pdf_xref_entry` whose pointers, which nobody follows here, are
//! just numbers.

use super::*;

/// Lets MuPDF read very large files on all threads.
pub fn read_large_files() {
    static READERS: fz_cove_readers = fz_cove_readers {
        find_page: Some(find_page),
        read_table: Some(read_table),
        check_table: Some(check_table),
    };
    // SAFETY: called before any document is open; the functions stay for good.
    unsafe { fz_cove_large_files = &raw const READERS };
}

pub(super) const NOT_USED: c_char = b'f' as c_char;

pub(super) const IN_FILE: c_char = b'n' as c_char;

pub(super) const IN_STREAM: c_char = b'o' as c_char;

/// Entries of a table for one thread at a time.
pub(super) const PART: usize = 1 << 15;

/// A `pdf_xref_entry` whose pointers, which nobody follows here, are just numbers.
#[repr(C)]
pub(super) struct Entry {
    pub(super) kind: c_char,
    pub(super) marked: u8,
    pub(super) generation: u16,
    pub(super) number: i32,
    pub(super) offset: i64,
    pub(super) stream_offset: i64,
    pub(super) pointers: [usize; 2],
}

/// See `fz_cove_readers`.
pub(super) unsafe extern "C" fn read_table(
    data: *const u8,
    length: usize,
    flate: i32,
    widths: *const i32,
    count: i32,
    table: *mut c_void,
) -> i32 {
    guard(|| {
        let count = usize::try_from(count).ok()?;
        // SAFETY: the caller hands over all bytes, three widths and a table of `count` entries.
        let (data, widths, table) = unsafe {
            (
                std::slice::from_raw_parts(data, length),
                &*widths.cast::<[i32; 3]>(),
                std::slice::from_raw_parts_mut(table.cast::<Entry>(), count),
            )
        };
        let [a, b, c] = widths.map(|w| usize::try_from(w).unwrap_or(usize::MAX));
        let row = a
            .checked_add(b)?
            .checked_add(c)
            .filter(|row| (1..=24).contains(row))?;
        let unpacked = if flate != 0 {
            inflate::whole(data, count * row + PART)?
        } else {
            Vec::new()
        };
        let bytes = if flate != 0 { &unpacked[..] } else { data };
        if bytes.len() < count * row {
            return None;
        }
        let number = |bytes: &[u8]| bytes.iter().fold(0_u64, |n, b| n << 8 | u64::from(*b));
        par::chunks_mut(
            table,
            PART,
            || (),
            |(), part, entries| {
                let from = part * PART;
                for (i, (entry, fields)) in entries
                    .iter_mut()
                    .zip(bytes[from * row..].chunks_exact(row))
                    .enumerate()
                {
                    if entry.kind != 0 {
                        continue;
                    }
                    entry.kind = match if a > 0 { number(&fields[..a]) } else { 1 } {
                        0 => NOT_USED,
                        1 => IN_FILE,
                        2 => IN_STREAM,
                        _ => 0,
                    };
                    entry.offset = number(&fields[a..a + b]) as i64;
                    entry.generation = number(&fields[a + b..]) as u16;
                    entry.number = (from + i) as i32;
                }
            },
        );
        Some(())
    })
}

/// See `fz_cove_readers`.
pub(super) unsafe extern "C" fn check_table(
    table: *const c_void,
    count: i32,
    file_size: i64,
) -> i32 {
    guard(|| {
        // SAFETY: the caller hands over a table of `count` entries, which nobody changes meanwhile.
        let table = unsafe {
            std::slice::from_raw_parts(table.cast::<Entry>(), usize::try_from(count).ok()?)
        };
        let is_fine = |entry: &Entry| match entry.kind {
            IN_FILE => entry.offset > 0 && entry.offset < file_size,
            IN_STREAM => {
                entry.offset > 0
                    && usize::try_from(entry.offset)
                        .ok()
                        .and_then(|home| table.get(home))
                        .is_some_and(|home| home.kind == IN_FILE)
            }
            _ => true,
        };
        let parts = par::map(table.len().div_ceil(PART), |i| {
            table[i * PART..table.len().min((i + 1) * PART)]
                .iter()
                .all(is_fine)
        });
        parts.into_iter().all(|fine| fine).then_some(())
    })
}

unsafe extern "C" fn find_page(
    data: *const u8,
    length: usize,
    tables: *const fz_cove_table,
    count: i32,
    objects: i32,
    start: i32,
    skip: i32,
    found: *mut fz_cove_found_page,
) -> i32 {
    guard(|| {
        let number = |n: i32| usize::try_from(n).ok();
        // SAFETY: the caller hands over all bytes of the file, and tables that nobody changes meanwhile.
        let (data, tables) = unsafe {
            (
                std::slice::from_raw_parts(data, length),
                std::slice::from_raw_parts(tables, number(count)?),
            )
        };
        let tables: Vec<(usize, &[Entry])> = tables
            .iter()
            // SAFETY: as above.
            .map(|t| {
                Some((number(t.start)?, unsafe {
                    std::slice::from_raw_parts(t.entries.cast::<Entry>(), number(t.count)?)
                }))
            })
            .collect::<Option<_>>()?;
        let place = |i: usize| {
            let entry = tables.iter().find_map(|(start, entries)| {
                entries.get(i.checked_sub(*start)?).filter(|e| e.kind != 0)
            });
            match entry {
                Some(&Entry {
                    kind: IN_FILE,
                    offset,
                    ..
                }) => usize::try_from(offset).map_or(tree::Place::Nowhere, tree::Place::At),
                Some(&Entry {
                    kind: IN_STREAM,
                    offset,
                    ..
                }) => u32::try_from(offset).map_or(tree::Place::Nowhere, tree::Place::In),
                _ => tree::Place::Nowhere,
            }
        };
        let file = tree::File {
            data,
            objects: number(objects)?,
            place,
        };
        let tree::Found {
            page,
            parent,
            index,
            holders,
        } = file.find_page(u32::try_from(start).ok()?, u32::try_from(skip).ok()?)?;
        // SAFETY: a place for one result.
        unsafe {
            *found = fz_cove_found_page {
                page,
                parent,
                index: u32::try_from(index).ok()?,
                holders,
            }
        };
        Some(())
    })
}
