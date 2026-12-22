# The orchestral bank

An orchestral voice, concert hall, and expressive pattern extensions built alongside the existing banks without altering any legacy song or workflow. The bank holds instruments only: `data/orch2` plays them where a recording is missing, and any song can use them.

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
