# The orchestral bank

An orchestral voice, concert hall, and expressive pattern extensions built alongside the existing banks without altering any legacy song or workflow.

## `ens` voice and `body` resonances

`voice = "ens"` runs 1 to 12 independent players reading the band-limited harmonic tables (`harmonics`, `partials`, `rolloff`, `odd`, `detune`, `spread`, `vibrato`, `breath`):

- `ens = { players, stagger_ms, drift, vary, tilt, bright, attack = [scoop_st, ms, chiff, blat_oct], air_hz }`
  - Each player draws a seeded onset stagger (`0..stagger_ms`), individual rise time, slow dual-sine pitch drift (`drift` cents), independent vibrato rate/depth/delay (`vary`), and shuffled stereo placement across `spread`.
  - When `tilt > 0`, a stereo low-pass tracks `hz * tilt * 2^(bright * log2(level) + blat)` so louder dynamics open harmonically and quiet passages soften.
- Any voice can add `body = [[Hz, q, gain], ...]` (up to 8 fixed bands) and `body_mix` (0..1) for stereo-preserving instrument body or vowel resonances, plus `dynamics` (octaves of filter/FM brightness per doubling of expression).
- `bell` voices accept `drop` and `drop_ms` for membrane pitch drop (timpani).

## Effect column extensions

| Effect | Meaning |
|---|---|
| `5:e3` | Dynamic mark `0` niente, `1` ppp, `2` pp, `3` p, `4` mp, `5` mf (neutral), `6` f, `7` ff, `8` fff |
| `-:e7` | Hold-row dynamic target: ramps smoothly as a hairpin from the previous mark, arriving at `ff` here |
| `6:l` `6:l4` | Slur: moves the track's sounding note to the new pitch with no new attack (`l0` instant, `lN` tenths of a step) |
| `5:g3` | Per-note gate in tenths of a step (`1`..`10`), overriding track `gate` |

Combine with `:rN` for crescendo rolls (`1:r6:e2 - - -:e7`). Tracks can set `mono = true` to smoothly choke overlapping notes, and songs can set `polyphony = 16..=128` for quietest-first voice stealing.

## Harmony, sections, and rubato

- Chord suffixes: `o` (diminished), `+` (augmented), `7b` / `7#` (forced minor/major 7th), `9` (add9), `^3` / `^5` / `^7` (inversions).
- Per-section overrides: `key`, `mode`, `bar`, `step_ticks`, and `tempo` (a rubato lane like `chords`: `92` linear ramp anchor %, `-` carry through, `60!` jump).

## Concert hall (`[stage]`) and stage seating

Adding `[stage]` (`reverb_s`, `size`, `predelay_ms`, `early`, `wet`, `damp_hz`, `width`) routes the song through the stereo early-reflection + 8-line FDN concert hall. Tracks can set `depth` (`0` front .. `1` back wall, attenuating dry level and rolling off air highs while keeping hall send full) or a named `seat` (`vln1`, `vln2`, `vla`, `vc`, `cb`, `solo`, `fl`, `ob`, `cl`, `bn`, `harp`, `choir`, `hn`, `tpt`, `tbn`, `timp`, `perc`). On a seated track, leaving `pan` or `depth` at `0` defers to the seat's default; writing a non-zero value overrides it. Hairpins between two non-zero dynamic marks interpolate geometrically (equal dB per beat), falling back to linear for fades to/from niente (`e0`).

## The pieces

| Song | Role | Shape |
|---|---|---|
| `orch-01-the-long-road-home` | Journey overture (D major) | Dawn flute and harp, the Kindle motif on French horns, a spiccato ascent into an F major tutti banner, a 12/8 D harmonic minor northern march, and a plagal ritardando home. |
| `orch-02-the-windward-vale` | Zone exploration (A major, 3/4) | Misty harp and pianissimo strings with a distant horn call, the Vale theme (`3 2 1 2 \| 3 5 6`) on solo flute, a horn-and-oboe dialogue in D lydian, a borrowed bVI-bVII rise into a C major vista for violins in octaves, horns and choir, then a clarinet and flute ritardando that leaves the theme open on an add9 chord. |
| `orch-03-the-high-bastion` | Capital anthem (Bb major march) | A trumpet herald over tower bells and timpani, the Bastion march (`1 5, 1 3 \| 5 4 3`) on French horns over a galloping spiccato, a violin and choir procession with horn countermelody, a lyrical Eb major cloister for oboe, violins and chalumeau clarinet, a bVI-bVII-V7 lift, and a C major tutti finale with a plagal coda. |
| `orch-04-throne-of-the-drowned-king` | Ruins / raid encounter (C harmonic minor) | An omen of men's choir, trombones and a timpani roll; Phase One's Drowned King motif (`1 b2 1 5 \| 6 5 3 7,`) over a sixteenth-note spiccato with diminished and augmented chords; a 7/8 (4+4+6) phrygian chant; the Eye, a slow 3/4 calm of celesta, harp, low flute and heartbeat timpani; an enrage pivoting through A major; the final phase in D harmonic minor; and a Picardy D major fall. |
