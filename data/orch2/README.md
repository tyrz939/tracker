# RT Orchestra v2

Run these commands from the repository root after building the release binary.

```powershell
python tools/bake_orch2.py
target/release/tracker.exe check --strict --live
target/release/tracker.exe render orch2-00-throne-bench target/orch2-00-throne-bench.wav
target/release/tracker.exe render orch2-04-throne-of-the-drowned-king target/orch2-04-throne-of-the-drowned-king.wav
target/release/tracker.exe qa orch2-00-throne-bench
```

The baker needs Python 3.13, NumPy and SciPy. Pitched recordings are tuned where two pitch
methods agree (bells and a few unclear takes keep their label), levelled against their neighbours, and held
notes are looped with their natural ending kept. The choir recordings have no usable ending. It caches source WAVs by Git blob
ID in `target/bake`, verifies the C6m recording by SHA-256 and writes about
1.5 GB to `samples/orch2`. The archive reader requests only the ZIP directory
and the selected AmbiX member. The tracker never downloads assets.

The runtime searches `RT_SAMPLES`, the repository's `samples` directory and
`%LOCALAPPDATA%/rt-tracker/samples` in order. Each is the parent of `orch2`.
Patches are decoded to resident stereo floats when a song or audition uses
them. Allow several GB of RAM for a full orchestra. Initial loading is synchronous.
For offline preview without recordings, pass `--allow-fallback` to render or QA.
The UI automatically uses the bank's procedural substitutes. The hall has its
own seeded tail for preview. Use `check --strict` to decode every patch and IR.

## Repertoire

`orch2-00-throne-bench` stays as the engine benchmark. The synth
versions of the first four pieces are gone from the tracker (they are in the git history before
2026-12-23). The pieces below are rewritten for v2 as scores for players.
Sections rest, hand phrases between choirs, and use articulations within a line.
`orch2-06..09` set four Project Bootstrap pieces for orchestra, from `data/music` and `data/boot2`. They keep each
original's key, mode, progressions, melodies and form. `orch2-10` and `orch2-11` are original tavern
pieces in a small wooden room, with no choir, brass fanfares or crashes. `orch2-12` and `orch2-13`
pair with `boot2-15` and `boot2-16` as new Project Bootstrap pieces written in both synth-tracker
and orchestral editions.

