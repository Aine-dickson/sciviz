//! Wavefront OBJ reader for triangle surfaces (`docs/digestive-adaptation.md`, step B1).
//!
//! Reads `v` (position) and `f` (face) records. A face may use the `v`, `v/vt`, `v//vn` or `v/vt/vn` forms and
//! negative (relative) indices; a polygon with more than three corners is fanned from its first corner. Every other
//! record (`vn`, `vt`, `g`, `o`, `s`, `usemtl`, `mtllib`, ...) is ignored. The leading `#` comment lines are kept,
//! because sources such as BodyParts3D put the licence and the element's identity there. Errors name the line.

use crate::region_surface::P3;

/// An OBJ file read as triangles. `triangles` index into `points`.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjMesh {
    pub points: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
    /// The comment lines before the first record, without the leading `#` and surrounding spaces; empty ones dropped.
    pub header: Vec<String>,
}

impl ObjMesh {
    /// The value of a `Key : value` header line (as BodyParts3D writes them), matched on the trimmed key.
    #[must_use]
    pub fn header_value(&self, key: &str) -> Option<&str> {
        self.header.iter().find_map(|line| {
            let (k, v) = line.split_once(':')?;
            (k.trim() == key).then(|| v.trim())
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjErrorKind {
    /// A `v` record without three finite numbers.
    BadVertex,
    /// A face corner that is not a non-zero integer index.
    BadIndex,
    /// A face corner that points outside the vertices read so far.
    IndexOutOfRange,
    /// A face with fewer than three corners.
    TooFewCorners,
    /// A file with no faces.
    NoFaces,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjError {
    pub kind: ObjErrorKind,
    /// 1-based line number; 0 when the error concerns the whole file.
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ObjError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "OBJ: {}", self.message)
        } else {
            write!(f, "OBJ line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ObjError {}

/// Parse OBJ text.
///
/// # Errors
/// A bad vertex, a bad or out-of-range face index, a face with fewer than three corners, or no faces at all.
pub fn parse_obj(text: &str) -> Result<ObjMesh, ObjError> {
    let mut points: Vec<P3> = Vec::new();
    let mut triangles = Vec::new();
    let mut header = Vec::new();
    let mut in_header = true;
    let err = |kind, line, message: String| ObjError { kind, line, message };

    for (i, raw) in text.lines().enumerate() {
        let line_no = i + 1;
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            if in_header {
                let comment = comment.trim();
                if !comment.is_empty() {
                    header.push(comment.to_owned());
                }
            }
            continue;
        }
        in_header = false;
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => {
                let coords: Vec<f64> = fields.take(3).filter_map(|t| t.parse().ok()).collect();
                if coords.len() != 3 || coords.iter().any(|c| !c.is_finite()) {
                    return Err(err(ObjErrorKind::BadVertex, line_no, format!("a vertex needs three finite numbers: '{line}'")));
                }
                points.push([coords[0], coords[1], coords[2]]);
            }
            Some("f") => {
                let mut corners = Vec::new();
                for token in fields {
                    let index_text = token.split('/').next().unwrap_or("");
                    let index: i64 = index_text.parse().ok().filter(|&n| n != 0).ok_or_else(|| {
                        err(ObjErrorKind::BadIndex, line_no, format!("'{token}' is not a vertex index"))
                    })?;
                    let count = points.len() as i64;
                    let resolved = if index > 0 { index - 1 } else { count + index };
                    if !(0..count).contains(&resolved) {
                        return Err(err(
                            ObjErrorKind::IndexOutOfRange,
                            line_no,
                            format!("index {index} is outside the {count} vertices read so far"),
                        ));
                    }
                    corners.push(resolved as u32);
                }
                if corners.len() < 3 {
                    return Err(err(ObjErrorKind::TooFewCorners, line_no, format!("a face needs three corners, found {}", corners.len())));
                }
                for k in 1..corners.len() - 1 {
                    triangles.push([corners[0], corners[k], corners[k + 1]]);
                }
            }
            _ => {}
        }
    }
    if triangles.is_empty() {
        return Err(err(ObjErrorKind::NoFaces, 0, "the file has no faces".to_owned()));
    }
    Ok(ObjMesh { points, triangles, header })
}

/// Read and parse an OBJ file. Invalid UTF-8 is replaced rather than refused (headers in the wild are not always UTF-8).
///
/// # Errors
/// The file cannot be read, or `parse_obj` refuses it; the message names the path.
pub fn read_obj(path: &std::path::Path) -> Result<ObjMesh, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_obj(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{parse_obj, ObjErrorKind};

    const QUAD: &str = "# Licence : CC BY-SA\n# Concept ID : FMA7148\n#\n\
                        v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 1\ng part\nusemtl skin\n\
                        f 1//1 2//1 3//1 4//1\n# a later comment is not header\n";

    #[test]
    fn reads_vertices_fans_polygons_and_keeps_the_header() {
        let m = parse_obj(QUAD).unwrap();
        assert_eq!(m.points.len(), 4);
        assert_eq!(m.points[2], [1.0, 1.0, 0.0]);
        assert_eq!(m.triangles, vec![[0, 1, 2], [0, 2, 3]]);
        assert_eq!(m.header, vec!["Licence : CC BY-SA", "Concept ID : FMA7148"]);
        assert_eq!(m.header_value("Concept ID"), Some("FMA7148"));
        assert_eq!(m.header_value("Missing"), None);
    }

    #[test]
    fn accepts_every_corner_form_and_relative_indices() {
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nf 1/1 2/2 3/3\nf 1/1/1 2/2/2 3/3/3\nf -3 -2 -1\n";
        let m = parse_obj(text).unwrap();
        assert_eq!(m.triangles, vec![[0, 1, 2]; 4]);
    }

    #[test]
    fn errors_name_the_line_and_the_problem() {
        let kind_line = |text: &str| parse_obj(text).map(|_| ()).unwrap_err();
        let e = kind_line("v 0 0 0\nv 1 0\n");
        assert_eq!((e.kind, e.line), (ObjErrorKind::BadVertex, 2));
        let e = kind_line("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 x\n");
        assert_eq!((e.kind, e.line), (ObjErrorKind::BadIndex, 4));
        let e = kind_line("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 4\n");
        assert!(e.to_string().starts_with("OBJ line 4:"), "{e}");
        assert_eq!((e.kind, e.line), (ObjErrorKind::IndexOutOfRange, 4));
        let e = kind_line("v 0 0 0\nv 1 0 0\nf 1 2\n");
        assert_eq!((e.kind, e.line), (ObjErrorKind::TooFewCorners, 3));
        let e = kind_line("v 0 0 0\nv nan 0 0\n");
        assert_eq!(e.kind, ObjErrorKind::BadVertex);
        let e = kind_line("# only a comment\nv 0 0 0\n");
        assert_eq!((e.kind, e.line), (ObjErrorKind::NoFaces, 0));
        assert_eq!(kind_line("v 0 0 0\nf 0 1 1\n").kind, ObjErrorKind::BadIndex);
    }

    /// The real stomach element, when the local dataset is present (`datasets/` is gitignored, so this skips on a
    /// fresh checkout).
    #[test]
    fn reads_the_bodyparts3d_stomach_when_present() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../datasets/bodyparts3d/gut-obj/FJ2564.obj");
        if !path.exists() {
            eprintln!("skipped: {} not present", path.display());
            return;
        }
        let m = super::read_obj(&path).unwrap();
        assert_eq!((m.points.len(), m.triangles.len()), (914, 1810));
        assert_eq!(m.header_value("Concept ID"), Some("FMA7148"));
        assert_eq!(m.header_value("File ID"), Some("FJ2564"));
    }
}
