# RT Repertoire Exemplar Index

Generated from `data/` by `tools/gen_exemplars.py`. Study these passing scores with
`tracker score SONG SEC --bars 1-4` and `tracker roll SONG` before inventing patterns from scratch.

## Technique -> Exemplar Map

| Technique | Song | Sections | What to study |
|---|---|---|---|
| Exposed acoustic zone pacing & rests | `orch2-02-the-windward-vale` | Mist, Vale, Answer | Long quiet breathing room, solo flute/horn/oboe handoffs, one earned C major tutti (Vista). |
| Hocketed string ostinato & irregular 7/8 | `orch2-04-throne-of-the-drowned-king` | PhaseOne, PhaseTwo | Violas/celli trade changing spiccato shapes; 7/8 grouped 4+4+6 with distinct orchestral gestures. |
| Dramatic withdrawal (tension up, volume down) | `orch2-04-throne-of-the-drowned-king` | PhaseTwo -> Eye | Strips full raid orchestra down to chamber harp, solo winds, glockenspiel & heartbeat timpani. |
| Pure classical chamber counterpoint & fugato | `orch2-05-evening-divertimento` | A, A2, B, Retrans | Periodic G major theme, E minor 3-voice fugato, flute run lead-in, drier chamber hall (wet 0.38). |
| Ceremonial brass processional & Cloister contrast | `orch2-03-the-high-bastion` | Herald, March, Cloister | Antiphonal trumpets/horns + bells; lyrical Eb oboe/chalumeau clarinet contrast; plagal Coda. |
| Synth-to-orchestra translation (Lydian bloom) | `orch2-06-hearthlight` | Intro, A, B2 | Bootstrap `1-hearthlight` glass echo translated into harp + dotted-eighth glockenspiel; desk-by-desk string bloom. |
| Ascent climb -> sudden weightless release (MECO) | `orch2-07-max-q` | C, D -> E | Stepwise brass chorale over spiccato engine, then total rhythmic subtraction into E major strings/flute. |
| Dwarf 6/8 forge build -> weightless Lydian benediction | `orch2-08-iron-and-apogee` | I, B, C -> D, E | Carries `10-iron-and-apogee` cittern/horn/choir themes directly into real samples; zero sparse notes. |
| Intimate cosmic rubato & twin-harp texture | `orch2-09-the-small-blue-window` | Glass, Shadow, Return | Two harps replace felt piano hands; hushed horn on Bb->Bbm Shadow; `+N` ms breaths throughout. |
| Lively 6/8 wooden-inn tavern jig | `orch2-10-the-copper-flagon` | A, B, Mid, Tag | D mixolydian fiddle-style violins (`@sus`/`@spic`), lute-harp `1_3_5` strums, pizz bass, drier inn hall (wet 0.26). |
| Cozy 3/4 fireside waltz | `orch2-11-the-ember-and-lute` | Intro, A, B, Coda | D dorian <-> F major harp waltz, chalumeau clarinet + flute + soft horn refrain, glockenspiel embers. |
| Cross-genre motif unity (Kindle motif) | `data/sketch/*` | All 10 sketch pieces | Same 5-note motif (`5, 1 2 5 - 3`) transformed across space FM, dwarf work song, cracktro, and ballad. |

## Paired Arrangement Studies (A/B in this repo)

| Original | Re-orchestration | Lesson |
|---|---|---|
| `orch-01..04` (procedural `ens` + FDN `[stage]`) | `orch2-01..04` (sampled `o2_*` + Huddersfield `[hall]`) | Compare static wavetable/pad writing against real independent string/wind/brass parts. |
| `1-hearthlight`, `3-max-q`, `10-iron-and-apogee`, `14-the-small-blue-window` | `orch2-06..09` | Study how synth arpeggios, dotted echoes, and pads translate into acoustic articulations and harp/glock gestures. |

## RT Orchestra v2 (`data/orch2`) (14 songs)

| Song | Key / Mode | Tracks | Sections |
|---|---|---:|---|
| `orch2-00-throne-bench` | C harmonic | 19 | Omen, PhaseOne, Eye, Climax |
| `orch2-01-the-long-road-home` | D major | 17 | Dawn, Road, Turn, Ascent, Banner, North, Home |
| `orch2-02-the-windward-vale` | A major | 18 | Mist, Vale, Answer, Rise, Vista, Settle |
| `orch2-03-the-high-bastion` | Bb major | 19 | Herald, March, Procession, Cloister, Lift, Finale, Coda |
| `orch2-04-throne-of-the-drowned-king` | C harmonic | 21 | Omen, PhaseOne, PhaseTwo, Eye, Enrage, FinalPhase, Fall |
| `orch2-05-evening-divertimento` | G major | 10 | A, A2, B, Retrans, A3, Coda |
| `orch2-06-hearthlight` | D lydian | 16 | I, A, B, B2, C |
| `orch2-07-max-q` | E minor | 18 | A, B, B2, C, D, E |
| `orch2-08-iron-and-apogee` | C dorian | 22 | I, A, B, A2, C, D, E |
| `orch2-09-the-small-blue-window` | F lydian | 13 | Glass, Home, Distance, Shadow, Return, After |
| `orch2-10-the-copper-flagon` | D mixolydian | 12 | Intro, A, A2, B, B2, M, Turn, A3... |
| `orch2-11-the-ember-and-lute` | D dorian | 12 | Intro, A, B, A2, Coda |
| `orch2-12-first-touchdown` | A minor | 20 | Deorbit, Braking, Terminal, Contact, Horizon, Footprint |
| `orch2-13-solar-sail` | Eb major | 18 | Unfurl, Catch, Drift, Perihelion, Starlight |

