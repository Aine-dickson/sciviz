# SVF and Prismal together: a design note, with one worked case

Written 2026-12-02. Status: **design note for the user's decision. SVF side (C10, section 7) and Prismal side (section 8) of the first case built; the Rux element and the browser proof are not.** It follows
`docs/svf-prismal-boundary.md` (which tool carries what) and answers the question that note left open: how the two tools
work in one lesson. Facts about Prismal were read from its repo (`C:\Users\USER\Prismal`, `docs/spec/05-host-interface.md`,
`docs/field-reports/mava-studio-2.md`) on this date. Prismal is not edited from here.

## 1. Position

- **Mava is the integration point. SVF and Prismal share no code and neither depends on the other.** Both are built to be
  embedded and both leave the clock to the host.
- A lesson step that needs both has a Prismal half (the learner changes an input and reads a graph) and an SVF half (the
  structure, shown at the state the model says). Mava puts the two side by side and gives both the same instant.
- What crosses between them is small: **time** (one clock), **named numbers** (Prismal to SVF), and later **named events**
  (either way). Nothing else.

## 2. The worked case: heart rate against exercise

This is the boundary table's own split case: "Heart rate against exercise" is Prismal (a variable and a graph), and the heart
structure and circulation are SVF (`fixtures/items/breathing-circulation.item.ron`, merged in C7).

**The lesson step.** The learner moves an exercise-intensity slider (rest, walk, jog, sprint). A Prismal graph plots heart
rate against time: it climbs towards a level that depends on the intensity, then falls back after rest. Beside it, the SVF
heart and the two blood loops run at that same rate: slow at rest, fast at a sprint. The learner connects the number on the
graph to the thing it describes, which neither tool does alone.

**Who owns what**

| Owner | What |
|---|---|
| Prismal | the model: intensity (input), heart rate (state that approaches a target), the slider and the graph |
| SVF | the heart and loops as a repeating cycle, drawn at the instant it is given |
| Mava | the layout, the single clock, and the one line of glue that turns heart rate into an SVF instant |

### 2.1 The key idea: SVF is told a phase, not a rate

SVF draws a frame as a pure function of the item and a time (`docs/embedding.md`, point 5). Keep that. Do not teach SVF about
"rate". Instead:

1. The Prismal model carries a **state `beats`**, with `der(beats) = heart_rate`, in beats. It counts beats since the start.
2. The SVF item is authored as **one cardiac cycle that repeats**, with a stated period `T_ref` (3 s as built).
3. Mava reads `beats` from the Prismal instance at the lesson instant and gives SVF the scene time `t_scene = beats * T_ref`.

Then every beat the model counts plays one cycle, so 60 beats a minute shows one beat a second and 150 shows 2.5 a second
(in real time; Mava may also scale the clock to slow the picture down), with no new SVF API beyond the wrap below. Because `beats` is a model state and both tools are deterministic, **scrubbing and replay stay correct**: seek to
instant `t`, read `beats`, draw. A rate fed to SVF and integrated by the host would drift on a seek; a phase cannot.

This reuses what exists: the host-owned clock (`scene.set_time(t)`), the Prismal `seek` (HI-4.2), and the fact that a `Flow`
wraps after one lap, so a loop repeats seamlessly (`docs/animation-design.md`, section on flows).

### 2.2 What SVF has to build

1. **A cyclic item.** The circulation kit's blood loops flow, but **the heart does not beat today**: the chambers do not move.
   Add a heartbeat to `kits::circulation`: a verb such as `Beat(period_s)` that squeezes the atria then the ventricles in
   order (a `Grow` pulse on the chamber parts, using the group transforms from C2) and keeps the blood flow in step with it.
   It must be **seamless at the period**: pose at `t` equals pose at `t + T_ref`. A test checks that, over every part and
   particle, which is how a cycle is proven to be a cycle.
