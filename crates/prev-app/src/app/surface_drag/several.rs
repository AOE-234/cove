//! A drop of several things that are not all files. Each is read as it is when
//! it comes alone, so no address is fetched that would not be then.
use base64::Engine;
use prev::drag::{self, Dropped};

/// How many are fetched at the same time.
const AT_ONCE: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// Onto the page or photo that shows, each a little beside the last.
    Marks,
    /// Among the pages of a PDF, which takes several only as files.
    Pages,
    /// Among the photos of a window, as files.
    Photos,
}

/// The type and contents of each thing in `list`, if it holds several and not
/// only files.
pub(super) fn several(mime: &str, list: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    if mime != prev::dnd::URI_LIST_MIME {
        return None;
    }
    let uris = prev::dnd::parse_uri_list(&String::from_utf8_lossy(list));
    if uris.len() < 2 || uris.iter().all(|uri| uri.starts_with("file://")) {
        return None;
    }
    let one = |uri: String| {
        let picture = uri.strip_prefix("data:").and_then(|picture| {
            let (kind, contents) = picture.split_once(";base64,")?;
            let bytes = base64::prelude::BASE64_STANDARD.decode(contents).ok()?;
            Some((kind.to_owned(), bytes))
        });
        picture.unwrap_or_else(|| (prev::dnd::URI_LIST_MIME.to_owned(), uri.into_bytes()))
    };
    Some(uris.into_iter().map(one).collect())
}

/// Reads all, in their order. What becomes files comes last, together: their
/// pages or photos would else change what the rest was dropped on.
pub(super) fn read(things: Vec<(String, Vec<u8>)>, way: Way) -> Vec<Dropped> {
    let one = |(mime, data): (String, Vec<u8>)| match way {
        Way::Photos => drag::decode_as_file(&mime, data),
        Way::Marks => drag::decode(&mime, data),
        Way::Pages => as_file(drag::decode(&mime, data)),
    };
    let mut read = Vec::new();
    let mut things = things.into_iter().peekable();
    while things.peek().is_some() {
        let some: Vec<_> = things.by_ref().take(AT_ONCE).collect();
        std::thread::scope(|scope| {
            let some: Vec<_> = (some.into_iter())
                .map(|thing| scope.spawn(move || one(thing)))
                .collect();
            read.extend((some.into_iter()).map(|one| one.join().unwrap_or(Dropped::Nothing)));
        });
    }
    let mut files = Vec::new();
    read.retain_mut(|dropped| {
        let Dropped::Files(paths) = dropped else {
            return true;
        };
        files.append(paths);
        false
    });
    if !files.is_empty() {
        read.push(Dropped::Files(files));
    }
    read
}

/// A picture or PDF as a file of Cove's own, gone when Cove quits.
fn as_file(dropped: Dropped) -> Dropped {
    let file = match &dropped {
        Dropped::Image(picture) => {
            drag::png(picture).map(|png| drag::temp_file("Picture.png", &png))
        }
        Dropped::Pages(pdf) => Some(drag::temp_file("Pages.pdf", pdf)),
        _ => return dropped,
    };
    file.and_then(Result::ok)
        .map_or(Dropped::Nothing, |path| Dropped::Files(vec![path]))
}