## Project Bootstrap v2 Tuned (`data/boot2`) (16 songs)

| Song | Key / Mode | Tracks | Sections |
|---|---|---:|---|
| `boot2-01-hearthlight` | D lydian | 9 | I, A, B, C |
| `boot2-02-assembly-hall` | A dorian | 8 | A, B, C, D |
| `boot2-03-max-q` | E minor | 7 | A, B, C, D, E |
| `boot2-04-terminator` | F lydian | 8 | S, A, B, C |
| `boot2-05-lantern` | B phrygian | 7 | S, A, W, E |
| `boot2-06-outpost` | G mixolydian | 7 | I, A, B, C |
| `boot2-07-transfer-window` | E major | 6 | A, B, C, D |
| `boot2-08-long-coast` | D dorian | 8 | A, B, C, D, E |
| `boot2-09-night-side` | C minor | 7 | S, A, B, Z |
| `boot2-10-iron-and-apogee` | C dorian | 12 | I, A, B, C, D, E |
| `boot2-11-foundry-shift` | G minor | 12 | I, A, B, C, D, E |
| `boot2-12-ratchet-seven` | D dorian | 10 | Wind, Teeth, Spring, Bridge, Flywheel, Stop |
| `boot2-13-gravity-turn` | C minor | 11 | Ignition, Roll, Pitch, Cut, Burn, Horizon, Coast |
| `boot2-14-the-small-blue-window` | F lydian | 9 | Glass, Home, Distance, Shadow, Return, After |
| `boot2-15-first-touchdown` | A minor | 18 | Deorbit, Braking, Terminal, Contact, Horizon, Footprint |
| `boot2-16-solar-sail` | Eb major | 14 | Unfurl, Catch, Drift, Perihelion, Starlight |

## Procedural Orchestra v1 (`data/orch`) (4 songs)

| Song | Key / Mode | Tracks | Sections |
|---|---|---:|---|
| `orch-01-the-long-road-home` | D major | 21 | Dawn, Road, Ascent, Banner, North, Home |
| `orch-02-the-windward-vale` | A major | 18 | Mist, Vale, Answer, Rise, Vista, Settle |
| `orch-03-the-high-bastion` | Bb major | 20 | Herald, March, Procession, Cloister, Lift, Finale, Coda |
| `orch-04-throne-of-the-drowned-king` | C harmonic | 20 | Omen, PhaseOne, PhaseTwo, Eye, Enrage, FinalPhase, Fall |

## Project Bootstrap (`data/music`) (14 songs)

| Song | Key / Mode | Tracks | Sections |
|---|---|---:|---|
| `hearthlight` | D lydian | 7 | I, A, B, C |
| `iron-and-apogee` | C dorian | 12 | I, A, B, C, D, E |
| `foundry-shift` | G minor | 12 | I, A, B, C, D, E |
| `ratchet-seven` | D dorian | 10 | Wind, Teeth, Spring, Bridge, Flywheel, Stop |
| `gravity-turn` | C minor | 11 | Ignition, Roll, Pitch, Cut, Burn, Horizon, Coast |
| `the-small-blue-window` | F lydian | 9 | Glass, Home, Distance, Shadow, Return, After |
| `assembly-hall` | A dorian | 8 | A, B, C, D |
| `max-q` | E minor | 7 | A, B, C, D, E |
| `terminator` | F lydian | 8 | S, A, B, C |
| `lantern` | B phrygian | 7 | S, A, W, E |
| `outpost` | G mixolydian | 7 | I, A, B, C |
| `transfer-window` | E major | 6 | A, B, C, D |
| `long-coast` | D dorian | 8 | A, B, C, D, E |
| `night-side` | C minor | 7 | S, A, B |

## Sketchbook (`data/sketch`) (10 songs)

| Song | Key / Mode | Tracks | Sections |
|---|---|---:|---|
| `demo-01-cracktro` | A minor | 8 | I, A, B, K, A2, E |
| `demo-02-chip-arpeggio` | C major | 7 | I, A, B, A2, E |
| `demo-03-part-two` | E dorian | 8 | I, A, B, A2, O |
| `dwarf-01-forge-work-song` | D dorian | 9 | I, A, B, A2, E |
| `dwarf-02-mountain-hearth` | G major | 7 | I, A, B, A2, C |
| `space-01-orbit-sunrise` | D major | 8 | I, A, B, C, O |
| `space-02-lonely-relay` | B minor | 6 | I, A, B, A2, O |
| `space-03-reentry` | E phrygian | 11 | I, A, B, C, D |
| `synth-01-night-shift-ballad` | Eb major | 5 | I, A, B, A2, C |
| `synth-02-launch-anthem` | A major | 14 | I, A, B, A2, T |

## Classic RT (`data/songs`) (11 songs)

| Song | Key / Mode | Tracks | Sections |
|---|---|---:|---|
| `demo-1` | C major | 5 | I, A, B, C |
| `demo-2` | D harmonic | 6 | A, B |
| `demo-3` | A minor | 6 | A, B |
| `demo-4` | F lydian | 5 | A, B |
| `jane-1` | D minor | 5 | I, A, A2, B, B2 |
| `jane-2` | G major | 5 | I, A, B, R |
| `jane-3` | E minor | 5 | N1, N2, S |
| `jane-4` | F major | 5 | A, B, R |
| `jane-5` | E lydian | 5 | I, D, N |
| `jane-6` | D minor | 5 | A, B, E |
| `jane-7` | D minor | 8 | A, B, C |
