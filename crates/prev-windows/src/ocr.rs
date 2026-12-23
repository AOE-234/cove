//! Reads the words in a picture with Windows' own text recognition, on the
//! computer itself.

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// A word and its corners in the picture, as parts of its width and
/// height: top left, top right, bottom left and bottom right of the word
/// the way it reads.
#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    pub corners: [(f32, f32); 4],
}

/// Shades of grey, a byte each, top row first.
struct Grey {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Grey {
    /// The picture on white, made smaller by a whole number when Windows
    /// would refuse its size.
    fn new(width: usize, height: usize, rgba: &[u8], most: usize) -> Self {
        let by = width.max(height).div_ceil(most.max(1)).max(1);
        let grey = |x: usize, y: usize| {
            let at = (y * width + x) * 4;
            let [r, g, b, a] = [0, 1, 2, 3].map(|n| u32::from(rgba[at + n]));
            let light = (r * 77 + g * 150 + b * 29) >> 8;
            (light * a + 255 * (255 - a)) / 255
        };
        let (across, down) = (width / by, height / by);
        let mut pixels = Vec::with_capacity(across * down);
        for y in 0..down {
            for x in 0..across {
                let sum: u32 = (0..by * by)
                    .map(|n| grey(x * by + n % by, y * by + n / by))
                    .sum();
                pixels.push((sum / (by * by) as u32) as u8);
            }
        }
        Self {
            width: across,
            height: down,
            pixels,
        }
    }

    /// A quarter turn clockwise.
    fn turned(&self) -> Self {
        let mut pixels = Vec::with_capacity(self.pixels.len());
        for x in 0..self.width {
            pixels.extend(
                (0..self.height)
                    .rev()
                    .map(|y| self.pixels[y * self.width + x]),
            );
        }
        Self {
            width: self.height,
            height: self.width,
            pixels,
        }
    }
}

/// Where a place in a picture given a quarter turn clockwise was before.
fn turned_back((x, y): (f32, f32)) -> (f32, f32) {
    (y, 1. - x)
}

type Lines = Vec<Vec<Word>>;

fn read_upright(engine: &OcrEngine, picture: &Grey) -> windows::core::Result<Lines> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(&picture.pixels)?;
    let (width, height) = (picture.width as i32, picture.height as i32);
    let picture = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Gray8,
        width,
        height,
    )?;
    let found = engine.RecognizeAsync(&picture)?.join()?;
    // Boxes are straight; a slanted scan was straightened about its middle.
    let slant = found
        .TextAngle()
        .and_then(|angle| angle.Value())
        .unwrap_or(0.);
    let (sin, cos) = (slant as f32).to_radians().sin_cos();
    let (width, height) = (width as f32, height as f32);
    let place = |x: f32, y: f32| {
        let (x, y) = (x - width / 2., y - height / 2.);
        let (x, y) = (
            x * cos - y * sin + width / 2.,
            x * sin + y * cos + height / 2.,
        );
        ((x / width).clamp(0., 1.), (y / height).clamp(0., 1.))
    };
    let mut lines = Vec::new();
    for line in found.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let area = word.BoundingRect()?;
            let (right, bottom) = (area.X + area.Width, area.Y + area.Height);
            words.push(Word {
                text: word.Text()?.to_string(),
                corners: [
                    place(area.X, area.Y),
                    place(right, area.Y),
                    place(area.X, bottom),
                    place(right, bottom),
                ],
            });
        }
        if !words.is_empty() {
            lines.push(words);
        }
    }
    Ok(lines)
}

/// How many letters are in words that look like words, and how many
/// letters there are. Text read sideways or upside down comes out as odd
/// marks and capitals in the middle of words.
fn sense(lines: &Lines) -> (usize, usize) {
    let (mut good, mut all) = (0, 0);
    for word in lines.iter().flatten() {
        let core = word.text.trim_matches(|c: char| c.is_ascii_punctuation());
        let count = core.chars().count();
        all += word.text.chars().count();
        let plain = core.chars().all(char::is_alphabetic)
            && (core.chars().skip(1).all(|c| !c.is_uppercase())
                || core.chars().all(|c| !c.is_lowercase()));
        let number = core
            .chars()
            .all(|c| c.is_ascii_digit() || ".,:/-".contains(c));
        if count >= 2 && (plain || number) {
            good += count;
        }
    }
    (good, all)
}