2. **A way to say "this item is a loop".** Built as `repeats: true` on the item (a flag, not a period: the period is the
   timeline's duration, so the author cannot state one that disagrees). The host gives the player any time and it wraps.
3. **Breathing the same way** is the second phase channel (breathing also quickens with exercise). Do not do it in the first
   case; one phase is enough to prove the pattern. The item already has `Breathe(In/Out)`.

Not needed for this case: named inputs, events out of SVF, or any change to the renderer or the player.

### 2.3 What Prismal has to give (requests, not changes made)

1. **MS-001, a typed value at an instant.** Mava must read `beats` and `heart_rate` as numbers with units. Today
   `observations` returns text lines. This is the one blocker, and it is already filed by Mava's own field report as open.
   Parsing text would lose precision, and the phase must be exact.
2. MS-002 (events) and MS-003 (datasets) are **not needed** for this case. Say so when asking, so the request stays narrow.
3. A model of heart rate that is physiologically sound is Prismal's author's work. The shape (a rise towards a target set by
   intensity, a slower recovery, a resting and a maximum rate) is textbook. The numbers need a cited source before the lesson
   is used; SVF does not hold them.

### 2.4 What Mava (Rux) has to build

- A Rux element that hosts an SVF player (`docs/embedding.md`, "Not built yet"). This is the same prerequisite as any SVF
  item in Mava, so it is not extra cost of integration. **Without it, this case can only be shown in a browser demo.**
- The glue: each frame, `seek` the Prismal instance to the lesson instant, read `beats`, set the SVF scene time.
- A layout with the two views side by side, and one play/pause/scrub control that drives both.

## 3. Honest limits of this approach

- **Scientific honesty.** Playing the cycle faster makes every phase shorter in proportion. In a real heart, rest and
  exercise change the cycle unequally: the filling phase (diastole) shortens far more than the squeeze (systole), and each
  beat also pumps more or less blood. The first case shows **rate only**, and the item must say so in its header and in a
  caption ("the beat is drawn at one speed up or down; the real filling time shrinks more than the squeeze"). Stroke volume
  (cardiac output = rate x stroke volume) is the natural second case, and it needs a second number into SVF (section 4).
- **A visible ceiling.** At 150 beats a minute the cycle repeats 2.5 times a second. A slowed `T_ref` keeps this readable, but
  the author must watch the fast end for flicker, and may cap the drawn rate and say so.
- **SVF would be slaved to Prismal in this lesson.** That is right here (the model is the truth, the picture shows it). The
  reverse case (SVF's scene driving a graph) is not proposed; it breaks the boundary rule.

## 4. How this grows, and what is deliberately left for later

| Step | Adds | When |
|---|---|---|
| 1. This case | phase as time; cyclic item; MS-001 | first |
| 2. A second quantity (stroke volume, beat size) | **named scalar inputs** to an item: a kit declares a few inputs with ranges; the compile or the pose takes their values; still a pure function of time and inputs | when a case needs it |
| 3. Events out (a beat marker, a valve opening) | SVF emits named instants a host can sync a graph mark to; matches MS-002 on Prismal's side | when a case needs it |
| 4. Datasets in | Prismal MS-003, for learner-collected data | not for SVF |

Rule for each step: **build it only when a lesson demands it**, as the SVF direction already says.

## 5. Open questions (for the user)

1. ~~How an item says it repeats.~~ Decided and built (2026-12-02): `repeats: true`, period = duration (section 7).
2. **Who writes the Prismal model.** The Prismal authoring guide is for programming-literate educators. This is a C6-style
   measurement: someone other than Claude writes the heart-rate model and notes the cost.
3. **Where to test before Mava's element exists.** The web demo can host both: Prismal's WASM player and SVF's WebGPU player
   in one page, with the glue in JavaScript. That tests the contract without waiting for Rux, but it is a test harness, not
   the product. Recommended as the first proof; the user decides whether to spend on it.

## 6. Acceptance checks (when built)

1. The cycle test: for every part and every particle, pose at `t` equals pose at `t + T_ref`, to a stated tolerance.
2. A chosen set of `beats` values, including a decrease (scrubbing back), gives scene times with no discontinuity in the
   drawn picture except where `beats` itself jumps.
3. At rest (60 a minute) the cycle plays at its authored speed; at 150 it plays 2.5 times faster, measured from two
   screenshots at known instants.
4. The item header and the in-picture caption state the rate-only simplification.
5. Prismal side: `beats` and `heart_rate` read as typed values, with a case in Prismal's own `run` blocks checking the rest,
   the steady-state and the recovery against the source numbers.

## 7. Built: the SVF side of the first case (C10, 2026-12-02, branch `c10-heartbeat-cycle`)

- `Timeline::repeats()` and `wrap_cycle_time(t)` (`structure_animation.rs`); item field `repeats`; `StructureScene::repeats()`
  and `set_cycle_time(t)` (`svf-player`). The Explorer and the web demo loop a repeating timeline instead of stopping.
- The circulation kit's `Heartbeat` verb (3 s cycle) and `fixtures/items/heartbeat.item.ron`. The ribs and lungs fade to
  6 % opacity in a story with a heartbeat, so that the heart can be seen.
- `crates/svf-core/tests/heartbeat_item.rs` (6 tests): the end of the cycle equals its start (broken on purpose: it fails);
  the atria squeeze before the ventricles and the two sides together; blood is in the squeezing chamber, blue on the right and
  red on the left; the wrapped time stays inside the cycle; a non-repeating item clamps. Plus `svf-player` test `a_repeating_timeline_wraps_any_host_time_and_a_plain_one_clamps` (the player call, on the real item). Workspace: 780 passed, 0 failed.
- Stills at 0.01, 0.35, 1.0 and 1.6 s: `docs/evidence/c10-heartbeat/`. Looked at by Claude: the heart is visible with
  blood in the right chambers, but the chambers are see-through and the squeeze (0.90 and 0.86 of size) is hard to judge
  from stills. **Not judged live by the user.** A moving look is the first thing to do.
- Not built: the glue, the Rux element, the browser proof.

## 8. Built: the Prismal side of the first case (2026-12-02, Prismal branch `host-typed-observations`, commit a97df9b, not pushed)

Done in the Prismal repo with the owner's go-ahead for SVF-related changes, under Prismal's own rules (register entry D-108,
no AI attribution, plain punctuation).

- **MS-001 closed.** A new host operation `observation_data` answers each observation as a typed value (`kind: value`, the IR
  `type`, the number in coherent SI units), a series of `[instant, value]` pairs, or event records. `observations` (text) is
  unchanged.
- **A bug found on the way, and fixed.** The spec says `live` is "the current value at the displayed instant"; the code read it
  at the *end of the run*. A host that seeks (any host) would have read the wrong instant. In an interactive session `live` is
  now the value at the instant shown. A test fails without the fix (620 beats read at 100 s instead of 187.7).
- **The heart-rate model** is `examples/heart-rate.md` in Prismal: effort slider, a rate closing on a target (faster up than
  down), `der(beats) = rate`, and three run cases checked against closed forms (rest, jogging, recovery). Rest 70 and top 190 a
  minute and the time constants (30 s up, 60 s down) are **chosen to show the shape, with a source owed**.
- **The glue is now three calls a frame**: `seek` the Prismal instance, `observation_data`, then `set_cycle_time(beats * 3.0)`
  on the SVF player. Prismal runs 391 tests with 0 failures.
- Still not built: the Rux element, the browser proof (both players in one page), and any user viewing.

