# Feel Guide: Fantasy Tavern & Folk (Jig / Fireside Waltz)

## Pulse & Performance Feel
- **Meter:**
  - **Lively Jig:** 6/8 (`bar = 6`, `beat = 3`, `bpm = 112–126`) — **two** dotted-quarter pulses per bar (`1 . . 4 . .`), NOT six equal eighths!
  - **Fireside Ballad:** 3/4 (`bar = 12`, `beat = 4`, `bpm = 78–86`) — warm swaying waltz with rubato breaths.
- **Modes:** D mixolydian (`b7`), D dorian (raised 6th), G major, A dorian.
- **Room:** `[wooden_tavern]` (`size = 0.70`, `predelay_ms = 7`, `early = 0.50`, `wet = 0.26`, `width = 0.92`, `damp_hz = 6400`).
- **Ensemble:** Fiddle-style `o2_violins` (`@sus` long notes + `@spic` eighths), `o2_flute`, `o2_oboe`, `o2_clarinet`, lute-like `o2_harp`, bouncy `@pizz` strings + `@stac` `o2_bassoon`, optional gentle `o2_horn_solo` on refrains, soft `o2_gran_cassa`/`o2_timpani` (`e2–e3`) as a hand drum. **NO choir, NO brass fanfares, NO cymbal crashes.**
- **Target QA:** `-18.5` to `-16.5 LUFS`, `LRA 8–14 LU`, `Mid (120–500 Hz) <= 65%` (keep harp chord voicings above C3 so low-mids stay airy!).

## Worked RT Idioms (from `orch2-10` & `orch2-11`)

### 1. Compound 6/8 Jig Bounce (from `orch2-10-the-copper-flagon`)
Sustained fiddle attacks mark the two pulses; `@spic` propels the offbeats; harp `1_3_5` rolls like a lute strum:
```toml
# D mixolydian, bar = 6, beat = 3
vln1 = "8:@sus:e5 - 5:@spic 3:@sus - 5:@spic | 6:@sus - 5:@spic 8:@sus - 9:@spic"
harp = "1,:e4 - 5, 1_3_5 - 5, | 1, - 5, 1_3_5 - 5,"
gc   = "1:e3 . . 1:e2 . . | 1:e3 . . 1:e2 . ."
```

### 2. Fireside 3/4 Lute-Harp Waltz (from `orch2-11-the-ember-and-lute`)
Low root on beat 1, clear broken triad above C3 on beats 2–3, damped on chord change:
```toml
# D dorian, bar = 12, beat = 4
harp = "1,:e4 - - - 5 - 8 - 10 - - - | 7,, - - - 4 - 7 - 9 - - -"
vc   = "1:@pizz:e3 . . . . . . . . . . . | 7, . . . . . . . . . . ."
```

## Anti-Patterns
1. Using the huge concert hall (`wet = 0.48`) — turns a cozy inn into a cathedral.
2. Putting harp chords too low (`octave = 2`) alongside low clarinet + horn -> >70% energy in 120–500 Hz. Keep harp chords at `octave = 4` and put cello `@pizz` chord thirds **an octave above** the harp/bassoon bass root to avoid `LOW_INTERVAL` mud!
3. Writing 6/8 as six flat identical notes — accent beats 1 and 4 (`!` / `@sus` vs `@spic`).
4. Repeating AABB with identical orchestration — trade lead between violins, flute, oboe, and clarinet.

## Exemplars
- Lively 6/8 jig: `orch2-10-the-copper-flagon` (`A`, `B`, `Mid`, `Tag`)
- Cozy 3/4 fireside waltz: `orch2-11-the-ember-and-lute` (`Intro`, `A`, `B`, `Coda`)