/// The quarter turns still worth trying once a page has been read as it is.
/// Upside down, up to two letters in three pass for words: "buoy" reads
/// "Konq". Text on its side gives next to none.
fn turns_to_try(good: usize, all: usize) -> &'static [usize] {
    match (good, all) {
        (_, ..60) => &[1, 2, 3],
        _ if good * 10 >= all * 9 => &[],
        _ if good * 2 >= all => &[2],
        _ => &[1, 2, 3],
    }
}

fn engine() -> Option<OcrEngine> {
    OcrEngine::TryCreateFromUserProfileLanguages()
        .ok()
        .or_else(|| {
            // None of the reader's languages: any that is installed.
            let languages = OcrEngine::AvailableRecognizerLanguages().ok()?;
            let any: Language = languages.into_iter().next()?;
            OcrEngine::TryCreateFromLanguage(&any).ok()
        })
}

/// The lines of words in a picture of `width` by `height` pixels: red,
/// green, blue and how solid, a byte each. Takes a moment, so not on the
/// window's thread.
pub fn read(width: u32, height: u32, rgba: &[u8]) -> Result<Lines, String> {
    let engine = engine().ok_or("Windows has no language installed that it can read text in.")?;
    let said = |error: windows::core::Error| error.message();
    let most = OcrEngine::MaxImageDimension().unwrap_or(2600) as usize;
    let mut picture = Grey::new(width as usize, height as usize, rgba, most);
    // Windows refuses pictures under 40 pixels a side.
    if picture.width < 40 || picture.height < 40 {
        return Ok(Vec::new());
    }
    let mut best = read_upright(&engine, &picture).map_err(said)?;
    let (mut good, all) = sense(&best);
    let turns = turns_to_try(good, all);
    // A page scanned sideways or upside down. Windows reads only upright
    // text, so the picture is turned until it makes the most sense.
    for quarter in 1..=turns.last().copied().unwrap_or(0) {
        picture = picture.turned();
        if !turns.contains(&quarter) {
            continue;
        }
        let mut lines = read_upright(&engine, &picture).map_err(said)?;
        let (sensible, _) = sense(&lines);
        if sensible > good {
            good = sensible;
            for word in lines.iter_mut().flatten() {
                for corner in &mut word.corners {
                    for _ in 0..quarter {
                        *corner = turned_back(*corner);
                    }
                }
            }
            best = lines;
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_picture_puts_its_corners_back() {
        let grey = Grey {
            width: 3,
            height: 2,
            pixels: vec![1, 2, 3, 4, 5, 6],
        };
        let turned = grey.turned();
        assert_eq!((turned.width, turned.height), (2, 3));
        assert_eq!(turned.pixels, [4, 1, 5, 2, 6, 3]);
        // The top left of the picture is at the top right once turned, and
        // the bottom left is there at the top left.
        assert_eq!(turned_back((1., 0.)), (0., 0.));
        assert_eq!(turned_back((0., 0.)), (0., 1.));
    }

    #[test]
    fn upside_down_text_makes_less_sense_than_the_right_way_up() {
        let words = |text: &str| {
            vec![
                text.split(' ')
                    .map(|text| Word {
                        text: text.into(),
                        corners: [(0., 0.); 4],
                    })
                    .collect(),
            ]
        };
        let (good, all) = sense(&words("Photosynthesis Exam, page 12"));
        assert!(good * 2 >= all);
        let (good, all) = sense(&words("wexE S!sa4tuhS0t0qd"));
        assert!(good * 2 < all);
    }

    /// Letters that made sense, of all read, on the sample scans in Windows.
    #[test]
    fn a_page_is_turned_unless_nearly_all_of_it_makes_sense() {
        assert!(turns_to_try(1017, 1019).is_empty());
        assert_eq!(turns_to_try(583, 895), [2]);
        assert_eq!(turns_to_try(0, 400), [1, 2, 3]);
        assert_eq!(turns_to_try(20, 20), [1, 2, 3]);
    }

    #[test]
    fn a_large_picture_is_made_smaller_and_clear_parts_are_white() {
        let rgba = [[0, 0, 0, 255], [0, 0, 0, 0]].concat().repeat(8);
        let grey = Grey::new(8, 2, &rgba, 4);
        assert_eq!((grey.width, grey.height), (4, 1));
        assert_eq!(grey.pixels, [127; 4]);
    }
}
