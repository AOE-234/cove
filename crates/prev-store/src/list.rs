//! Lists people's own entries are kept in. An entry that cannot be read, from
//! a slip by hand or a later Cove, is passed over and stays in the file.

use std::io;
use std::path::Path;

use serde::{Serialize, de::DeserializeOwned};
use toml::{Table, Value};

/// What a list file holds beside the entries that were read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Rest {
    odd: Vec<Value>,
    pub keys: Table,
}

/// Compared only to see whether a list changed. A number that is not one
/// makes it look changed, which costs a write.
impl Eq for Rest {}

fn split<T: DeserializeOwned>(values: Vec<Value>) -> (Vec<T>, Vec<Value>) {
    let (mut good, mut odd) = (Vec::new(), Vec::new());
    for value in values {
        match value.clone().try_into() {
            Ok(entry) => good.push(entry),
            Err(_) => odd.push(value),
        }
    }
    (good, odd)
}

/// The list under `key`. A missing file is an empty one. One that is not TOML
/// is an error, so a change never replaces it.
pub(crate) fn read<T: DeserializeOwned>(path: &Path, key: &str) -> io::Result<(Vec<T>, Rest)> {
    let mut keys: Table = crate::read_toml(path)?;
    let (entries, odd) = match keys.remove(key) {
        Some(Value::Array(values)) => split(values),
        Some(_) => return Err(io::Error::other(format!("`{key}` is not a list"))),
        None => (Vec::new(), Vec::new()),
    };
    Ok((entries, Rest { odd, keys }))
}

/// As [`read`], for entries with a list of their own under `inside`: one odd
/// part there does not hide the others.
pub(crate) fn read_nested<T: DeserializeOwned, Part: DeserializeOwned + Serialize>(
    path: &Path,
    key: &str,
    inside: &str,
) -> io::Result<(Vec<T>, Rest)> {
    let (mut entries, mut rest) = read(path, key)?;
    for mut value in std::mem::take(&mut rest.odd) {
        let parts = value.get_mut(inside).and_then(Value::as_array_mut);
        let Some(parts) = parts.map(std::mem::take) else {
            rest.odd.push(value);
            continue;
        };
        let (good, odd) = split::<Part>(parts.clone());
        let with = |parts: Vec<Value>| {
            let mut value = value.clone();
            value[inside] = parts.into();
            value
        };
        let good: Vec<Value> = good
            .iter()
            .filter_map(|p| Value::try_from(p).ok())
            .collect();
        match with(good.clone()).try_into() {
            Ok(entry) if !odd.is_empty() => {
                if !good.is_empty() {
                    entries.push(entry);
                }
                rest.odd.push(with(odd));
            }
            _ => rest.odd.push(with(parts)),
        }
    }
    Ok((entries, rest))
}

pub(crate) fn write<T: Serialize>(
    path: &Path,
    key: &str,
    entries: &[T],
    rest: &Rest,
) -> io::Result<()> {
    let mut all = rest.keys.clone();
    let entries = entries.iter().map(Value::try_from);
    let mut entries: Vec<Value> = entries
        .collect::<Result<_, _>>()
        .map_err(io::Error::other)?;
    entries.extend(rest.odd.iter().cloned());
    all.insert(key.into(), entries.into());
    crate::write_toml(path, &all)
}
