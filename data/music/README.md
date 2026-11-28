# Music

Songs for the tracker (`bootstrap-audio::music`, ported from the developer's RT). One song a file; `instruments.toml` holds the instruments. A song is a key, a mode and tracks whose patterns are degrees of that key; a seeded sequencer plays them, so the same seed always plays the same way and another seed picks other alternatives.

## A song

```toml
name = "terminator"          # unique
mood = "Orbit: ..."          # a line, for the render index
scenes = ["orbit", "map"]    # menu, editor, ascent, orbit, worlds, base, map
gap_s = [60.0, 150.0]        # silence after it, least and most seconds (the director draws one)
key = "F"                    # C, C#, Db ... B
mode = "lydian"              # major minor dorian phrygian lydian mixolydian harmonic locrian
step_ticks = 20              # a step lasts this many 1/60 s
bar = 8                      # steps in a bar
gain = 1.0
looped = false               # true: plays until the scene changes (the menu theme)
humanize_ms = 10.0
forms = ["A B A C", "A A B C"]   # orders of sections; the seed picks one

[fx]                         # the space it plays in (all optional)
reverb_s = 9.0               # the music reverb's tail, seconds (default 6)
echo_steps = 3.0             # the ping-pong echo's time in steps (1.5 a dotted step; default 3)
echo_feedback = 0.55         # how much of each echo comes round again, 0 to 0.9
echo_tone = 2600.0           # the echoes' top end, Hz

[[tracks]]
name = "pad"
inst = "pad_dark"
alt = ["pad_glass"]          # the seed may play the part on one of these instead
kind = "chord"               # melody chord bass arp drum drift
octave = 4                   # degree 1 sits in this octave (4 is middle C's)
vel = 0.42
pan = 0.0
voices = 4                   # chord tracks: 3 or 4 notes
gate = 1.0                   # how much of a step a note sounds before letting go

[sections.A]
bars = 6
chords = "1 2 1 2 6 5"       # one chord a bar, or a/b for two; 1m 1M force the third, 7 adds the seventh, s2 s4 suspend
[sections.A.play]
pad = "x - - - - - - - | x - - - - - - - | ..."   # one token a step, bars * bar of them
```

## The pattern language

One token a step, like a tracker's column:

| Token | Meaning |
|---|---|
| `5` | a degree (melody: of the key; bass and arp: above the chord's root: 1 root, 3 third, 5 fifth, 7 seventh, 8 the root an octave up, 10 the third up, 12 the fifth up) |
| `-` | hold the note |
| `.` | rest (let the note go) |
| `1'` `7,` | an octave up, down |
| `#4` `b7` | a semitone up, down |
| `5!` `3?` | accented, soft |
| `2~` | plays on some seeds and loops, not others |
| `x` `X` `o` | chord tracks: sound the chord; drums: a hit, an accent, a ghost; drift tracks: a place a note may start |
| `\|` | a bar line, for the eye only |

A pattern can be a list of alternatives; the seed picks one per loop. Songs are written for space: slow harmonic rhythm (a chord held two bars), suspended and modal chords, sections that thin to near-silence, and builds that add a part at a time.

## Instruments

`instruments.toml`. Voices: `fm` (two modulators into a carrier), `table` (additive harmonics; `partials`/`rolloff` or `harmonics`), `pluck`, `bell` (struck modes), `drum`, `noise`. The space set at the end of the file (`pad_super`, `pad_pwm`, `cs_brass`, `lead_cs`, `lead_sine`, `fm_bell`, `fm_chime`, `crystal`, `sub_drone`, `air`, `ping`, `pluck_glass`, `arp_saw`, `arp_pulse`, `bass_analog`, `ep_tine`, `choir_space`) is what the songs mostly use.

| Field | Meaning |
|---|---|
| `send`, `echo`, `chorus` | sends (0 to 1) to the music's long reverb, its tempo-synced ping-pong echo, and its stereo ensemble chorus |
| `unison`, `detune`, `spread` | table voices: up to 7 voices a note (a supersaw), detuned in cents, spread across the stereo field |
| `pw`, `pwm` | a table voice as a pulse: width (0.5 a square from a saw table), and its sweep `[Hz, depth]` |
| `trem` | a slow swell in level, `[Hz, depth]` |
| `filter.env` negative | the filter starts that many octaves down and opens over `env_ms` (a swell) |
| `filter.lfo` | a wobble of the cutoff, `[Hz, octaves]` |
| `sync = true` | the LFOs run on the song's clock, so a sequence's notes share one slow sweep |

The music has its own effects, apart from the world's reverb: a long, bright, slowly modulated reverb (the song's `reverb_s`), the echo (the song's `echo_*`; echoes also feed the reverb) and the chorus. A `drift` track needs `drift = { pool = "1 5 8 9", gap = [6, 16], len = [2, 3] }`: notes from the chord degrees in `pool`, `gap` steps apart and `len` steps long, chosen as it plays.
