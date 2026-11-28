# Dataset audit for breathing and circulation (C7, step 1)

Date: 2026-11-28. Status: **step 1 (audit) done; the step 2 design is next** (Opus). The candidate comes from
`docs/item-output-bar.md` ("Breathing and circulation", TRN: linked systems and flow). Decision D4 applies, as for C5: any source may
be used if its terms are honoured. The user has already accepted share-alike output (`docs/biology-dataset-audit.md` section 2).

Measurement scripts are throw-away and ran on the local copies under `datasets/` (gitignored). The numbers below are their output.

## 1. Candidates

| Source | What it holds for this item | Licence (as found) | Verdict |
|---|---|---|---|
| **BodyParts3D 4.0** (part-of tree, OBJ reduced by 99 %; already local) | Trachea, both main bronchi, the bronchial and vascular trees inside each lung, all 24 ribs, sternum, diaphragm, the heart by chamber **including the four chamber cavities**, pulmonary trunk and arteries, the four pulmonary veins, aorta (ascending, arch, descending, abdominal), both venae cavae, the iliac vessels | Same as C5: every OBJ header says CC BY-SA 2.1 Japan, the README says CC BY 4.0. Honour both (section 2 of the C5 audit). | **Chosen, as the backbone.** It is the same body and frame as the digestive item, and every join in both circulation loops is within 2.5 mm (section 3). |
| **HRA 3D Reference Organ: Lung, Male v1.4** (HuBMAP; Visible Human Male) `3d-vh-m-lung.glb`, 10.9 MB | 5 lobes as 23 bronchopulmonary segments plus hilum pieces, and the bronchi down to the segmental level with cartilage | **CC BY 4.0**, stated in the record (`lod.humanatlas.io/ref-organ/lung-male/v1.4`). Cite: Browne, K. and Schlehlein, H. (2024), "3D Reference Organ for Lung, Male v1.4", https://doi.org/10.48539/HBM532.KLZD.394 | **Chosen for the lung surfaces only**, which BodyParts3D lacks (section 4). It comes from a different body, so it has to be fitted. |
| Rodero heart, case 01 (already adapted, F3) | Detailed heart with valves and great-vessel stubs | As recorded in `docs/heart-structure.md` | **Not used here.** It is a different patient in a different frame, with no lungs or vessels beyond the stubs. It stays the heart item. |
| TotalSegmentator v2.0.1 (Zenodo) | One CT per patient, with lung lobes, heart (one label), aorta, pulmonary vein, venae cavae, trachea and ribs in one frame | CC BY 4.0 is reported by third parties; the record's Rights field is still not checked | **Not now.** It has no heart chambers in the main task, so blood cannot be traced through the heart. It needs the voxel pipeline and a download of 3.2 GB (102-subject subset) to 23.6 GB. Keep it for measured variation later. |
| HRA heart, Z-Anatomy | Heart (CC BY 4.0); whole-body atlas (CC BY-SA 4.0) | as found in C5 | Not needed. BodyParts3D covers the heart and vessels in the right frame. |

## 2. Licences for the output

- Geometry derived from BodyParts3D: as C5. Attribute "BodyParts3D, © The Database Center for Life Science licensed under CC
  Attribution 4.0 International", state the files' CC BY-SA 2.1 Japan terms, and release the derived geometry as CC BY-SA.
- Lung geometry derived from HRA: attribute with the citation above. CC BY 4.0 is compatible with releasing the combined
  `.svfmesh` under CC BY-SA.
- Both attributions go in the item's provenance and in the fidelity entry, as the digestive item does.

## 3. BodyParts3D measured (2026-11-28)

Open edges are counted after an exact weld, as the C5 correction requires. "Components" counts closed shells: one per element is normal.

