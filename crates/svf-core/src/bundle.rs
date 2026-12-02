//! The item bundle: one file that holds an item document and every file it names (a tract file, mesh containers), so a
//! host that cannot read a folder (a browser, a phone app) can load an item from one fetch.
//!
//! Layout, little-endian: the magic `SVFBUNDLE1\n`; a `u32` entry count; per entry a `u32` name length, the UTF-8 name, a
//! `u64` data length and the data; then a `u64` FNV-1a hash of every byte before it. The item document is the entry named
//! [`ITEM_ENTRY`]; entries are written in name order, so the same inputs always give the same bytes. This crate does no file
//! IO: [`Bundle::pack`] takes a reader, as [`crate::item::compile_str_with`] does.

use std::{cell::RefCell, collections::BTreeMap, error::Error, fmt};

use crate::item::{compile_str_with, CompiledItem, FileReader, ItemError};

/// The entry that holds the item document.
pub const ITEM_ENTRY: &str = "item.ron";

const MAGIC: &[u8] = b"SVFBUNDLE1\n";
/// Refuses absurd bundles before allocating for them.
const MAX_ENTRIES: u32 = 4096;

/// A bundle: the item text and the files it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    item: String,
    files: BTreeMap<String, Vec<u8>>,
}

/// Why a bundle could not be made or read.
#[derive(Debug, PartialEq, Eq)]
pub enum BundleError {
    /// The bytes do not start with the bundle magic (not a bundle, or another version).
    NotABundle,
    /// The bytes end before the bundle does, or a length points past the end.
    Truncated,
    /// The hash at the end does not match: the file is damaged.
    Damaged,
    /// An entry name is not a plain file name (empty, a path, `..`, or the reserved item name).
    BadName(String),
    /// Two entries have the same name.
    Duplicate(String),
    /// The bundle has no item document.
    NoItem,
    /// The item document is not UTF-8 text.
    ItemNotText,
    /// Packing: the item asked for a file the reader could not give, or did not compile.
    Pack(String),
}

impl fmt::Display for BundleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotABundle => f.write_str("not an SVF bundle (wrong magic or version)"),
            Self::Truncated => f.write_str("the bundle is cut short"),
            Self::Damaged => f.write_str("the bundle is damaged (its hash does not match)"),
            Self::BadName(n) => write!(f, "'{n}' is not a plain file name"),
            Self::Duplicate(n) => write!(f, "'{n}' appears twice in the bundle"),
            Self::NoItem => write!(f, "the bundle has no '{ITEM_ENTRY}' entry"),
            Self::ItemNotText => write!(f, "'{ITEM_ENTRY}' is not UTF-8 text"),
            Self::Pack(m) => write!(f, "cannot pack the item: {m}"),
        }
    }
}

impl Error for BundleError {}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != ".."
        && name != "."
        && !name.contains(['/', '\\', '\0', ':'])
}

