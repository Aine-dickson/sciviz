//! The item bundle (`svf_core::bundle`): round trip, refusal of bad bytes, and that an item compiles from a bundle to
//! exactly what it compiles to from its files.

use std::collections::BTreeMap;

use svf_core::bundle::{Bundle, BundleError, ITEM_ENTRY};

fn folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items")
}

fn read(name: &str) -> Result<Vec<u8>, String> {
    let plain = std::path::Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return Err("the file name must be a plain relative path".to_owned());
    }
    std::fs::read(folder().join(name)).map_err(|e| e.to_string())
}

fn item_text(name: &str) -> String {
    String::from_utf8(read(name).unwrap()).unwrap()
}

#[test]
fn a_bundle_survives_bytes_and_back_and_the_bytes_are_stable() {
    let item = item_text("digestive.item.ron");
    let bundle = Bundle::pack(&item, &read).expect("the digestive item packs");
    let bytes = bundle.to_bytes();
    let again = Bundle::from_bytes(&bytes).expect("reads back");
    assert_eq!(again, bundle);
    assert_eq!(again.to_bytes(), bytes, "writing is deterministic");
}

#[test]
fn packing_keeps_exactly_the_files_the_item_names() {
    let digestive = Bundle::pack(&item_text("digestive.item.ron"), &read).unwrap();
    let names: Vec<&str> = digestive.file_names().collect();
    assert!(names.contains(&"digestive-bp3d.tract.ron"), "{names:?}");
    assert!(names.iter().any(|n| n.ends_with(".svfmesh")), "the tract's meshes travel too: {names:?}");
    let circuit = Bundle::pack(&item_text("simple-circuit.item.ron"), &read).unwrap();
    assert_eq!(circuit.file_names().count(), 0, "a plain item needs no files");
}

#[test]
fn an_item_compiles_from_a_bundle_exactly_as_from_files() {
    for name in ["simple-circuit.item.ron", "digestive.item.ron", "breathing-circulation.item.ron", "water-molecules.item.ron"] {
        let text = item_text(name);
        let from_files = svf_core::item::compile_str_with(&text, &read).unwrap().to_ron();
        let bundle = Bundle::from_bytes(&Bundle::pack(&text, &read).unwrap().to_bytes()).unwrap();
        assert_eq!(bundle.compile().unwrap().to_ron(), from_files, "{name}");
    }
}

fn small() -> Vec<u8> {
    Bundle::pack(&item_text("simple-circuit.item.ron"), &read).unwrap().to_bytes()
}

#[test]
fn bad_bytes_are_refused_with_the_reason() {
    let good = small();
    assert_eq!(Bundle::from_bytes(b"hello"), Err(BundleError::NotABundle));
    assert_eq!(Bundle::from_bytes(&good[..good.len() - 1]), Err(BundleError::Damaged));
    assert_eq!(Bundle::from_bytes(&good[..14]), Err(BundleError::Truncated));
    let mut flipped = good.clone();
    flipped[good.len() / 2] ^= 0x01;
    assert_eq!(Bundle::from_bytes(&flipped), Err(BundleError::Damaged));
    let mut other_version = good;
    other_version[9] = b'2';
    assert_eq!(Bundle::from_bytes(&other_version), Err(BundleError::NotABundle));
}

#[test]
fn unsafe_or_missing_entries_are_refused() {
    let mut files = BTreeMap::new();
    for bad in ["../x", "a/b", "a\\b", "", "..", "item.ron", "C:x"] {
        files.insert(bad.to_owned(), vec![1]);
        assert!(matches!(Bundle::new("x".to_owned(), files.clone()), Err(BundleError::BadName(_))), "{bad}");
        files.clear();
    }
    // A bundle whose item entry is missing: build bytes by hand with one file and a correct hash.
    let mut body = Vec::new();
    body.extend_from_slice(b"SVFBUNDLE1\n");
    body.extend_from_slice(&1u32.to_le_bytes());
    body.extend_from_slice(&1u32.to_le_bytes());
    body.extend_from_slice(b"a");
    body.extend_from_slice(&1u64.to_le_bytes());
    body.push(7);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in &body {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    body.extend_from_slice(&hash.to_le_bytes());
    assert_eq!(Bundle::from_bytes(&body), Err(BundleError::NoItem));
    assert!(ITEM_ENTRY == "item.ron");
}

#[test]
fn a_bundle_missing_a_file_the_item_needs_fails_to_compile_and_says_which() {
    let item = item_text("digestive.item.ron");
    let bare = Bundle::new(item, BTreeMap::new()).unwrap();
    let error = bare.compile().unwrap_err().to_string();
    assert!(error.contains("digestive-bp3d.tract.ron") && error.contains("not in the bundle"), "{error}");
}

#[test]
fn packing_an_item_whose_file_is_missing_fails_cleanly() {
    let item = item_text("digestive.item.ron");
    let nothing = |_: &str| -> Result<Vec<u8>, String> { Err("no such file".to_owned()) };
    assert!(matches!(Bundle::pack(&item, &nothing), Err(BundleError::Pack(_))));
}
