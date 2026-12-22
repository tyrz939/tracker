# Feel Guide: Synth, Ambient Space & Bootstrap Style

## Pulse & Performance Feel
- **Engine:** Classic `data/music` (`[fx]` long space + tempo-synced ping-pong echo + chorus) or `data/sketch` (`voice = "dx"` 6-op FM and `voice = "va"` supersaw/PWM/hard-sync).
- **Modes:** Lydian (`#4` wonder), Dorian (working poise), Phrygian (`b2` cold void), Mixolydian (easy motion).
- **Harmonic rhythm:** Slow! Hold chords 1–2 full bars (`step_ticks = 12..30`, `bar = 8` or `16`).
- **Space:** Use `[fx]` (`reverb_s = 6.0..9.0`, `echo_steps = 1.5` or `3.0`, `echo_feedback = 0.45..0.58`, `echo_tone = 2400..3000`).
- **Target QA:** `-18` to `-15 LUFS`, `over16k < -35 dB` (verify new `dx`/`va` patches with `tracker alias`), wide ambient contrast.

## Worked RT Idioms (from `data/music/` & `data/sketch/`)

### 1. Dotted-Echo Arpeggio + Long Swelling Pad
Leave rests between arp plucks so the ping-pong echo (`echo_steps = 1.5` or `3.0`) creates cross-rhythms:
```toml
# D lydian, bar = 8 (1-hearthlight style)
pad = "x - - - - - - - | x - - - - - - -"
arp = "1 . 5 . 8 . 9 . | 1 . 5 . 8 . . ."
```

### 2. Expressive Tracker Lead Effects (`:p`, `:v46`, `:s4`)
```toml
# Pitch glide into target + subtle vibrato + 4-step swell
lead = "5:s4 - - - 6:p6 - 8:v34 - | 7 - - - 5:f4 - - -"
```

## Anti-Patterns
1. Filling every 16th-note step when `echo_feedback > 0.4` — echoes blur into undifferentiated wash.
2. Designing new `dx`/`va` patches without running `tracker alias` (keep foldback under `-60 dB`).
3. Using `o2_*` samples with `[fx]` — `[fx]` drives `Space` reverb, whereas `o2_*` belongs with `[hall]`.
4. Ignoring `drift` tracks — seeded `drift = { pool = "1 5 8 9", gap = [6, 16], len = [2, 3] }` gives living generative sparkle across seeds.

## Exemplars
- Lydian menu wonder: `data/music/1-hearthlight.toml` (compare against `orch2-06-hearthlight`)
- Orbit stillness & drift: `data/music/4-terminator.toml`, `data/boot2/boot2-14-the-small-blue-window.toml`
- `va` supersaw & sync lead: `data/sketch/space-01-orbit-sunrise.toml`, `data/sketch/synth-02-launch-anthem.toml`
