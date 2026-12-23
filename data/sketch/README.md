# The sketchbook

Eleven short pieces for Project Bootstrap written to try sounds the tracker did not have: early-80s FM and sync, chips, and the tracker tunes of the 90s. Nothing here replaces `data/music`; it sits beside it. The songs are in the same format (see `../music/README.md`) with the additions below, and `instruments.toml` here holds only new instruments.

| Song | What it is |
|---|---|
| `space-01-orbit-sunrise` | The first sunrise from orbit: a glass bell, a supersaw swell, a sync lead at the limb |
| `space-02-lonely-relay` | A relay keeping its link: a blinking pulse, an electric piano, a gliding sine |
| `space-03-reentry` | Re-entry: a heartbeat, a sync lead on a semitone, the blackout, E major |
| `dwarf-01-forge-work-song` | A work song: boots, anvil, a low choir's call, brass and hammers answering |
| `dwarf-02-mountain-hearth` | A lullaby in three by the hearth: reed organ, wire pluck, a hum, embers |
| `demo-01-cracktro` | A cracktro: 0xy chords, a pulse lead, octave bass |
| `demo-02-chip-arpeggio` | A chip tune: three pulses, a triangle and noise |
| `demo-03-part-two` | A 90s demo groove in seventh chords |
| `synth-01-night-shift-ballad` | An electric-piano ballad for a base at night |
| `synth-02-launch-anthem` | A launch: countdown, sync-lead anthem, staging, orbit |
| `synth-03-afterburner` | Modern synth-pop with an 80s accent: octave bass, gated snare, pumping chords, a key lift |

One five-note figure runs through all of them but `synth-03`, the Kindle motif: `5, 1 2 5 - 3` (sol, do re sol, mi). It rises through open fourths and fifths and settles on the third. Several pieces leave the third off until their last bar.

## New voices

`voice = "dx"`: up to six sine operators in `ops`, each `{ ratio, fixed, detune, level, env = [a, d, s, r], to, fb, vel, key, rate_key, pan }`. `to` is the lower-numbered operator it modulates, or -1 (the default) for the output. A carrier's `level` is its loudness; a modulator's is its index in radians. `key` thins an operator's level per octave above middle C and `rate_key` shortens its envelope, as a DX7's scaling does. The instrument's own `env` gates the whole note; a note ends when every carrier has died away.

`voice = "va"`: `va = { wave = "saw" | "pulse" | "tri" | "sync", sync, sync_env, sync_ms, sync_lfo = [Hz, semitones], sync_vel, osc2 = [semitones, cents, level], sub, noise }`. `sync` is how far the slave sits above the master in semitones; `sync_env` throws it further at the attack (negative: it rises to rest). The instrument's `pw`, `pwm`, `unison`, `detune`, `spread`, `formants`, `filter`, `vibrato` and `trem` apply as they do to a table voice.

Both are band-limited: a `va` edge is a polyBLEP sized to its jump and the oscillator runs at twice the rate through a half-band filter; a `dx` modulator's index is held to what fits under the Nyquist. `tracker alias` measures what is left.

## The effect column

After a note, a colon and an effect, and more after further colons (`5:p:v46`). An effect belongs to the note it is written on and lasts as long as the note.

| Effect | Meaning |
|---|---|
| `1:a47` | arpeggio: the note, then 4 and 7 semitones over it, a tick (1/60 s) each; hex digits. `A47`: two ticks each |
| `1:k24` | the same by degrees: the note, the third and the fifth over it, in the key (melody) or the chord (bass, arp). `K24`: two ticks |
| `5:p` | portamento from the track's last note over half a step; `p20`: over 2 steps (tenths of a step) |
| `5:u3` `5:d3` | scoop up into the note from 3 semitones under; fall into it from 3 over |
| `5:v46` | vibrato: 2 + 4 Hz, 6 twentieths of a semitone deep |
| `5:s4` `5:f4` | swell from nothing over 4 steps; fade to nothing over 4 |
| `x:r3` | struck 3 times a step, for as long as it is held (a roll) |

Pitch effects reach `fm`, `table`, `drum`, `dx` and `va` voices. A plucked string and a bell keep the pitch they were struck at.

Two shorthands for any pattern or chord line: `%` is the bar before again, and `{ ... }*n` is what the braces hold, n times (a group with a bar line in it repeats as whole bars).

## Commands

```
cargo run --release -- list
cargo run --release -- render space-01-orbit-sunrise out.wav     # 48 kHz 16-bit stereo, and its measurements
cargo run --release -- stems demo-01-cracktro                    # each track alone: loudness, peak, width, top end
cargo run --release -- levels dx_epiano ep_tine                  # one note of each instrument, for balancing
cargo run --release -- alias                                     # what the dx and va voices fold back, in dB
cargo run --release -- check
```

`--live` on any of them reads this directory as it is on disk instead of as it was built in, so a song can be edited and rendered again without a rebuild. `render` takes `--seed N`, `--lufs L` (the loudness it levels toward, -15) and `--peak P` (the peak it will not pass, -1.5 dBFS).
