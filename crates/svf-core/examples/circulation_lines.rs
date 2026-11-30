//! Centrelines through the blood network and the airway of the BodyParts3D thorax (`docs/circulation-adaptation.md`,
//! step B3). The method and the segments live in `circulation_common`, which the fixture writer shares.
//!
//! Usage: `cargo run --release -p svf-core --example circulation_lines -- [<bp3d dir>] [<out dir>]`
//! Defaults: `datasets/bodyparts3d` (with `partof_element_parts.txt` and the elements unpacked into `circ-obj/`) and
//! `datasets/circulation/lines`. For every pair of neighbouring segments it takes the contact patches with the one
//! before and the one after, builds a harmonic-field centreline through the segment, and checks it. The report goes to
//! stdout and `<out dir>/lines-report.txt`. The tool exits non-zero, after the report, if a check fails.

mod circulation_common;

use std::{fs, path::PathBuf, process};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(1).map_or("datasets/bodyparts3d", String::as_str));
    let out_dir = PathBuf::from(args.get(2).map_or("datasets/circulation/lines", String::as_str));
    let segs = circulation_common::load_segments("circulation_lines", &dir);
    let (_, report, failures) = circulation_common::make_lines(&segs);
    fs::create_dir_all(&out_dir).unwrap_or_else(|e| circulation_common::fail("circulation_lines", format!("{}: {e}", out_dir.display())));
    fs::write(out_dir.join("lines-report.txt"), &report).unwrap_or_else(|e| circulation_common::fail("circulation_lines", e));
    print!("{report}");
    if !failures.is_empty() { process::exit(2); }
}
