# Musical Craft: Emotion, Pacing, Voice Leading & Masking

Focused decisions and their acoustic consequences—grounded in RT.

## 1. Emotion Mechanisms (Treat as Hypotheses to Audition)

| Desired feeling | Concrete mechanism | Common LLM failure |
|---|---|---|
| **Longing** | Repeated upward reach, delayed resolution, suspended upper voice (9th/4th resolving down by step) | Resolving every 2-bar phrase cleanly onto the tonic |
| **Vulnerability** | Exposed solo voice, audible rests (`+80`–`+160` ms breaths), fragile register, sparse `@pizz`/harp | Filling every rest with warm string pads |
| **Awe / Wonder** | Establish a narrow/quiet register first, then open high + low octaves together over stable Lydian/major harmony | Starting the piece with the full orchestra |
| **Dread** | Persistent low pedal, irregular recurrence (7/8, 5/4), creeping semitone/Phrygian `b2`, silent percussion until needed | Nonstop `ff` low brass and timpani from bar 1 |
| **Relief** | Resolve an established harmonic instability *while* subtracting rhythmic pressure (e.g., `orch2-07` D -> E, `orch2-08` MECO) | Merely switching from minor to major at the same density |
| **Triumph** | Return a motif the listener *already knows* with broader rhythm, wider register, and brass/choir weight | Inventing an unrelated fanfare melody for the finale |
| **Nostalgia** | Reharmonize a familiar theme (e.g. `IV -> iv` or `I -> bVI`) or move it to solo horn / chalumeau clarinet | Generic slow arpeggios with no motif |
| **Devastation** | Pull away an expected climax; leave an earlier motif fragment unanswered over a decaying hall tail | Pushing volume and track count higher indefinitely |

## 2. Multidimensional Tension Curves (Why Withdrawal Works)

Tension is **not** loudness. Track four independent dimensions across sections:

| Section | Harmonic tension | Rhythmic pressure | Density | Register | Musical job |
|---|---:|---:|---:|---|---|
| Opening | 2 | 1 | 1–2 | Narrow | Establish colour & motif |
| Statement | 3 | 3 | 3–4 | Middle | Build recognition |
| Development | 6 | 5–6 | 5–6 | Expanding | Raise stakes, vary accompaniment |
| **Withdrawal** | **7** | **1** | **2** | **Exposed** | **Delay payoff; tension high, volume low!** |
| Arrival / Return | 3–4 | 7–8 | 8–9 | Wide (low + high) | Deliver earned catharsis |
| Aftermath / Coda | 1 | 1 | 1–2 | Contracting | Let the hall carry the resolution |

Notice **Withdrawal** (like *Eye* in `orch2-04` or *Cloister* in `orch2-03`): harmonic uncertainty peaks while rhythmic density collapses. That contrast is what makes the subsequent tutti feel huge without clipping the limiter.

## 3. Horizontal Voice Leading (Worked 4-Voice Example)

Write inner string/brass lines horizontally so voices hold common tones and move by step, rather than jumping block triads in parallel:

| Progression (C major) | Bass (`vc`/`cb`) | Lower inner (`vla`) | Upper inner (`vln2`) | Melody (`vln1`) | Why it breathes |
|---|---|---|---|---|---|
| `I` (C) | C3 | G3 | E4 | C5 | Open base, clear third above |
| `vi` (Am) | A2 | A3 | E4 *(hold)* | C5 *(hold)* | Two common tones; bass steps down |
| `IV` (F) | F2 | A3 *(hold)* | F4 *(step up)* | C5 *(hold)* | Smooth rise in inner voice |
| `V` (G) | G2 | G3 *(step down)* | D4 | B4 *(step down)* | Contrary motion against bass |
| `I` (C) | C3 | G3 *(hold)* | E4 *(step up)* | C5 *(resolve)* | Clean authentic arrival |

In RT: realize each column on its own `kind = "melody"` track (or paired divisi `1+3` on `vla`/`vln2`), NOT one `kind = "chord"` track.

## 4. Orchestral Masking & Balance Quick Rules
- **120–500 Hz congestion zone:** celli, violas, horns, low harp chords, and chalumeau clarinet all live here. Never let more than two of them play busy sustained material in this band at once; check `qa --sections` (`Mid%` should generally stay `<= 62%` unless intentionally warm/dark).
- **Solo woodwinds vs. strings:** flute below C5 and clarinet in soft passages vanish under `e4+` bowed strings. Either thin strings to `@pizz`/rests, separate by an octave, or answer in the melody's breaths.
- **Brass `drive`:** `o2_horns`, `o2_trumpets`, `o2_trombones`, and `o2_tuba` engage asymmetric brass saturation above `e5`. Keep routine accompaniment at `e3–e4` so `e6–e7` genuinely transforms timbre at peaks.
- **Choir placement:** `o2_choir` and `o2_choir_men` are 1-layer baked stereo samples. Keep `vel` around `0.45–0.58` and enter on sustained vowels during structural arrivals or dark omens.
