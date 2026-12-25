# RT

A small tracker. Patterns of scale degrees over a chord progression, a seeded sequencer, and a synthesizer (FM, harmonic tables, plucked strings, bells, drums) in one room with a dark reverb.

jane-1 through jane-7 are the first set. demo-1 through demo-4 are a brighter set: an overworld, a dungeon, a battle, and an ending. hearthlight through foundry-shift are the Project Bootstrap set. They play in a longer space, with a tempo-synced echo and a chorus. Hearthlight loops. The others play through once.

```
cargo run
```


RT opens in **Listen** on first launch. Search by title, song ID or mood, or choose a collection. Click a song to select it. Double-click or press Enter to play. During playback, single-click another song for **Play**, **Edit** and **Export WAV**. You can edit or export it while the current song keeps playing. Press **F2** or click the playing indicator to find it again. Hover a title for its ID.

The track list shows notes from the first bar when stopped and levels during playback. When a song is stopped or another song is playing, **Mute** and **Solo** take effect the next time you play it. Click either again to undo, or **Unmute all** to reset everything. Click a track name to open it in Pattern. Click a timeline section to jump and double-click to loop. Times estimate one pass at the current speed, excluding repeats and the reverb tail. **More** includes restart, transpose, octave, speed reset and the seed that chooses the arrangement.

**Pattern** lets you click a cell and choose **Pick note**, **Effects** or **Pick chord**. The chord picker changes the bar containing the cursor. To edit by hand, type a cell, chord sequence or section order and click **Apply** or press Enter. Click a row number to jump. Select a section and use **Earlier** or **Later** to move it. Double-click a section or click **Hear part** to repeat it. Row numbers are decimal by default. Choose **Hex rows** for hexadecimal or **Show codes** to see the stored notes. **Move** sets how far the cursor advances after note entry.

In **Instruments**, select a sound, then use **Play C**, double-click or play the keyboard to audition it. Use **Use on track** to assign it. In **Mixer**, click an instrument name to search, preview and assign a replacement. Assignments and levels are saved with the song. Edits to the sound itself last for this session only. Drag sliders, click their numbers to type exact values or double-click the rail to reset. Use Shift + wheel to scroll tracks sideways.

**Song** creates songs, saves to the sketchbook, reloads disk edits and exports WAV files. Name a new song with **F6**. Saving a song from another collection creates an edited copy in `data/sketch` and selects it. Further saves update that file. If another editor has changed it, choose **Save as copy** to keep both versions. Saving a copy keeps the original playing. The new name can change which variation plays when you start the copy. Use **Song → Rename song** for your own songs. Undo history is separate for each song and clears on reload.

**F7** exports the highlighted song to the working directory’s `exports` folder. Repeated exports get numbered filenames. The WAV ignores live mute, solo, playback speed and transpose. Click **Open folder** when done. On Windows RT remembers the last song, volume, workspace and window size in `%APPDATA%\RT\player.json`. Missing or invalid settings are ignored.

The bottom key labels are clickable. Press **F12** to use Tab and Shift+Tab to navigate controls, then Enter or Space to activate. F12 or Esc returns to tracker shortcuts.

| Keys | Action |
| --- | --- |
| Ctrl+F or / | Find a song, then use Up / Down and Enter |
| Space / Esc | Play or pause / dismiss the active menu, field, dialog or Stage first, otherwise stop |
| Enter or Shift+Space | Restart outside a field or library selection |
| Page Up / Page Down | Previous / next song in the filtered library |
| Left / Right in Listen | Previous / next section |
| + / − in Listen | Raise / lower volume |
| F1 / F11 | Help / full-screen Stage. Move the mouse to reveal hidden controls |
| F2 / F3 / F4 / F5 | Listen / Pattern / Instruments / Mixer |
| F6 / F7 / F8 | New song / export WAV / toggle section loop |
| Ctrl+Up / Ctrl+Down in Listen | Select a track |
| F9 / F10 | Toggle mute / solo on the selected track |
| Ctrl+S / Ctrl+R | Apply the active field and save / reload library |
| Ctrl+Z / Ctrl+Y | Undo / redo song edit |
| Ctrl+1 / Ctrl+2 / Ctrl+3 in Pattern | Focus the note / chords / section order field |
| Tab / F | Toggle editing / follow playback outside edit mode |
| Arrows | Move the pattern cursor |
| Z–M and Q–P / [ and ] | Play notes in Edit, Instruments or Piano / change octave |
| Period, Delete or Backspace / minus | Rest / hold in Edit |


For silent UI screenshots, set `RT_UI_PREVIEW` to `listen`, `playing`, `pattern`, `instruments`, `mixer`, `stage`, `help` or `empty`. These modes skip the audio device and preferences. Playing and Stage use a fixed playback snapshot. Unset, empty or unknown values launch the normal app.

The Sketchbook collection (`data/sketch`, with its own README) contains space, dwarf, demo and synth pieces written for two newer voices, a six-operator FM stack (`dx`) and a virtual analog oscillator with hard sync, PWM and a supersaw (`va`), and for a tracker's effect column (`5:a47`, `5:p`, `5:v46`).

The synthesized orchestral instruments (`data/orch`, with its own README) have no songs of their own; the sampled bank falls back on them where a recording is missing. That bank also brought features any song can use: an ensemble voice (`ens`) of independent players with a level-coupled tilt filter, stereo-preserving `body` resonances, dynamic expression hairpins (`5:e3`, `-:e7`), slurs (`:l`), per-note gates (`:g3`), richer chords and inversions, per-section key/mode/meter/tempo rubato, and a stereo concert hall (`[stage]`) with stage seating (`seat` / `depth`).

The Sampled orchestra collection (`data/orch2`, with its own README) uses `voice = "sample"` playback over a locally baked multi-sample pack (`python tools/bake_orch2.py`), sticky articulations (`:@leg`, `:@spic`, `:@pizz`, `:@trem`, `:@roll`), divisi (`1+3+5`) and run (`1_2_3`) cells, onset compensation, correlated ensemble humanization, phrase shaping and recorded vibrato (`[perform]`), recorded note endings, six section buses, per-seat early reflections, and a measured concert-hall convolution tail (`[hall]`, with automatic procedural fallback when no sample pack is installed).

```
cargo run --release -- render space-01-orbit-sunrise out.wav
```

With words after it the program is a command and opens no window: `render` writes a song as 48 kHz 16-bit stereo and prints its peak, loudness and DC; `score`, `roll`, `lint`, `qa [--sections]`, `balance`, `review`, `list`, `check`, `stems`, `levels` and `alias` are for writing songs (pass `--file PATH` to iterate on a standalone draft). See `AGENTS.md` and `compose/` for the composer environment, instrument register cards, hall presets, and genre feel guides.

The grid is a tracker column. `D-5` is a note, `---` holds it, `···` is a rest, a chord symbol is a voiced chord, and `~` is a drift slot whose pitch is chosen when it plays.
