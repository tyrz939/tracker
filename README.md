# RT

A small tracker. Patterns of scale degrees over a chord progression, a seeded sequencer, and a synthesizer (FM, harmonic tables, plucked strings, bells, drums) in one room with a dark reverb.

jane-1 through jane-7 are the first set. demo-1 through demo-4 are a brighter set: an overworld, a dungeon, a battle, and an ending. hearthlight through foundry-shift are the Project Bootstrap set. They play in a longer space, with a tempo-synced echo and a chorus. Hearthlight loops. The others play through once.

```
cargo run
```

RT opens in **Listen**. Search the library by title, song ID or mood, hover a title for its ID and double-click to play. Click a section on the timeline to jump to its start. Times estimate one pass at the current speed, excluding repeats and the reverb tail. Before playback the timeline previews the first arrangement. **More** includes pitch, octave, speed reset and the seed that chooses alternate patterns and instruments.

Open **Pattern** to edit notes, chords and section order. Press Enter to apply a field, click a row number to jump or double-click a section to repeat it. **Instruments** lets you audition sounds and adjust them for this session. **Mixer** controls the song, effects and individual tracks. The **Song** menu creates songs, saves song files to the sketchbook, reloads the library and exports WAV audio. Saving a song does not save instrument changes.

| Keys | Action |
| --- | --- |
| Space / Esc | Play or pause / dismiss a menu, text focus, dialog or Stage first, otherwise stop |
| Enter or Shift+Space | Restart |
| Page Up / Page Down | Previous / next song |
| F1 / F11 | Help / full-screen Stage |
| Ctrl+S / Ctrl+R | Save song / reload library |
| Ctrl+Z / Ctrl+Y | Undo / redo song edit |
| Tab / F | Toggle editing / follow playback outside edit mode |
| Arrows | Move the pattern cursor |
| Z–M and Q–P / [ and ] | Play notes in Edit, Instruments or Piano / change octave |
| Period, Delete or Backspace / minus | Rest / hold in Edit |

For silent UI screenshots, launch with `RT_UI_PREVIEW` set to `listen`, `playing`, `pattern`, `instruments`, `mixer`, `stage`, `help` or `empty`. This skips the audio device. Playing and Stage show a fixed playback snapshot. Other values and an unset variable start the normal app. In Stage, move the pointer to reveal the controls after they fade.

The Sketchbook collection (`data/sketch`, with its own README) contains space, dwarf, demo and synth pieces written for two newer voices, a six-operator FM stack (`dx`) and a virtual analog oscillator with hard sync, PWM and a supersaw (`va`), and for a tracker's effect column (`5:a47`, `5:p`, `5:v46`).

The synthesized orchestral instruments (`data/orch`, with its own README) have no songs of their own; the sampled bank falls back on them where a recording is missing. That bank also brought features any song can use: an ensemble voice (`ens`) of independent players with a level-coupled tilt filter, stereo-preserving `body` resonances, dynamic expression hairpins (`5:e3`, `-:e7`), slurs (`:l`), per-note gates (`:g3`), richer chords and inversions, per-section key/mode/meter/tempo rubato, and a stereo concert hall (`[stage]`) with stage seating (`seat` / `depth`).

The Sampled orchestra collection (`data/orch2`, with its own README): `voice = "sample"` playback over a locally baked multi-sample pack (`python tools/bake_orch2.py`), sticky articulations (`:@leg`, `:@spic`, `:@pizz`, `:@trem`, `:@roll`), divisi (`1+3+5`) and run (`1_2_3`) cells, onset compensation, correlated ensemble humanization, phrase shaping and recorded vibrato (`[perform]`), recorded note endings, six section buses, per-seat early reflections, and a measured concert-hall convolution tail (`[hall]`, with automatic procedural fallback when no sample pack is installed).

```
cargo run --release -- render space-01-orbit-sunrise out.wav
```

With words after it the program is a command and opens no window: `render` writes a song as 48 kHz 16-bit stereo and prints its peak, loudness and DC; `score`, `roll`, `lint`, `qa [--sections]`, `balance`, `review`, `list`, `check`, `stems`, `levels` and `alias` are for writing songs (pass `--file PATH` to iterate on a standalone draft). See `AGENTS.md` and `compose/` for the composer environment, instrument register cards, hall presets, and genre feel guides.

The grid is a tracker column. `D-5` is a note, `---` holds it, `···` is a rest, a chord symbol is a voiced chord, and `~` is a drift slot whose pitch is chosen when it plays.
