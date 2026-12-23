//! The programs Cove draws with, compiled already. Windows' own compiler
//! (FXC, `d3dcompiler_47.dll`) takes them a fifth of a second at every start,
//! though it always makes the same of the same text. Each is kept under all it
//! was made from; any other text goes to FXC.
//!
//! The test `gpu_compiled` in `prev-app` fails when one Cove uses is missing
//! here, and says how to add it.

/// One after another: 16 bytes for what it was made from, 4 for its length
/// and the program itself.
static KEPT: &[u8] = include_bytes!("compiled.bin");

/// What FXC had to compile after all, in the same form.
#[cfg(debug_assertions)]
pub static MISSED: parking_lot::Mutex<alloc::vec::Vec<u8>> =
    parking_lot::Mutex::new(alloc::vec::Vec::new());

/// Stands for everything a program is made from (FNV-1a, 128 bits).
pub(super) fn key(source: &str, entry_point: &str, stage: &str, flags: u32) -> u128 {
    let parts = [
        source.as_bytes(),
        entry_point.as_bytes(),
        stage.as_bytes(),
        &flags.to_le_bytes(),
    ];
    // No text holds a byte of 255, so the parts cannot run into each other.
    let bytes = parts
        .into_iter()
        .flat_map(|part| part.iter().chain(&[0xff]));
    bytes.fold(
        0x6c62_272e_07bb_0142_62b8_2175_6295_c58d,
        |key: u128, byte| {
            (key ^ u128::from(*byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        },
    )
}

pub(super) fn find(key: u128) -> Option<&'static [u8]> {
    find_in(KEPT, key)
}

fn find_in(mut rest: &[u8], key: u128) -> Option<&[u8]> {
    while let Some((name, after)) = rest.split_first_chunk() {
        let (length, after) = after.split_first_chunk()?;
        let (program, after) = after.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        if u128::from_le_bytes(*name) == key {
            return Some(program);
        }
        rest = after;
    }
    None
}

#[cfg(debug_assertions)]
pub(super) fn missed(key: u128, program: &[u8]) {
    let mut missed = MISSED.lock();
    // Two threads may have made the same one.
    if find_in(&missed, key).is_some() {
        return;
    }
    missed.extend(key.to_le_bytes());
    missed.extend((program.len() as u32).to_le_bytes());
    missed.extend(program);
}