| Song | Length | Keys and form | Writing |
|---|---|---|---|
| `orch2-01-the-long-road-home` | ~2:37 | D major Dawn, Road, Turn; F major Ascent and Banner; D harmonic minor 12/8 North; D major Home | Road theme on solo horn over viola quavers, a second-violin counterline and a walking cello bass. Oboe and flute answer in the horn's breaths. A Bb - C - Bb - C7 spiccato rise prepares the F major tutti. Low strings play trochees in the 12/8 march. The plagal ending has a ritardando and a harp roll. |
| `orch2-02-the-windward-vale` | ~2:24 | A major 3/4 Mist and Vale; D lydian Answer; C major Rise and Vista; A major Settle | Acoustic showcase. Exposed solo flute, chalumeau clarinet, solo horn, and an oboe on the lydian fourth. Harp quavers and runs over one pizzicato per bar. The C major Vista is the only tutti: violins in octaves, horns and celli on a countermelody, distant upper choir. Ends on an open A add9. |
| `orch2-03-the-high-bastion` | ~2:36 | Bb major Herald, March, Procession; Eb major Cloister; Lift (bIII bVI bVII V); C major Finale and Coda | Antiphonal trumpet and horn calls with tower bells. The march sits on low horns and celli over spiccato offbeats, pizzicato basses and staccato bassoon. Violins in octaves lead the Procession, where the choir first enters. The Cloister is for solo oboe, harp and chalumeau clarinet. Trumpets and violins share the C major Finale. The Coda is plagal through bVI. |
| `orch2-04-throne-of-the-drowned-king` | ~2:38 | C harmonic minor Omen and Phase One; 7/8 C phrygian Phase Two (4+4+6); 3/4 Eye; Enrage; D harmonic minor Final Phase; D major Fall | Celli and violas hocket the Phase One ostinato, changing shape and inversion every two to four bars. Celli, basses, timpani, a men's chant and trombone accents mark each group in 7/8. The Eye is chamber music for harp, solo winds, glockenspiel and a timpani heartbeat. The Enrage is a string sequence onto A. The Final Phase sets the motif against Phase One's violin counterline. The Fall ends on a Picardy third without percussion. |
| `orch2-05-evening-divertimento` | ~1:34 | G major A, A', E minor fugato B, retransition, A'', Coda | Classical validation study with no choir or cinematic percussion. A periodic theme passes from violins to flute, oboe and back. A fugato gives the subject, a tonal answer and a countersubject. A V7 pedal leads to a flute lead-in. The cadence is crisp. The hall is drier: wet 0.38, early 0.44. |
| `orch2-06-hearthlight` | ~2:21 | D lydian Intro, A, B, B2 (Bootstrap `1-hearthlight`); C dissolves Bm - F#m - E - D sus2 | Divided strings bloom one desk at a time on D, then E major over the D pedal. The glass arpeggio is on harp, with a glockenspiel echo a dotted quaver behind its peaks. The solo horn foreshadows the tune low. The long-note tune goes to oboe, then flute. Violins and flute reprise it over a horn counterline with a soft timpani and cymbal swell. Tremolo violins, bells and harp rolls thin to nothing. |
| `orch2-07-max-q` | ~2:10 | E minor A, B, B2, C, D (Bootstrap `3-max-q`); E major E | Spiccato violas replace the saw arpeggio. Celli quavers and pizzicato basses replace the synth bass, and horns hold the pad. Trumpets carry the climb a step a bar (G A B, C D D#) over a horn, trombone and tuba chorale, a bass-drum heartbeat and a timpani roll onto B major. D puts the line an octave up in trumpets, violins and flute, with spiccato second violins. E drops the engines for high divided strings, flute and harp in E major. |
| `orch2-08-iron-and-apogee` | ~2:24 | C dorian 6/8 I, A, B, A2, C (Bootstrap `10-iron-and-apogee`); C major D (MECO) and E | A bowed cello drone, the cittern figure on harp and a solitary low horn call. The theme goes to solo horn, then clarinet with violas, over a cello counterline. Timpani and bass drum play the forge pattern. The men's choir answers the horn. B unites the line in celli, violas and low horns over Ab - Bb - F - G. Max-Q climbs into C major with trumpets, both choirs and spiccato telemetry. MECO drops every drum for D major over a C pedal, with harp harmonics, glockenspiel and solo flute. A hushed choral benediction ends it. |
| `orch2-09-the-small-blue-window` | ~2:05 | F lydian Glass, Home, Distance, Shadow (Bb, Bbm), Return, After (Bootstrap `boot2-14-the-small-blue-window`) | Two harps play the felt piano's hands, and glockenspiel and bells play the glass. The distant flute traces the curve of home. Chalumeau clarinet and bassoon breathe where the choir pad was. A hushed horn takes the Shadow line. Pizzicato celli play the old harp drops in Return. Rubato breaths throughout. |
| `orch2-10-the-copper-flagon` | ~1:53 | D mixolydian 6/8 jig: Intro, A A, B B, B minor middle, A major turn, A B A, tag | Original tavern dance. Fiddle-like violins (bowed long notes, spiccato quavers) and flute on the tune. Oboe and clarinet trade the high part. The harp strums like a lute over pizzicato low strings and staccato bassoon. Very soft bass-drum and timpani taps act as the hand drum. No brass, choir or crashes. Drier wooden-inn hall: size 0.70, wet 0.26, early 0.50, damp 6400 Hz. |
| `orch2-11-the-ember-and-lute` | ~2:12 | 3/4 waltz: D dorian Intro and A, F major refrain B, D dorian A2 and Coda | Original fireside ballad. The harp plays a lute waltz (low root and broken chord). Flute and chalumeau clarinet trade the tune, and the oboe adds rustic answers. A soft solo horn sings the refrain with the clarinet a third above. Pizzicato celli and bowed viola drones sit underneath. Glockenspiel embers sound on the cadences. The coda slows to a D minor add9. Same wooden-inn hall: size 0.72, wet 0.28, early 0.52, damp 6300 Hz. |
| `orch2-12-first-touchdown` | ~2:44 | 4/4: A minor Deorbit, Braking, Terminal; C lydian Contact; A major Horizon, Footprint (paired with `boot2-15`) | Powered descent and first sunrise on a distant world. A leap-and-brake fifth motif (A–E–D–C–B) opens on glockenspiel and chalumeau clarinet, drives through 3+3+2 spiccato violas and celli into octave violins and full brass, cuts to silence for Contact Light (solo oboe, harp, low horn on F major), then blooms in A major with octave violins, horns, flute counterline and distant choir before resting on an open ninth. |
| `orch2-13-solar-sail` | ~2:41 | 3/4: Eb major Unfurl, Catch; C minor / Ab lydian Drift; Db→Eb Perihelion; Eb Starlight (paired with `boot2-16`) | Celestial barcarolle built on an opening three-note motif (Bb–Eb–F). Harp, solo flute and tremolo violins unfurl the sail; flute and oboe trade over harp and pizzicato celli; Drift inverts the motif into chalumeau clarinet, solo horn and glockenspiel; Perihelion swells through Db into Eb with octave violins, horn counterline, flute, harp and distant choir; Starlight dissolves onto an Eb add9. |
| `orch2-20-race-the-aurora` | ~3:39 | 12/8: B minor Frost, Ride, Chase; D major Lights, Ice; B minor Gather; E major Aurora, Home | Original winter ride, a sleigh racing the northern lights. A galloping long-short climb (F#-B-C#-D-F#) passes from clarinet to violins over spiccato hoofbeats in violas and celli. Violins float a slow leaping tune (D-A-G-F#-E) over the same gallop. The ride stops on still ice for a solo fiddle, harp and a far horn, returns a desk at a time, and breaks into E major with the trumpets' Ride on top of the Lights. A glockenspiel has the last quiet word before a rung final chord. |

## Writing a score

* Set `bpm = 96` and `beat = 4` for four steps per beat. A section can override
  either value. Each token in `tempo = "100/98/96/92 - 88+60"` covers a bar.
  The last anchor adds a 60 ms breath before the new tempo.
* Use `[perform]` with `lookahead = true` for a 120 ms scheduling lead-in
  and recorded onset compensation. `human = 1.0` enables correlated timing and
  modest accents. `5:<2` pushes a note by two tenths of a step, `5:>3` delays
  by three tenths, and `5:t-18` advances by 18 ms. Early offsets are limited
  by available lead-in.
* `phrase = 0.8` in `[perform]` shapes each line the way players do: an arch over the phrase, a
  swell in a long note, a little more on high notes and strong beats, a taper at the end. A beat of rest
  ends a phrase, and a shorter one is a breath that the note before it settles into. `vibrato = true` gives long flute, oboe, bassoon, trumpet and trombone notes their
  recorded vibrato. `@vib` and `@nv` choose by hand and stay on until the next articulation.
* A held note loops until its gate and then plays the ending the player recorded, joined in phase.
  The choirs have no recorded ending and die away over about 0.7 s.
* Try `1:@spic:e4 3 5 8:@sus - -:e7 7:@leg 6`. Articulations and dynamics
  carry through unmarked notes until the next section. The track's `art`
  overrides the instrument's `default_art` at section start.
* `1+3+5'` plays simultaneous degrees. `1_2_3 -` divides two steps into
  three equal intervals. A dot damps a ringing instrument as a hand would, in 0.5 to 1.5 s.
* See the generated `samples/orch2/COVERAGE.md` for each patch's recorded
  articulations, MIDI range, layer counts and real alternate counts.
  `o2_horn_solo` and `o2_horns` share the horn recordings. The upper choir
  uses female voices and the lower choir uses male voices. Marcato and
  sforzando use accented sustains. Legato uses a scripted crossfade.
  Sources have uneven sampling intervals. Neighbour alternates use recordings
  within two semitones when available. Section players never share a recording:
  where there are too few, fewer players sound. A section plays all straight or all with vibrato.
* The optional `[hall]` table enables seat reflections, six section buses
  and a mono send to a stereo convolution return. Use `bus` on a track to
  override seat routing with strings, winds, brass, choir, perc or aux.
  The measured tail uses the recording's own decay. `reverb_s` controls
  procedural decay. See the benchmark for the complete settings.

QA measures the levelled render before PCM dither, with a fourfold interpolated
true-peak estimate. The limiter reading is maximum engine gain reduction before
offline levelling. The twelfths describe equal time spans including the tail.

## Source credits

* Versilian Studios, VSCO 2 Community Edition, CC0.
* Mattias Westlund, Sonatina Symphonic Orchestra, CC Sampling Plus 1.0.
  Used for choir and chimes.
* Bogdan Ioan Bacila and Hyunkook Lee, University of Huddersfield, 360 BRIR
  and FOA impulse-response database, C6m, CC BY 4.0. Converted from AmbiX
  to stereo, trimmed, filtered, normalized and faded.

See `samples/orch2/LICENSES.md` for exact revisions and licence links.
Keep the combined pack local. The upstream sources have different licences.

