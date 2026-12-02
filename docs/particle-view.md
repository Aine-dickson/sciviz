# C8: a glass of water, and a zoom into its molecules

Status: built on branch `c8-water-particle-view` (2026-12-02). Not yet seen live by the user.

## What it shows

A glass of water that looks smooth. The camera flies into a small marked box in the water while the glass and water fade,
and the learner sees the water is made of H2O molecules that keep moving. `fixtures/items/water-molecules.item.ron`.

## The decision: a magnified inset, not a true zoom

Glass to molecule is a factor of about 10^9. One camera and one f32 scene cannot cross it, and the Explorer's zoom is limited
to 100 times the fitted distance. So, as a textbook does, a **zoom box** (2 mm across) stands for 1.5 nm of real water, and
everything in it is drawn about **1.3 million times** larger than real. The box's label and the file header say so. The
molecules have the true density (33.3 per nm3, so 112), O-H 0.96 angstrom and H-O-H 104.5 degrees.

## What was added

- **Camera target** (`ViewCamera.target`, `Camera(target: ...)`): the camera can look at a point, not only the fitted centre.
  A timeline that uses it must give the start camera a target and every `Camera` action one (checked). The Explorer moves the
  fitted camera to the target, then yaws, pitches and zooms about it (`camera_setup.rs`).
- **Geometric zoom**: a zoom factor now changes by the same ratio each second (a straight line from 1 to 45 would spend nearly
  all its approach at the start). Existing items only moved zoom between 1 and 1.8, so they change very little.
- **Molecule particles** (`Spread(molecule: Some((...)))`): each particle is three spheres (O at the position, two H) that
  tumble; the orientation is a pure function of seed, index and time.
- **Filled start and minimum gap** (`Spread(fill: true, min_gap: Some(...))`): molecules start on a shuffled, slightly jittered
  grid through a `Box`, and a step that would bring two centres closer than the gap is tried the other way, then skipped.
- **The matter kit** (`kits::matter`): `Glass(id)`, verbs `ZoomIn`/`ZoomOut`. The rule: the molecules are shown, and moving,
  exactly while the camera is in (or flying to or from) the box; the author has no verb for either.

## Limits (stated, not hidden)

- The box is a marker. The motion is a seeded random walk, not a simulation; real molecules move far faster and form hydrogen
  bonds, which are not drawn. The nearest-centre gap is 2.4 angstrom (real nearest O-O is about 2.8), a compromise with the
  grid start.
- Atoms are drawn at 0.6 of their van der Waals radius so the three spheres show.
- Individual molecules cannot be labelled (particles are not parts); the colour key names the atoms.
- Particles do not fade: the molecules appear at 55 % of the zoom and go at 45 % of the zoom out.
- One glass per item. Ice and steam (the three states) are not built; the design leaves room for them.

## Results (2026-12-02)

- Tests (release): whole workspace 756 passed, 0 failed (26 suites); new: camera target 3, particles 5, a `Spread` action 1,
  `tests/matter_item.rs` 7. Rules checked by breaking them: the gap rule (2 particle tests and the item test fail) and the
  appearance time (the shown-only-while-in test fails).
- Replay of the walk: 12 ms for 112 molecules and 20 s. Playback: 346 frames a second (`SVF_BENCH=play:20`).
- Stills: `docs/evidence/c8-water-glass/at-{1,10,15,20,26,40,55}.png`; looked at 1, 15, 26 and 55. The zoom factor 45 frames
  the box well from the fitted camera.
- Open for the user's hand test: the pace of the 8 s zoom, whether the molecules read clearly (112 spheres in a cube hide each
  other), the caption wording.
