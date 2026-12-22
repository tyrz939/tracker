# Feel Guide: March, Raid Boss & Dramatic Battle

## Pulse & Performance Feel
- **Meter:**
  - **Capital March:** 4/4 (`bar = 16`, `beat = 4`, `bpm = 96–108`), crisp accents on 1 & 3.
  - **Asymmetric Boss / Chant:** 7/8 (`bar = 14`, grouped `4+4+6`) or 6/8 (`bar = 12`, `beat = 3`) for forward menace.
- **Performance:** `[perform] human = 0.70..0.75`, `lookahead = true`. Keep tempo steady (`98..104`) on ostinati so rhythm hits hard; save big ritardandos for pre-climax breath or final resolution.
- **Room:** `[concert_hall]` (`wet = 0.47`) or `[cathedral_epic]` (only if harmonic rhythm is slow!).
- **Target QA:** `-18.5` to `-16.5 LUFS`, `LRA >= 12 LU` (yes, even battle tracks need an *Eye* / quiet phase!), `crest >= 18 dB`, `0.00 dB` limiter GR.

## Worked RT Idioms (from `orch2-04` & `orch2-03`)

### 1. Hocketed `@spic` Ostinato (Never One Flat 16th-Note Track!)
Split accents (`!`), offbeats (`?`), and rests across violas & celli, changing shape every 2–4 bars:
```toml
# C harmonic minor, bar = 16, bpm = 116
vla = "1!:@spic:e5 . 5? . 3 . 5? . 1! . 5? . . . 5 . | 6! . 3? . 1 . 3? . 6! . 3? . . . 3 ."
vc  = "1:@spic:e5 - - - . . 5 - 3 - - - . . 5 - | 6 - - - . . 3 - 1 - - - . . 3 -"
```

### 2. Timpani `@roll` Crescendo + Cymbal Swell -> Damped Impact
```toml
# Bar 1: swell roll into Bar 2 downbeat impact, then damp with `.`!
timp = "5:@roll:e3 - - - - - - - -:e6 - - - - - - - | 8:@sus:e7 - - - - - - - . . . . . . . ."
cym  = "1:@roll:e3 - - - - - - - -:e5 - - - - - - - | 1:@sus:e6 - - - - - - - . . . . . . . ."
```

## Anti-Patterns
1. Running `ff` brass, choir, and percussion for the entire track — destroys LRA and fatigues the ear in 20 seconds. Always build a genuine quiet contrast (*Eye*, *Cloister*, or *MECO*).
2. Doubling one boss motif across 5 instruments at once — give horns/celli the motif and violins a soaring counterline in contrary motion.
3. Letting `@spic` celli sit louder than the brass/violin motif (`tracker balance` catches this instantly!).
4. Writing close triads in `o2_trombones` + `o2_tuba` below C3 — use open fifths and octaves.

## Exemplars
- Raid encounter arc & 7/8 chant: `orch2-04-throne-of-the-drowned-king` (`PhaseOne`, `PhaseTwo`, `Eye`, `FinalPhase`)
- Capital brass march: `orch2-03-the-high-bastion` (`Herald`, `March`, `Cloister`, `Finale`)
- Forge 6/8 build -> weightless release: `orch2-08-iron-and-apogee` (`B`, `C`, `D`)
