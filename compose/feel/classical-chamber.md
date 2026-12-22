# Feel Guide: Classical Chamber Orchestra

## Pulse & Performance Feel
- **Meter:** 4/4 (`bar = 16`, `beat = 4`), 3/4 (`bar = 12`), or 6/8 (`bar = 12`, `beat = 3`).
- **Performance:** `[perform] human = 0.65..0.72`, `lookahead = true`.
- **Room:** `[chamber_hall]` (`size = 0.90`, `early = 0.44`, `wet = 0.38`, `damp_hz = 9000`) — drier so counterpoint and articulation stay crystal-clear!
- **Ensemble:** Strings (`vln1`, `vln2`, `vla`, `vc`, `cb`), paired or single winds (`fl`, `ob`, `cl`, `bn`), optional `o2_horns` in open fifths. **No choir, no cinematic percussion.**
- **Target QA:** `-19` to `-17.5 LUFS`, `LRA >= 9.5 LU`, `crest >= 18 dB`, `0.00 dB` limiter GR.

## Worked RT Idioms (from `orch2-05-evening-divertimento`)

### 1. Periodic Melody over `@spic` Inner Motion & `@pizz` Bass
```toml
# G major, 4/4 (bar = 16, bpm = 108)
vln1 = "5:@sus:e4 - - - 3 - 5 - 8 - - - 7 - 8 - | 9 - - - 7 - 9 - 11 - - - 9 - 7 -"
vln2 = "3:@spic:e2 . 5 . 3 . 5 . 3 . 5 . 3 . 5 . | 4 . 6 . 4 . 6 . 4 . 6 . 4 . 6 ."
vc   = "1:@pizz:e3 . . . 5, . . . 1 . . . 5, . . . | 5, . . . 2 . . . 5, . . . 2 . . ."
```

### 2. Contrapuntal Fugato Entry + Flute Lead-In Run
```toml
# Imitative subject (vc+bn) -> tonal answer at fifth (vla) -> octave entry (vln1)
# Dominant retransition flute run into a +320 ms breath before reprise:
# tempo = "100 99 97 92/86+320"
fl = ". . . . . . . . 11_10_9_8_7_6_5_4:@leg:e3 - - - - - - -"
```

## Anti-Patterns
1. Keeping `wet >= 0.48` — smears fast `@spic`/`@stac` passages and fugato subjects.
2. Using `kind = "chord"` pads instead of independent voice-led inner strings.
3. Holding horns louder than `e2–e4` — classical horns glue harmony on pedal fifths (`1+5:e2`).
4. Letting all winds play together nonstop — hand 2-bar motifs cleanly between violins, flute, and oboe.
5. Fading out instead of writing a crisp cadential `V7 -> I` articulated close.

## Exemplars
- Complete validation piece: `orch2-05-evening-divertimento` (`A`, `A2`, `B` fugato, `Retrans`, `Coda`)
- Chamber withdrawal inside a large work: `orch2-04-throne-of-the-drowned-king` (`Eye`)