| Structure (FMA) | Elements | Faces | Open edges | Size (mm) | Stated volume (cm³) |
|---|---|---|---|---|---|
| Trachea (FMA7394) | 1 | 4,996 | 0 | 26 × 33 × 110 | 25.6 |
| Right main bronchus (FMA7395) | 1 | 4,468 | 0 (6 shells) | 50 × 37 × 94 | 16.0 |
| Left main bronchus (FMA7396) | 1 | 4,136 | 0 (4 shells) | 72 × 32 × 76 | 14.8 |
| Diaphragm (FMA13295) | 1 | 68,522 | **4** (6 shells) | 243 × 179 × 207 | 320.5 |
| Rib cage (FMA7480) | 41 | 194,110 | 0 | 273 × 210 × 362 | 667.1 |
| Heart (FMA7088) | 83 | 102,802 | 0 | 116 × 106 × 105 | 450.7 |
| Cavity of right atrium (FMA11359) | 1 | 2,244 | 0 | 37 × 61 × 92 | 84.3 |
| Cavity of right ventricle (FMA9291) | 1 | 1,918 | 0 | 72 × 58 × 81 | 116.3 |
| Cavity of left atrium (FMA9465) | 1 | 1,064 | 0 | 69 × 56 × 62 | 51.4 |
| Cavity of left ventricle (FMA9466) | 1 | 1,722 | 0 | 64 × 72 × 67 | 97.0 |
| Pulmonary trunk (FMA8612) | 1 | 1,302 | 0 | 31 × 42 × 37 | 19.4 |
| Right / left pulmonary artery (FMA50872 / 50873) | 55 / 38 | 19,962 / 22,926 | 0 | 151 × 151 × 333 / 111 × 139 × 225 | 68.9 / 61.5 |
| Four pulmonary veins (FMA49911, 49913, 49914, 49916) | 15 to 27 each | 4,554 to 6,746 | 0 | – | 8.9 to 12.9 each |
| Ascending aorta, arch, descending, abdominal | 1, 1, 3, 1 | 396, 670, 9,122, 2,270 | 0 | – | 21.2, 35.9, 165.4, 38.9 |
| Superior / inferior vena cava (FMA4720 / 10951) | 1 / 2 | 598 / 3,080 | 0 | 23 × 24 × 35 / 25 × 25 × 240 | 12.3 / 65.0 |

**Joins** (closest vertex gap, mm) along both loops and the airway:

- Airway: trachea to each main bronchus 0.3 and 0.1; each bronchus to its lung's tree 0.1.
- Body loop into the heart: SVC and IVC to the right atrium cavity, 0.3 each.
- Through the heart: RA to RV cavity 0.5; LA to LV cavity 2.5 (the mitral opening).
- Lung loop: RV cavity to pulmonary trunk 1.6; trunk to the right and left arteries 0.5 and 0.2; arteries into the lungs
  0.0; the four pulmonary veins to the LA cavity 0.2 to 1.1.
- Out to the body: LV cavity to ascending aorta 0.4; then 0.5, 0.1 and 0.0 down the aorta; to the right common iliac
  artery 0.3. Iliac vein to IVC 0.4.
- The heart touches the right lung's tree (0.2) and the diaphragm (0.1).

**Findings.**

- Every structure is closed after a weld, except the diaphragm: 4 open edges, a small repair for `mesh_repair::close`.
- The four **chamber cavities are single closed shells** that meet their vessels within 2.5 mm, so blood can be traced
  through the heart from data. This is why BodyParts3D is the backbone and the Rodero heart is not used.
- The part-of concepts for branching vessels pull in whole subtrees. The "brachiocephalic artery" (93 elements) reaches
  802 mm, and each "common iliac artery" (18 elements) reaches 1,093 mm, down the leg. The design must pick trunk
  elements by name, not whole concepts.
- The pulmonary arteries and veins are **trees** of 15 to 55 elements, not single tubes.

## 4. The gap: BodyParts3D has no lung surface

- The concepts "right lung" (156 elements, 85.3 cm³) and "left lung" (124 elements, 84.6 cm³) hold only the segmental
  bronchial trees, arteries and veins inside the lung. A real lung is around 3,000 cm³.
