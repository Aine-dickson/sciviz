# SVF, for the session building Mava

Written 2026-12-02 for a Claude session working in the Mava repo. It tells you what SVF is, what exists today, what is
settled, and what is open. It is not a spec for integration: that is deliberately undecided (section 6).

## 1. What SVF is, and why it exists

SVF (Scientific Visualization Framework) is a Rust workspace at `C:\Users\USER\sci_viz` (GitHub: Aine-dickson/sciviz). It is
the **visualisation layer for Mava lessons, built standalone**. Its job is to make a concept *understood by a learner* by
showing **what something is and how its parts relate**, accurately: an organ with its real shape, a molecule at its real
bond lengths, a circuit that only lights when the loop is closed.

It is not a general scientific-visualisation product, a game engine or a CAD tool. Capabilities are added because a course
needs them (the user's direction: "we shall be improving SVF as courses demand").

## 2. Where it stops: SVF versus Prismal

Prismal is a separate modelling language for things driven by **equations and learner-changed inputs**, shown as graphs,
counts and simple moving figures. SVF carries things that are **one correct account of a spatial structure or a fixed
process**. Three questions decide a lesson step:

1. Does the author describe a thing or sequence (SVF), or state rules and variables (Prismal)?
2. Does the learner watch and inspect (SVF), or change inputs and compare outcomes (Prismal)?
3. Is the output a scene (SVF), or a graph or number (Prismal)?

Examples: heart structure, water moving up a stem, H and O making water, the water-molecule zoom: SVF. Heart rate against
exercise, reaction rate with few or many molecules: Prismal. Full note: `docs/svf-prismal-boundary.md`.

## 3. What exists today

**Pipeline.** Authors write an **item document** (RON, `fixtures/items/*.item.ron`): an id, title, subject, the one idea,
the reference it follows, a few **objects**, and a **story** of beats (a caption, things to point at or label, and kit verbs).
A **kit** owns a domain's geometry and rules and compiles the item to an engine structure with a timeline. The author never
writes the consequences by hand (a lamp lights because the kit knows the loop is closed). Spec: `docs/item-document.md`.
Author-facing page: `docs/authoring-guide.md`. Rules every item follows: `docs/authoring-convention.md`.

**Kits and items built (all in `fixtures/items/`):**

| Kit | Items | Shows |
|---|---|---|
| circuit | `simple-circuit` | a cell, switch and lamp; current only round a closed loop |
| chemistry | `water-reaction`, `salt-dissolving` | atoms rearranged in a balanced reaction; a salt crystal dissolving |
| biology (tract) | `digestive` | real gut shapes (one adult male); food passes organ to adjacent organ |
| biology (circulation) | `breathing-circulation` | airway, heart, vessels, ribs, diaphragm, fitted lungs; blood and air; a breath |
| matter | `water-molecules` | a glass of water; zoom into a marked box; 112 moving H2O molecules (magnified inset) |

**Engine capabilities:** parts with names, parents and descriptions; sections, peeling, picking, views; timelines
(`Move`, `Grow`, `Turn` with hinges, `Fade`, `Colour`, `Show`/`Hide`, `Highlight`, `Camera` with a target, `Narrate`);
particles (`Flow` along paths, `Spread` diffusion, tumbling molecules); labels with leaders, a colour key, in-picture
captions; opacity. Everything is deterministic: the same item gives the same picture on every run.

**The host.** The Explorer (`apps/explorer`, a winit window with wgpu rendering) plays an item:

```
target\release\svf-explorer.exe --structure fixtures\items\water-molecules.item.ron --timeline story
```

Space plays or pauses, arrows step beats, `,` and `.` scrub, Home restarts, the mouse orbits and zooms. Headless stills:
add `--at <seconds> --screenshot out.png`. Build with `cargo build --release -p svf-explorer` (Rust, Windows first; a running
Explorer locks the exe). Tests: `cargo test --release --workspace` (756 pass at the last run).

## 4. Principles you should hold the same line on

- **Scientific honesty.** A picture must not mislead. Each item states its simplifications in its file header and each part
  carries a fidelity (form, behaviour, appearance, each F0 to F3, with the source). A magnified inset says it is one.
- **Never claim "done" without evidence.** SVF keeps "implemented" separate from "the user has seen it live".
- **Sources and licences are audited** before use; share-alike output is accepted.
- **Captions never name colours:** the in-picture key does.
- The learner path is demonstration, then guided exploration, then independent investigation
  (`docs/EDUCATIONAL-DIRECTION.md`). Not every item needs every step.

## 5. Honest limits you will meet

- SVF runs on the desktop and, as a proof, in a **browser** (WebGPU, 59 frames a second); its renderer can draw with no window
  into a texture on a **host's own wgpu device** (SVF is on wgpu 29, Rux's version). Android is **compile-checked only**.
  Built for a host: pointer input (mouse and touch) in the host-neutral player, and a one-file item bundle. Still missing: WebGL2 (planned, not scheduled; WebGPU only for now), a test on a real Android device, and the Rux element itself.
  Read `docs/embedding.md` for the contract and the measured results.
- Items are authored by editing text files and compiling; there is no editor.
- One kit per item (circuit, chemistry, biology, circulation or matter cannot be mixed in one item).
- Particles cannot fade or be labelled individually.
- No lesson has been written from the authoring guide by anyone but Claude yet. The user's measurement of that (**C6**: write
  one item unaided and note the cost) is still owed, and Mava is the natural place to do it.
- The proof-of-concept items have not all been judged live; citations are still to be confirmed by the user.
- The PR with the water-molecules item (#89) may not be merged yet: check `git log main` before relying on it.

## 6. What is open, and needs a decision before code

**How does Mava show SVF output?** Mava is built in Ruxlang (the user's own UI language, in `Mobile/UI research`), which renders with wgpu 29 on desktop, Android and web, so the leading answer is a Rux element that hosts an SVF player and composes its texture (`docs/embedding.md`). Other candidates were: launch the Explorer on an item file; embed a render surface; export video or
image sequences; or a web build. This decides what SVF must expose (a library API, headless rendering, file formats). It was
deliberately deferred until both sides are settled; the user is now starting from Mava's fundamentals, so settle it together
with Mava's own needs. Do it as a design note first, not by adding code on either side.

## 7. Working with the SVF repo from the Mava session

Suggested, not binding (the user decides):

- Treat SVF as a separate project. Do not edit it from the Mava session; write down what a lesson needed that SVF lacked
  (a `docs/course-demands.md` in SVF, or in Mava, listing the lesson, the gap and the date), and have the SVF session build it.
- SVF's own rules: no `cargo fmt` or formatting-only commits; branches and PRs, never merged without the user's explicit OK;
  never force-push; `datasets/` is local-only and never committed.
- Read first, in order: `HANDOFF.md` (short, current), `docs/authoring-guide.md`, `docs/item-document.md`,
  `docs/item-output-bar.md` (what each item has and has not reached), `docs/svf-prismal-boundary.md`.
