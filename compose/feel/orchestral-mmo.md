# Feel Guide: Orchestral Fantasy / MMO Zones & Cities

## Pulse & Performance Feel
- **Meter:** 3/4 (`bar = 12`, `beat = 4`) for lyrical zones; 4/4 (`bar = 16`, `beat = 4`) for overtures & capitals; 12/8 (`bar = 12`, `beat = 3`) for sweeping journeys.
- **Performance:** `[perform] human = 0.75..0.82`, `lookahead = true`.
- **Room:** `[concert_hall]` (`wet = 0.47`) or `[lush_zone]` (`wet = 0.50`, `predelay_ms = 18`).
- **Rubato:** Always use `tempo` anchors + `+60..+160` ms breaths at phrase cadences on slow sections; keep marches/ostinati within `96..104`.
- **Target QA:** `-19` to `-17 LUFS`, `LRA >= 12 LU`, `crest >= 18 dB`, `0.00 dB` limiter GR, `Mid (120–500 Hz) <= 62%`.

## Worked RT Idioms (from Passing Songs)

### 1. Exposed Zone Opening (from `orch2-02-the-windward-vale`)
Long rests, harp quavers (`_`), one `@pizz` bass note per bar, breathing solo flute:
```toml
# A major, 3/4 (bar = 12, bpm = 76)
harp = "1_5_8:e3 - - - 5 - - - 8 - - - | 6,_3_6 - - - 3 - - - 6 - - -"
vc   = "1:@pizz:e3 . . . . . . . . . . . | 6, . . . . . . . . . . ."
fl   = "3':@leg:e4 - - - 2' - 1' - 2' - - - | 3' - - - 5' - 6' - . . . ."
```

### 2. Broad Horn Statement + Breathing Woodwind Answer (from `orch2-01`)
Keep horns in rich MIDI 46–62; answer in the horn's rest bars rather than doubling it:
```toml
solo = "5,:@leg:e5 - - - 1 - 2 - 3 - - - 5 - - - | 6 - - - 5 - 3 - 2 - - - . . . ."
ob   = ". . . . . . . . . . . . . . . . | . . . . . . . . 5:@leg:e4 - 6 - 5 - 3 -"
```

## Anti-Patterns
1. Starting with full strings + brass + choir on bar 1 — leaves nowhere to climb.
2. Putting flute below C5 against bowed strings (`e4+`) — it disappears into the mids.
3. Writing horn melodies through the VSCO sparse gap (MIDI 63–71) — check with `tracker lint`.
4. Using `o2_choir` as a continuous pad — keep `vel <= 0.55` and save it for one earned Vista/Finale.
5. Forgetting `.` on `o2_harp` or `o2_timpani` when chords change.

## Exemplars
- Exposed pacing: `orch2-02-the-windward-vale` (`Mist`, `Vale`, `Vista`)
- Overture & meter shift: `orch2-01-the-long-road-home` (`Road`, `Banner`, `North`)
- Synth-to-orchestra Lydian bloom: `orch2-06-hearthlight` (`Intro`, `B2`)