/// FNV-1a, 64 bit. A guard against damage in transit, not a security measure.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl Bundle {
    /// A bundle from the item text and its files. Names must be plain and not `item.ron`.
    ///
    /// # Errors
    /// [`BundleError::BadName`] for a name that is not a plain file name.
    pub fn new(item: String, files: BTreeMap<String, Vec<u8>>) -> Result<Self, BundleError> {
        for name in files.keys() {
            if !plain(name) || name == ITEM_ENTRY {
                return Err(BundleError::BadName(name.clone()));
            }
        }
        Ok(Self { item, files })
    }

    /// Compile the item once to learn which files it names, and keep exactly those, read through `reader`.
    ///
    /// # Errors
    /// [`BundleError::Pack`] if the item does not compile or a named file cannot be read.
    pub fn pack(item: &str, reader: FileReader<'_>) -> Result<Self, BundleError> {
        let seen: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new());
        let recording = |name: &str| -> Result<Vec<u8>, String> {
            let bytes = reader(name)?;
            seen.borrow_mut().insert(name.to_owned(), bytes.clone());
            Ok(bytes)
        };
        compile_str_with(item, &recording).map_err(|e| BundleError::Pack(e.to_string()))?;
        Self::new(item.to_owned(), seen.into_inner())
    }

    /// The item document text.
    #[must_use]
    pub fn item_text(&self) -> &str {
        &self.item
    }

    /// The names of the files that travel with the item, in order.
    pub fn file_names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// One bundled file.
    #[must_use]
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(Vec::as_slice)
    }

    /// Compile the item, reading its files from the bundle only.
    ///
    /// # Errors
    /// Whatever [`compile_str_with`] reports, including a file the bundle does not hold.
    pub fn compile(&self) -> Result<CompiledItem, ItemError> {
        let read = |name: &str| -> Result<Vec<u8>, String> {
            self.files.get(name).cloned().ok_or_else(|| format!("'{name}' is not in the bundle"))
        };
        compile_str_with(&self.item, &read)
    }

    /// The bundle's bytes. The same bundle always gives the same bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut entries: Vec<(&str, &[u8])> = vec![(ITEM_ENTRY, self.item.as_bytes())];
        entries.extend(self.files.iter().map(|(n, d)| (n.as_str(), d.as_slice())));
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&u32::try_from(entries.len()).expect("entry count fits").to_le_bytes());
        for (name, data) in entries {
            out.extend_from_slice(&u32::try_from(name.len()).expect("name length fits").to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(data);
        }
        let hash = fnv1a(&out);
        out.extend_from_slice(&hash.to_le_bytes());
        out
    }

    /// Read a bundle, refusing anything that is not exactly what [`Self::to_bytes`] writes.
    ///
    /// # Errors
    /// A [`BundleError`] naming what is wrong.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BundleError> {
        if !bytes.starts_with(MAGIC) {
            return Err(BundleError::NotABundle);
        }
        if bytes.len() < MAGIC.len() + 4 + 8 {
            return Err(BundleError::Truncated);
        }
        let (body, tail) = bytes.split_at(bytes.len() - 8);
        let expected = u64::from_le_bytes(tail.try_into().expect("eight bytes"));
        if fnv1a(body) != expected {
            return Err(BundleError::Damaged);
        }
        let mut at = MAGIC.len();
        let take = |at: &mut usize, n: usize| -> Result<&[u8], BundleError> {
            let end = at.checked_add(n).filter(|&e| e <= body.len()).ok_or(BundleError::Truncated)?;
            let slice = &body[*at..end];
            *at = end;
            Ok(slice)
        };
        let count = u32::from_le_bytes(take(&mut at, 4)?.try_into().expect("four bytes"));
        if count > MAX_ENTRIES {
            return Err(BundleError::Truncated);
        }
        let mut item: Option<Vec<u8>> = None;
        let mut files = BTreeMap::new();
        for _ in 0..count {
            let name_len = u32::from_le_bytes(take(&mut at, 4)?.try_into().expect("four bytes")) as usize;
            let name = std::str::from_utf8(take(&mut at, name_len)?)
                .map_err(|_| BundleError::BadName("(not UTF-8)".to_owned()))?
                .to_owned();
            let data_len = u64::from_le_bytes(take(&mut at, 8)?.try_into().expect("eight bytes"));
            let data_len = usize::try_from(data_len).map_err(|_| BundleError::Truncated)?;
            let data = take(&mut at, data_len)?.to_vec();
            if name == ITEM_ENTRY {
                if item.replace(data).is_some() {
                    return Err(BundleError::Duplicate(name));
                }
            } else {
                if !plain(&name) {
                    return Err(BundleError::BadName(name));
                }
                if files.insert(name.clone(), data).is_some() {
                    return Err(BundleError::Duplicate(name));
                }
            }
        }
        if at != body.len() {
            return Err(BundleError::Truncated);
        }
        let item = String::from_utf8(item.ok_or(BundleError::NoItem)?).map_err(|_| BundleError::ItemNotText)?;
        Ok(Self { item, files })
    }
}
