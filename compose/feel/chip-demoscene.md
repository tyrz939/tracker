# Feel Guide: Chiptune & 90s Demoscene

## Pulse & Performance Feel
- **Engine:** `data/sketch` (`va` pulse/PWM/triangle/noise, `dx` FM bass/lead) or classic `table`/`drum`/`noise` voices in the dark default room (no `[fx]` or `[hall]`).
- **Tempo:** Crisp and driving (`step_ticks = 6..9`, `bar = 16`, `humanize_ms = 0.0..3.0` — stay tight on the grid!).
- **Channel discipline:** 4–6 channels max (lead pulse, chord/arp pulse, octave triangle/FM bass, snare/hat/kick drums). Clarity comes from fast alternating roles, not stacking 12 voices.
- **Target QA:** `-16` to `-14.5 LUFS`, tight crest `11–15 dB`, `over16k < -35 dB` (`tracker alias` clean).

## Worked RT Idioms (from `data/sketch/demo-*`)

### 1. Classic `0xy` Tracker Chord Arpeggio (`:a` / `:k`)
Use `:a47` (major) / `:a37` (minor) for 1-tick chiptune shimmer, or `:K24` for 2-tick diatonic degree arps:
```toml
# 16 steps/bar, pulse chord track
arp = "1:a47 - - - 1:a47 - - - 5,:a47 - - - 5,:a47 - - - | 6,:a37 - - - % "
```

### 2. Octave-Jumping Chip Bass + Expressive Lead Scoop/Portamento
```toml
bass = "1 . 8 . 1 . 8 . 5, . 5 . 5, . 5 . | 6, . 6 . 6, . 6 . 4, . 4 . 5, . 5 ."
lead = "5:u2 - 8 - 7:p4 - 5:v46 - 3 - - - . . 2 3 | 5 - - - . . . . 8:d2 - 7 - 5 - - -"
```

## Anti-Patterns
1. Adding heavy `[hall]` or long `[fx]` reverb to a cracktro/chip groove — kills transient punch.
2. Putting `:a` arpeggios on two overlapping tracks simultaneously — clashes harmonically.
3. Forgetting short rests (`.`) in bass & lead lines — chiptune groove lives in rhythmic silence between pulses.
4. Neglecting drum retrigs (`x:r3`, `x:r4`) for classic tracker fills on bar 4/8/16.

## Exemplars
- Cracktro `0xy` chords & octave bass: `data/sketch/demo-01-cracktro.toml`
- Pure 4-channel chip: `data/sketch/demo-02-chip-arpeggio.toml`
- 90s demo groove in 7th chords: `data/sketch/demo-03-part-two.toml`