- Every OBJ header in the part-of zip was scanned for lung, lobe or pleura surfaces: there are none.
- The is-a lists (`isa_parts_list_e.txt`, 2,906 concepts, fetched to `datasets/bodyparts3d/isa/`) have no lung entry either.

**HRA lung v1.4, measured:**

- Units are metres with Y up. There are 58 mesh primitives.
- Each lobe is closed or almost closed: right upper lobe 2,542 triangles with 0 open edges, left lower lobe 3,468 with 4.
- The lobes meet along the fissures, where 2,000 or more edges are shared by more than two triangles. That is expected at
  the fissures, and means **lobes, not whole lungs, are the bodies**.
- Each lung is 124 to 130 mm wide, 221 to 227 mm tall and 188 to 190 mm deep.

**Fit to BodyParts3D, first look:**

- BodyParts3D's segmental airway trees are 108 × 150 × 212 mm on the right and 100 × 158 × 228 mm on the left, from
  z = 1,125 to 1,353 mm. The rib cage tops out at 1,370 mm and the diaphragm dome at 1,193 mm.
- The heights agree within about 7 %. The lung surfaces are 15 to 25 % wider and deeper than the trees, as expected,
  since the trees stop short of the lung surface.
- So a similarity fit (place, turn and one scale), anchored on the bronchi that both sources have, is plausible.
- Its error has to be measured, not assumed: lung into rib, heart and diaphragm overlap, and tree tips left outside the
  lung surface. That measurement belongs to the design step.

## 5. What the biology kit lacks for this item

Today's model, from `svf_core::tract` and `docs/item-document.md` section 10:

- `TractFile` is **one linear path**. The last organ has no next.
- `Flow(along: [...])` checks that each organ is next to the one before. Side bodies are `branches` that the flow never
  enters.

Circulation needs three things the model does not express:

1. **A cycle.** The body loop and the lung loop both start and end at the heart, a figure of eight, so a path must be
   able to return to where it began.
2. **Forks and joins.** The pulmonary trunk splits to two lungs, and four veins join at the left atrium.
3. **Exchange where data cannot show it.** No dataset here draws capillaries. Blood leaves the arteries and enters the
   veins in the lungs and in the body through a step the data does not hold. An *exchange* rule makes that step explicit:
   it states it is not drawn from data, and is where blood changes from dark to bright (lungs) and back (body).

Breathing adds a fourth thing, which is behaviour, not data:

4. **Air moves in and then out** along the same airway. Ribs turn on the `Turn` hinge (C2), the diaphragm flattens, and
   the lungs grow.
   - These are hand-timed motions, scored F0 or F1, unless a stated model drives them.
   - The diaphragm is one mesh, so flattening a dome is a deformation that `Grow` cannot do. This is an open design point.

Whether these extend `Tract`/`Flow` or need a new `Circuit` object is the question this item exists to answer. The answer
belongs to the step 2 design.

## 6. Decisions (Claude leads; the user can overrule)

- **D1.** BodyParts3D is the backbone: airway, heart chambers and cavities, great vessels, ribs and diaphragm, in the
  digestive item's frame.
- **D2.** The lung surfaces come from HRA lung v1.4, one body per lobe, fitted into BodyParts3D by a similarity transform
  anchored on the bronchi. The fit's error is measured and recorded.
  - Fallback if the fit is poor: an envelope built around BodyParts3D's own intrapulmonary trees, scored lower for form.
  - The item states that the lungs come from a different body.
- **D3.** The Rodero heart is not used in this item.
- **D4.** Capillaries are not drawn. Exchange in the lungs and the body is an explicit, labelled kit step, never hidden.

## 7. Next (step 2, design: Opus)

`docs/circulation-adaptation.md`, written as `docs/digestive-adaptation.md` was. It covers:

- the element list (trunk elements only);
- the HRA fit and its measured error;
- the circuit model (section 5) and the item's beats;
- build steps with acceptance checks.

Its first measurement: fit the HRA bronchi to BodyParts3D's, then report the residual and the overlaps with ribs, heart and diaphragm.
