# Tracker

A small player for songs from the Junqi project. The music is made the same way: patterns of scale degrees over a chord progression, a seeded sequencer, and the same synthesizer (FM, harmonic tables, plucked strings, bells, drums) in one shared room with a dark reverb.

Seven songs are included: `title`, `lowfields_day`, `lowfields_night`, `home`, `forest`, `school`, and `combat`. The instrument definitions are Junqi's.

```
cargo run
```

Space plays and stops. Enter plays the selected song. The number keys jump to a song. `f` toggles follow. A new take draws the song's alternate patterns and instruments from the next seed, which is how Junqi varies a tune from county to county.

The grid is a tracker column. `D-5` is a note, `---` holds it, `···` is a rest, a chord name is a voiced chord, and `~` is a drift slot whose pitch is chosen when it plays.
