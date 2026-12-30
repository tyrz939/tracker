# RT

A small tracker. Patterns of scale degrees over a chord progression, a seeded sequencer, and a synthesizer (FM, harmonic tables, plucked strings, bells, drums) in one room with a dark reverb.

jane-1 through jane-7 are the first set. demo-1 through demo-4 are a brighter set: an overworld, a dungeon, a battle, and an ending. hearthlight through foundry-shift are the Project Bootstrap set. They play in a longer space, with a tempo-synced echo and a chorus. Hearthlight loops. The others play through once.

```
cargo run
```

Space plays and stops. Enter plays the selected song. The number keys jump to a song. `f` toggles follow. A new take draws alternate patterns and instruments from the next seed.

The ten songs at the end of the list are the sketchbook (`data/sketch`, with its own README): space, dwarf, demo and synth pieces written for two newer voices, a six-operator FM stack (`dx`) and a virtual analog oscillator with hard sync, PWM and a supersaw (`va`), and for a tracker's effect column (`5:a47`, `5:p`, `5:v46`).

The synthesized orchestral instruments (`data/orch`, with its own README) have no songs of their own; the sampled bank falls back on them where a recording is missing. That bank also brought features any song can use: an ensemble voice (`ens`) of independent players with a level-coupled tilt filter, stereo-preserving `body` resonances, dynamic expression hairpins (`5:e3`, `-:e7`), slurs (`:l`), per-note gates (`:g3`), richer chords and inversions, per-section key/mode/meter/tempo rubato, and a stereo concert hall (`[stage]`) with stage seating (`seat` / `depth`).

After the sketchbook sits the sampled orchestral bank (`data/orch2`, with its own README): `voice = "sample"` playback over a locally baked multi-sample pack (`python tools/bake_orch2.py`), sticky articulations (`:@leg`, `:@spic`, `:@pizz`, `:@trem`, `:@roll`), divisi (`1+3+5`) and run (`1_2_3`) cells, onset compensation, correlated ensemble humanization, phrase shaping and recorded vibrato (`[perform]`), recorded note endings, six section buses, per-seat early reflections, and a measured concert-hall convolution tail (`[hall]`, with automatic procedural fallback when no sample pack is installed).

```
cargo run --release -- render space-01-orbit-sunrise out.wav
```

With words after it the program is a command and opens no window: `render` writes a song as 48 kHz 16-bit stereo and prints its peak, loudness and DC; `score`, `roll`, `lint`, `qa [--sections]`, `balance`, `review`, `list`, `check`, `stems`, `levels` and `alias` are for writing songs (pass `--file PATH` to iterate on a standalone draft). See `AGENTS.md` and `compose/` for the composer environment, instrument register cards, hall presets, and genre feel guides.

The grid is a tracker column. `D-5` is a note, `---` holds it, `···` is a rest, a chord symbol is a voiced chord, and `~` is a drift slot whose pitch is chosen when it plays.

`rt93-p3` is the same songs, less the orchestra, on a Pentium III with a Sound Blaster Audigy: a static binary with no window, whose effects the card's own DSP can run. `docs/p3.md` has how to build it, how fast it is, what each shortcut costs in sound, and what the DSP does.
