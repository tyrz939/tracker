# RT Composer Core Rules

Read this before writing any score. It covers **RT-specific traps** and **anti-median discipline**—not textbook theory.

## 1. RT Format & Engine Traps (Things You Will Get Wrong Without Checking)

1. **Section keys wrap within ±6 semitones of the song's tonic.**
   In a `key = "D"` song, a section with `key = "B"` resolves *below* D (not up a major sixth). Verify absolute pitches with `tracker score SONG SEC` rather than doing mental octave math!
2. **Dynamics (`:eN`) and articulations (`:@art`) persist on Orchestra v2 tracks.**
   Any song using `voice = "sample"`, `[hall]`, or `[perform]` carries the last `:eN` and `:@art` across unmarked notes until the next mark or next section. Always reset or taper explicitly (`-:e3`) so a track never stays stuck at `e7` or `@spic`.
3. **Ringing instruments ring until damped by `.` (a hand damp of 0.5-1.5 s, by instrument).**
   `o2_harp`, `o2_timpani`, `o2_gran_cassa`, `o2_cymbals`, `o2_bells`, and `o2_glock` ignore note gates. Put `.` where harmonies change or rolls end, or old roots bleed across bar lines.
4. **Chord label compatibility (`old_chords_parse_as_they_did`).**
   Sections that do *not* declare their own `key` or `mode` are checked by the legacy chord parser; avoid `o` and `+` suffixes there (use display labels like `77` or `5` when `chords` is display-only, or set `key`/`mode` on the section).
5. **Parts vs. `kind = "chord"`.**
   Automatic chord voicing (`kind = "chord"`) places notes in one tight octave window—fine for harp, pads, or distant choir, **never** for orchestral string or brass sections. Write individual `kind = "melody"` tracks (with divisi `1+3`) so inner voices move independently.
6. **Sparse sample gaps matter more than min/max range.**
   Always run `tracker lint SONG` and check `compose/cards/o2.md`. Example: `o2_horns`/`o2_horn_solo` have no recorded roots between MIDI 60 and 74 (keys 63–71 shift up to 7 semitones!). Keep heroic horn melodies in MIDI 46–62 or transfer high phrases to clarinet/violas/trumpets.
7. **Draft safely with `--file`.**
   Use `tracker review --file drafts/my-piece.toml` while iterating so work-in-progress files never touch `src/engine.rs` or break global `tracker check`. Note that `--live` reloads `sketch`, `orch`, and `orch2` from disk, while `data/music` stays embedded.

8. **Let the engine perform the line.** `[perform] phrase = 0.8` swells and settles each phrase, shapes held notes and leans on strong beats. A beat of rest ends a phrase, so *where you rest is where the line breathes*. A shorter rest is a breath, and a held note settles a little before it. A 4-bar grid takes over when a part never rests. Your own hairpins on a note replace its swell. Mark big dynamic moves with `:eN` and leave the small ones to `phrase`.
9. **Vibrato is recorded, not synthesized.** With `[perform] vibrato = true`, `@sus`/`@leg` notes of 0.45 s and longer on flute, oboe, bassoon, trumpets and trombones use vibrato takes. `@nv` keeps notes straight (cold, distant, or chorale chords) and `@vib` forces vibrato. Like every articulation they stay on until the next mark, so return with `@sus`. Clarinet and horn stay straight, as players do.
10. **Held notes end as the player ended them.** A note lets go into its own recorded ending (0.2-1.8 s; the choirs have none and die away over 0.7 s), so do not write a rest just to fake a release. Give a phrase end a full beat of rest and a taper (`-:e3`). `review` and `qa --sections` list `Endings` where the whole mix falls 8 dB or more in 0.2 s: keep one part (a pedal, harp or inner string) sounding through, or stagger the cut-offs, unless the stop is the point. Two habits sound chopped: a swell that peaks right at a rest (write `4:e6 - - -:e7 - - - -:e5 .`, unless it lands on the next downbeat), and a fade to `:e0`, which drops out at the very end and mutes the recorded ending (stop at `:e1`).
11. **`o2_violin_solo` is one fiddle.** Use it for exposed tunes, tavern dances and a leader over the section. It carries less weight than `o2_violins`, so do not ask it to lead a tutti.

## 2. Ten Anti-Median Rules (Breaking Default LLM Habits)

1. **One line, one colour by default.** Never stack 4–5 instruments on the same unison motif. Double only for a deliberate timbral reason (octave violins at a climax, bassoon under celli for focus, horns + celli for heroic tenor weight).
2. **Dynamics are orchestration, not just `:eN`.** Build crescendos by adding families (`strings -> winds -> horns -> trumpets/trombones -> timpani/cymbals/choir`). Reserve full tutti `ff` for `<15–20%` of the piece.
3. **Every section needs a foreground and something withheld.** Declare `# intent: Sec lead=... energy=1..10 tension=1..10 withhold=...` in the score header so `tracker qa --sections` checks your intent against the mix.
4. **Let musicians breathe and rest.** Winds and brass need rests every 2–4 bars (`>9.5 s` continuous triggers `WIND_BREATH`). Contrabass rests often and uses `@pizz` for buoyancy rather than 16-bar drones.
5. **Break the 4-bar loop.** Vary bar 4 or 8 of every repeated accompaniment (inversion, register shift, drop-out, pickup). Consider 5- or 7-bar phrases, phrase elision, or deceptive cadences (`V -> bVI` or `V -> vi`).
6. **Articulation variety inside a single line.** Real string and wind players switch between `@leg`, `@sus`, `@spic`, `@stac`, `@pizz`, `@trem`, and `@marc` within a section.
7. **Shape every sustained note.** Add hairpins (`-:e6`, `-:e3`) and rubato breaths (`tempo = "100/98/95 88+80"`) at cadences. Keep fast marches/ostinati rhythmically tighter.
8. **Use subtraction for impact.** A dramatic withdrawal (stripping percussion and brass down to solo flute + harp before the finale, or cutting to one beat of hall silence before an arrival) hits harder than turning everything up.
9. **Withhold the obvious resolution.** Leaving the third off an opening motif (like RT's Kindle motif) or delaying the tonic creates forward pull.
10. **Respect low-interval spacing (enforced as advisory by `lint`).**

| Lowest note | Minimum clean interval above it | Safe voicings |
|---|---|---|
| Below E2 (MIDI 40) | Perfect 5th (7 st) or Octave (12 st) | Contrabass + cello octaves, tuba + bassoon octaves |
| E2–B2 (MIDI 40–47) | Perfect 4th / 5th (5–7 st) | Open fifths, octaves, 10ths; keep thirds out! |
| C3–G3 (MIDI 48–55) | Minor/Major 3rd (3–4 st) | Warm cello/horn/trombone triads |
| Above G3 (MIDI 55+) | Any close spacing | Close upper-wind & violin harmonies |

## 3. Suppressing Intentional Warnings & Measurement Notes
- `tracker lint` is advisory (only `ERR` range/articulation failures block renders). Suppress an intentional warning with scoped inline comments: `# lint: ok LOW_INTERVAL B:7` (single bar), `# lint: ok LOW_INTERVAL B` (single section), or `# lint: ok LOW_INTERVAL` (whole file). Never chase zero warnings at the expense of the music.
- Note that ringing `o2_timpani` rolls and `o2_harp` notes participate in `LOW_INTERVAL` checks until damped with `.` — tune timpani to harmonic roots/fifths and damp before chord changes.
- `qa` and `review` level the song to the `-1.5 dBFS` peak ceiling before measuring sections, so editing the loudest peak shifts every section's absolute LUFS slightly; compare relative differences between sections and tracks.
