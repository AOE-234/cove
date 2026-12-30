//! Find embedded notes and erase GPS data in TIFF files and EXIF blocks.

const SUB_PICTURES: u16 = 330;
const GPS_POINTER: u16 = 0x8825;
const DESCRIPTION: u16 = 0x010E;
const ENTRY: usize = 12;

struct Tiff<'a> {
    data: &'a mut [u8],
    big_endian: bool,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a mut [u8]) -> Option<Self> {
        let big_endian = match data.get(..4)? {
            [b'I', b'I', 42, 0] => false,
            [b'M', b'M', 0, 42] => true,
            _ => return None,
        };
        Some(Self { data, big_endian })
    }

    fn u16(&self, offset: usize) -> Option<u16> {
        let bytes: [u8; 2] = self.data.get(offset..offset + 2)?.try_into().ok()?;
        Some(if self.big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    fn u32(&self, offset: usize) -> Option<u32> {
        let bytes: [u8; 4] = self.data.get(offset..offset + 4)?.try_into().ok()?;
        Some(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    fn put_u16(&mut self, offset: usize, value: u16) -> Option<()> {
        let bytes = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        self.data
            .get_mut(offset..offset + 2)?
            .copy_from_slice(&bytes);
        Some(())
    }

    fn zero(&mut self, start: usize, length: usize) -> Option<()> {
        self.data
            .get_mut(start..start.checked_add(length)?)?
            .fill(0);
        Some(())
    }

    fn first_ifd(&self) -> Option<usize> {
        self.u32(4).map(|offset| offset as usize)
    }

    /// Offsets of the entries of the directory at `ifd`, checked to fit.
    fn entries(&self, ifd: usize) -> Option<(usize, Vec<usize>)> {
        let count = usize::from(self.u16(ifd)?);
        let first = ifd + 2;
        let end = first.checked_add(count * ENTRY)?.checked_add(4)?;
        (end <= self.data.len()).then(|| {
            (
                count,
                (0..count).map(|index| first + index * ENTRY).collect(),
            )
        })
    }

    /// The first directory and all that follow it: further pages, the small
    /// preview, and the pictures inside a page.
    fn directories(&self) -> Option<Vec<usize>> {
        let mut seen = std::collections::HashSet::new();
        let (mut found, mut inside) = (Vec::new(), vec![self.first_ifd()?]);
        while let Some(mut ifd) = inside.pop() {
            if seen.contains(&ifd) {
                continue;
            }
            while ifd != 0 {
                if !seen.insert(ifd) {
                    return None;
                }
                found.push(ifd);
                let (count, entries) = self.entries(ifd)?;
                for entry in entries {
                    if self.u16(entry) == Some(SUB_PICTURES) {
                        inside.extend(self.pointers(entry)?);
                    }
                }
                ifd = self.u32(ifd + 2 + count * ENTRY)? as usize;
            }
        }
        Some(found)
    }

    /// The directories an entry names.
    fn pointers(&self, entry: usize) -> Option<Vec<usize>> {
        if self.length(entry)? <= 4 {
            return Some(vec![self.u32(entry + 8)? as usize]);
        }
        let (at, length) = self.external_value(entry)?;
        let each = (at..at + length).step_by(4);
        each.map(|at| self.u32(at).map(|ifd| ifd as usize))
            .collect()
    }

    /// Drops an entry: shifts the later ones and the next directory's offset
    /// up by one, and clears the freed tail.
    fn drop_entry(&mut self, ifd: usize, count: usize, entry: usize) -> Option<()> {
        let tail_end = ifd + 2 + count * ENTRY + 4;
        self.data.copy_within(entry + ENTRY..tail_end, entry);
        self.zero(tail_end - ENTRY, ENTRY)?;
        self.put_u16(ifd, (count - 1) as u16)
    }

    fn length(&self, entry: usize) -> Option<usize> {
        let unit = match self.u16(entry + 2)? {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 | 16..=18 => 8,
            _ => return None,
        };
        Some(unit * self.u32(entry + 4)? as usize)
    }

    /// Bytes of an entry's value when it does not fit in the entry itself.
    fn external_value(&self, entry: usize) -> Option<(usize, usize)> {
        let length = self.length(entry)?;
        (length > 4)
            .then(|| (self.u32(entry + 8).map(|offset| offset as usize), length))
            .and_then(|(offset, length)| {
                let offset = offset?;
                (offset.checked_add(length)? <= self.data.len()).then_some((offset, length))
            })
    }
}

/// Where the values of `tag` are, in any directory of a TIFF file.
pub(crate) fn values(tiff: &mut [u8], tag: u16) -> Vec<std::ops::Range<usize>> {
    let Some(tiff) = Tiff::new(tiff) else {
        return Vec::new();
    };
    let directories = tiff.directories().unwrap_or_default();
    let entries = directories.iter().filter_map(|ifd| tiff.entries(*ifd));
    entries
        .flat_map(|(_, entries)| entries)
        .filter(|entry| tiff.u16(*entry) == Some(tag))
        .filter_map(|entry| tiff.external_value(entry))
        .map(|(offset, length)| offset..offset + length)
        .collect()
}

/// Says that the first picture's one channel without a name is transparency.
pub(crate) fn name_transparency(tiff: &mut [u8]) -> Option<()> {
    const EXTRA_SAMPLES: u16 = 338;
    let mut tiff = Tiff::new(tiff)?;
    let (_, entries) = tiff.entries(tiff.first_ifd()?)?;
    let entry = |entry: &usize| tiff.u16(*entry) == Some(EXTRA_SAMPLES);
    let entry = entries.into_iter().find(entry)?;
    let short = tiff.u16(entry + 2)? == 3 && tiff.u32(entry + 4)? == 1;
    short.then(|| tiff.put_u16(entry + 8, 2))?
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExifError;

impl std::fmt::Display for ExifError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the EXIF data is malformed")
    }
}

impl std::error::Error for ExifError {}

/// Remove GPS entries and wipe their values, including in thumbnail directories.
pub fn remove_gps(tiff: &mut [u8]) -> Result<bool, ExifError> {
    let malformed = ExifError;
    let Some(mut tiff) = Tiff::new(tiff) else {
        return Err(malformed);
    };
    let mut removed = false;
    for ifd in tiff.directories().ok_or(ExifError)? {
        while remove_directory_gps(&mut tiff, ifd)? {
            removed = true;
        }
    }
    Ok(removed)
}

fn remove_directory_gps(tiff: &mut Tiff<'_>, ifd: usize) -> Result<bool, ExifError> {
    let malformed = ExifError;
    let (count, entries) = tiff.entries(ifd).ok_or(malformed.clone())?;
    let Some(position) = entries
        .iter()
        .position(|entry| tiff.u16(*entry) == Some(GPS_POINTER))
    else {
        return Ok(false);
    };
    let gps = tiff.u32(entries[position] + 8).ok_or(malformed.clone())? as usize;

    // Overwrite the GPS values, then the GPS directory itself.
    {
        let (gps_count, gps_entries) = tiff.entries(gps).ok_or(malformed.clone())?;
        for entry in gps_entries {
            if let Some((offset, length)) = tiff.external_value(entry) {
                tiff.zero(offset, length).ok_or(malformed.clone())?;
            }
        }
        tiff.zero(gps, 2 + gps_count * ENTRY + 4)
            .ok_or(malformed.clone())?;
    }

    tiff.drop_entry(ifd, count, entries[position])
        .ok_or(malformed)?;
    Ok(true)
}

/// Whether a camera maker's notes mean the same anywhere in a file: their
/// places are counted from their own start, and all are inside. Apple and
/// Fujifilm write such notes. So do Nikon and Olympus, but with a preview of
/// the photo as it was, and others count from the start of the EXIF block.
pub(crate) fn maker_stands_alone(notes: &[u8]) -> bool {
    let whole = |ifd: Option<usize>, big_endian: bool| {
        let data = &mut notes.to_vec();
        let tiff = Tiff { data, big_endian };
        let (_, entries) = tiff.entries(ifd?)?;
        let inside = |entry: &usize| {
            let length = tiff.length(*entry);
            length.is_some_and(|n| n <= 4) || tiff.external_value(*entry).is_some()
        };
        Some(entries.iter().all(inside))
    };
    let picture = notes.windows(3).any(|part| part == b"\xff\xd8\xff");
    let fits = if notes.starts_with(b"Apple iOS\0") {
        whole(Some(14), notes.get(12..14) == Some(b"MM"))
    } else if notes.starts_with(b"FUJIFILM") {
        let start = notes.get(8..12).and_then(|at| at.try_into().ok());
        whole(start.map(|at| u32::from_le_bytes(at) as usize), false)
    } else {
        None
    };
    fits == Some(true) && !picture
}

/// Whether a block that shows no place has none: every directory can be
/// read, and none holds coordinates. Without a fix a camera writes 0/0.
pub(crate) fn clear_of_places(tiff: &mut [u8]) -> bool {
    let Some(tiff) = Tiff::new(tiff) else {
        return false;
    };
    let places = |ifd| {
        let (_, entries) = tiff.entries(ifd)?;
        let mut found = false;
        for entry in entries {
            if tiff.u16(entry)? != GPS_POINTER {
                continue;
            }
            let (_, gps) = tiff.entries(tiff.u32(entry + 8)? as usize)?;
            for entry in gps {
                let tag = tiff.u16(entry)?;
                // Where the camera stood, and what it pointed at.
                if matches!(tag, 2 | 4 | 20 | 22) {
                    let (at, length) = tiff.external_value(entry)?;
                    let parts = tiff.data[at..at + length].as_chunks::<8>().0;
                    found |= parts.iter().any(|part| part[4..] != [0; 4]);
                }
                // The area's name, behind eight bytes that name its alphabet.
                if tag == 28 && tiff.length(entry)? > 8 {
                    let (at, length) = tiff.external_value(entry)?;
                    let name = &tiff.data[at + 8..at + length];
                    found |= name.iter().any(|byte| !matches!(byte, 0 | b' '));
                }
            }
        }
        Some(found)
    };
    let all = tiff.directories();
    all.is_some_and(|all| all.into_iter().all(|ifd| places(ifd) == Some(false)))
}

/// Removes the caption cameras and older programs write, and its text.
pub(crate) fn remove_description(tiff: &mut [u8]) -> Option<bool> {
    let mut tiff = Tiff::new(tiff)?;
    let ifd = tiff.first_ifd()?;
    let mut removed = false;
    while drop_description(&mut tiff, ifd)? {
        removed = true;
    }
    Some(removed)
}

fn drop_description(tiff: &mut Tiff<'_>, ifd: usize) -> Option<bool> {
    let (count, entries) = tiff.entries(ifd)?;
    let caption = |entry: &usize| tiff.u16(*entry) == Some(DESCRIPTION);
    let Some(entry) = entries.into_iter().find(caption) else {
        return Some(false);
    };
    if let Some((at, length)) = tiff.external_value(entry) {
        // A length with a fault must not reach the notes behind the text.
        let text = &tiff.data[at..at + length];
        let end = text.iter().position(|byte| *byte == 0).unwrap_or(length);
        tiff.zero(at, end)?;
    }
    tiff.drop_entry(ifd, count, entry)?;
    Some(true)
}

/// Test fixtures: a little-endian EXIF block with a make, an orientation
/// and a GPS directory.
#[cfg(test)]
pub(crate) mod fixture {
    fn entry(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }

    pub const LATITUDE: [u32; 6] = [52, 1, 30, 1, 0, 1];
    pub const LONGITUDE: [u32; 6] = [13, 1, 24, 1, 0, 1];

    pub const PREVIEW: &[u8] = b"the photo as it was";

    /// The same, with a small preview after it.
    pub fn with_preview(orientation: u16) -> Vec<u8> {
        let mut out = exif(orientation);
        let directory = out.len() as u32;
        out[46..50].copy_from_slice(&directory.to_le_bytes());
        let data = directory + 2 + 3 * 12 + 4;
        out.extend_from_slice(&3u16.to_le_bytes());
        entry(&mut out, 0x0103, 3, 1, 6);
        entry(&mut out, 0x0201, 4, 1, data);
        entry(&mut out, 0x0202, 4, 1, PREVIEW.len() as u32);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(PREVIEW);
        out
    }

    /// Make "prevcam", the given orientation, and GPS 52°30' N, 13°24' W.
    pub fn exif(orientation: u16) -> Vec<u8> {
        let mut out = b"II*\0".to_vec();
        out.extend_from_slice(&8u32.to_le_bytes());
        // IFD0 at 8: make, orientation, GPS pointer.
        let ifd0_size = 2 + 3 * 12 + 4;
        let make_offset = 8 + ifd0_size;
        let make = b"prevcam\0";
        let gps_offset = make_offset + make.len();
        out.extend_from_slice(&3u16.to_le_bytes());
        entry(&mut out, 0x010F, 2, make.len() as u32, make_offset as u32);
        entry(&mut out, 0x0112, 3, 1, u32::from(orientation));
        entry(&mut out, 0x8825, 4, 1, gps_offset as u32);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(make);
        // GPS IFD: references and three rationals each for latitude and longitude.
        let values_offset = gps_offset + 2 + 4 * 12 + 4;
        out.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut out, 0x0001, 2, 2, u32::from_le_bytes(*b"N\0\0\0"));
        entry(&mut out, 0x0002, 5, 3, values_offset as u32);
        entry(&mut out, 0x0003, 2, 2, u32::from_le_bytes(*b"W\0\0\0"));
        entry(&mut out, 0x0004, 5, 3, (values_offset + 24) as u32);
        out.extend_from_slice(&0u32.to_le_bytes());
        for value in LATITUDE.iter().chain(&LONGITUDE) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(tiff: &[u8]) -> exif::Exif {
        exif::Reader::new().read_raw(tiff.to_vec()).unwrap()
    }

    #[test]
    fn removes_gps_and_overwrites_it() {
        let mut data = fixture::exif(1);
        assert!(
            read(&data)
                .get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY)
                .is_some()
        );
        assert_eq!(remove_gps(&mut data), Ok(true));
        let exif = read(&data);
        assert!(
            exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY)
                .is_none()
        );
        assert!(
            exif.get_field(exif::Tag::GPSInfoIFDPointer, exif::In::PRIMARY)
                .is_none()
        );
        assert!(
            exif.get_field(exif::Tag::Make, exif::In::PRIMARY).is_some(),
            "other tags survive"
        );
        let latitude: Vec<u8> = fixture::LATITUDE
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        assert!(
            !data
                .windows(latitude.len())
                .any(|window| window == latitude),
            "GPS values are overwritten"
        );
        assert_eq!(remove_gps(&mut data), Ok(false), "nothing left to remove");
    }

    #[test]
    fn malformed_data_is_an_error_not_a_panic() {
        assert!(remove_gps(&mut b"not tiff".to_vec()).is_err());
        let mut truncated = fixture::exif(1);
        truncated.truncate(20);
        assert!(remove_gps(&mut truncated).is_err());
        for length in 0..fixture::exif(1).len() {
            let mut cut = fixture::exif(6);
            cut.truncate(length);
            let _ = remove_gps(&mut cut);
            let _ = crate::tiff_meta::edited_exif(&cut, usize::MAX);
        }
    }
}

#[test]
fn a_second_directory_cannot_keep_a_location() {
    let mut bytes = fixture::exif(1);
    // Move the original directory behind a new empty primary directory.
    let next = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&next.to_le_bytes());
    bytes.extend_from_slice(&[0, 0, 8, 0, 0, 0]);
    assert_eq!(remove_gps(&mut bytes), Ok(true));
    assert_eq!(remove_gps(&mut bytes), Ok(false));
    assert!(bytes[58..next as usize].iter().all(|b| *b == 0));
}
