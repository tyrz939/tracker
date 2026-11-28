# RT

A small tracker. Patterns of scale degrees over a chord progression, a seeded sequencer, and a synthesizer (FM, harmonic tables, plucked strings, bells, drums) in one room with a dark reverb.

jane-1 through jane-7 are the first set. demo-1 through demo-4 are a brighter set: an overworld, a dungeon, a battle, and an ending. hearthlight through night-side are the Project Bootstrap set. They play in a longer space, with a tempo-synced echo and a chorus. Hearthlight loops. The others play through once.

```
cargo run
```

Space plays and stops. Enter plays the selected song. The number keys jump to a song. `f` toggles follow. A new take draws alternate patterns and instruments from the next seed.

The grid is a tracker column. `D-5` is a note, `---` holds it, `···` is a rest, a chord symbol is a voiced chord, and `~` is a drift slot whose pitch is chosen when it plays.
