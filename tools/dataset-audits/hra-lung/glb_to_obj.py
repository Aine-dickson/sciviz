"""Convert a GLB 2.0 file to one Wavefront OBJ per mesh primitive, for `svf_core::obj_import`.

Standard library only; it does not use SVF. Each OBJ holds the primitive's triangles with the node transforms applied,
in millimetres (GLB is metres), and a header in the `# Key : value` form that `ObjMesh::header_value` reads:
`Source`, `Node path`, `English name` (the node's own name) and `Licence`.

Usage:  python -I glb_to_obj.py <file.glb> <out dir> [--licence TEXT] [--source TEXT]

The output directory must be new or empty. It also gets `index.tsv` (file, triangles, node path), which is the list the
adaptation tool reads. Written for the HRA 3D Reference Organ for Lung, Male v1.4 (`docs/circulation-adaptation.md`, B1).
"""
import json, os, re, struct, sys

def read_glb(path):
    data = open(path, "rb").read()
    magic, version, length = struct.unpack_from("<III", data, 0)
    if magic != 0x46546C67 or version != 2:
        sys.exit(f"{path}: not a GLB 2.0 file")
    off, doc, binary = 12, None, None
    while off < length:
        size, kind = struct.unpack_from("<II", data, off)
        chunk = data[off + 8: off + 8 + size]
        if kind == 0x4E4F534A:
            doc = json.loads(chunk)
        elif kind == 0x004E4942 and binary is None:
            binary = chunk
        off += 8 + size
    if doc is None or binary is None:
        sys.exit(f"{path}: needs a JSON chunk and a BIN chunk")
    return doc, binary

def accessor(doc, binary, index):
    a = doc["accessors"][index]
    if a.get("sparse"):
        sys.exit(f"accessor {index}: sparse accessors are not supported")
    view = doc["bufferViews"][a["bufferView"]]
    fmt, size = {5126: ("f", 4), 5125: ("I", 4), 5123: ("H", 2), 5121: ("B", 1)}[a["componentType"]]
    n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
    stride = view.get("byteStride", size * n)
    base = view.get("byteOffset", 0) + a.get("byteOffset", 0)
    return [struct.unpack_from("<" + fmt * n, binary, base + k * stride) for k in range(a["count"])]

def local_matrix(node):
    if "matrix" in node:
        m = node["matrix"]
        return [[m[c * 4 + r] for c in range(4)] for r in range(4)]
    tx, ty, tz = node.get("translation", [0, 0, 0])
    sx, sy, sz = node.get("scale", [1, 1, 1])
    x, y, z, w = node.get("rotation", [0, 0, 0, 1])
    r = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    return [[r[i][0] * sx, r[i][1] * sy, r[i][2] * sz, t] for i, t in enumerate((tx, ty, tz))] + [[0, 0, 0, 1]]

def mul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]

def primitives(doc, binary):
    """Yield (node path, world positions in metres, triangle index triples) for every triangle primitive."""
    ident = [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1]]
    def walk(index, parent, path):
        node = doc["nodes"][index]
        world = mul(parent, local_matrix(node))
        here = path + "/" + node.get("name", f"node{index}")
        if "mesh" in node:
            for prim in doc["meshes"][node["mesh"]]["primitives"]:
                if prim.get("mode", 4) != 4:
                    sys.exit(f"{here}: only triangle primitives are supported")
                pos = accessor(doc, binary, prim["attributes"]["POSITION"])
                idx = [i[0] for i in accessor(doc, binary, prim["indices"])] if "indices" in prim else list(range(len(pos)))
                pts = [tuple(sum(world[r][c] * p[c] for c in range(3)) + world[r][3] for r in range(3)) for p in pos]
                yield here, pts, [tuple(idx[k:k + 3]) for k in range(0, len(idx) - 2, 3)]
        for child in node.get("children", []):
            yield from walk(child, world, here)
    scene = doc["scenes"][doc.get("scene", 0)]
    for root in scene["nodes"]:
        yield from walk(root, ident, "")

def main():
    args = sys.argv[1:]
    options = {"--licence": "", "--source": ""}
    for flag in options:
        if flag in args:
            i = args.index(flag)
            options[flag] = args[i + 1]
            args = args[:i] + args[i + 2:]
    if len(args) != 2:
        sys.exit(__doc__)
    glb, out = args
    if os.path.isdir(out) and os.listdir(out):
        sys.exit(f"{out} is not empty")
    os.makedirs(out, exist_ok=True)
    doc, binary = read_glb(glb)
    rows = []
    for number, (path, pts, tris) in enumerate(primitives(doc, binary)):
        leaf = path.rsplit("/", 1)[-1]
        name = f"{number:03d}-" + re.sub(r"[^A-Za-z0-9_.-]", "_", leaf)[:80] + ".obj"
        with open(os.path.join(out, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(f"# Source : {options['--source'] or os.path.basename(glb)}\n")
            f.write(f"# Licence : {options['--licence']}\n")
            f.write(f"# Node path : {path}\n")
            f.write(f"# English name : {leaf}\n")
            f.write("# Units : mm (the GLB's metres times 1000, node transforms applied)\n")
            for x, y, z in pts:
                f.write(f"v {x * 1000:.4f} {y * 1000:.4f} {z * 1000:.4f}\n")
            for a, b, c in tris:
                f.write(f"f {a + 1} {b + 1} {c + 1}\n")
        rows.append((name, len(tris), path))
    with open(os.path.join(out, "index.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("file\ttriangles\tnode path\n")
        for row in rows:
            f.write("\t".join(map(str, row)) + "\n")
    print(f"{len(rows)} meshes, {sum(r[1] for r in rows)} triangles written to {out}")

main()
