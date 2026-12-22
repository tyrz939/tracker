# Listener Taste & Ear-Feedback Log

**Strict provenance rule:** Only promote **explicit human-ear feedback** into *Confirmed Listener Preferences*.
Never promote an agent's own QA numbers or speculation to a confirmed preference—put unverified guesses under *Working Hypotheses* until the user listens.

---

## Confirmed Listener Preferences

### 2026-12-19 — Procedural v1 vs. Sampled v2 Realism Threshold
- **Source:** Explicit listener feedback
- **Songs compared:** `orch-01..04` (procedural `ens` + FDN `[stage]`) vs. `orch2-00-throne-bench` (real multisamples + Huddersfield `[hall]`)
- **Listener's words:**
  - On v1 `orch-01..04`: *"throne ones the best but still weak and all still sound 90s tracker tbh"*
  - On v2 `orch2-00-throne-bench`: *"that throne samples remarkable"*
- **Measured cause:** v1 used static single-cycle wavetables (`ens`) and shared 6-tap early reflections; v2 replaced them with 1,382 real 48 kHz recordings, real `@spic`/`@pizz`/`@trem`/`@roll` articulations, per-seat early reflections, 6 section buses, and the measured Huddersfield C6m concert-hall IR (LRA 14.4 LU, crest 19.9 dB, 0.00 dB limiter GR, >16 kHz −64.4 dB).
- **Scope:** All orchestral / fantasy / classical writing in RT.
- **Rule:** Default to **RT Orchestra v2 (`o2_*` + `[hall]` + `[perform]`)** for any orchestral, classical, or acoustic tavern request. The v1 songs `orch-01..04` left the tracker on 2026-12-23 at the listener's request (*"have the only orch tracks in the tracker the new ones too pls"*); `data/orch/instruments.toml` stays as the fallback for `o2_*`. Keep the legacy banks untouched for traditional tracker compatibility.

### 2026-12-19 — Desired Repertoire & Aesthetic Direction
- **Source:** Explicit listener requests across session
- **Scope:** Repertoire & tone
- **Preferences confirmed:**
  - World of Warcraft-caliber fantasy orchestral soundtrack (exploration zones, grand capitals, dark ruins/raid encounters) + genuine classical chamber capability.
  - Orchestral re-imaginings of key Project Bootstrap pieces (`hearthlight`, `max-q`, `iron-and-apogee`, `the-small-blue-window`).
  - Cozy, authentic fantasy tavern music (lively jig + warm fireside ballad).
  - Full backwards compatibility with RT's traditional tracker column workflow and legacy songs.

### 2026-12-23 — Notes and phrases must be let go, not cut
- **Source:** Explicit listener feedback
- **Song & section:** `orch2-12-first-touchdown`, and "a common theme in songs too"
- **Listener's words:** "it feels like lots of parts need maybe more roll off or the sound ends too abrupt?"
- **Measured cause:** every held note faded over the same 0.22 s and its recorded ending was thrown away; `.` damped harp, bells and timpani in 0.08 s. A violin line fell 16 dB in 0.3 s. The clarinet at 0:11 and the stops at 1:13, 1:39 and 2:31 each lost 9-10 dB in 0.2 s.
- **Scope:** All orchestral writing.
- **Rule:** Keep `phrase` and the recorded endings on. Taper phrase ends, stagger cut-offs, and keep something sounding under a stop. Check the `Endings` list in `review`. Do not swell into a rest or fade to `:e0`: in `orch2-12`, 30 held notes stopped at their loudest.

---

## Working Hypotheses (Awaiting Human Listen)

- **Softer endings in `orch2-00..13` (2026-12-23):** all 14 songs use `phrase = 0.8`, recorded vibrato and a wetter hall, with fades, breaths and last chords revised. Falls of 8 dB or more in 0.2 s went from 32 to 1 across the renders. Not heard yet. Ask about: whether the endings now sound natural, whether the hall is too wet, and the solo fiddle in `orch2-10`.
- **Composer Environment overhaul of `orch2-01..11` (2026-12-19):** All 11 pieces were audited and refined via `tracker review`, reducing lint warnings from 355 → 1 (zero errors), fixing buried leads (e.g. `01` Dawn flute, `03` Cloister oboe/violins, `04` Eye flute/oboe + PhaseTwo horns + FinalPhase trumpets, `07` viola arpeggio, `08` Max-Q brass), eliminating sparse horn/trombone/bassoon notes, and lifting `orch2-11` harp +1 octave (bringing 120–500 Hz mid band from 71.6% → 62.6%). All 11 re-rendered WAVs await human listening feedback before promoting any adjustments to confirmed preferences.
- **Sections to check specifically by ear:** `03` Cloister (mid 25%) and `04` Eye (high 71%) after raising the harp; `04` Fall (70% mid, intentionally warm/dark); `05` integrated loudness (−19.4 LUFS).

---

## Entry Template (Copy for Future Listening Sessions)

```markdown
### YYYY-MM-DD — <Short title>
- **Source:** Explicit listener feedback
- **Song & section:** `orch2-XX-...` — <Section, bars>
- **Listener's words:** "<exact quote>"
- **Measured cause:** <numbers from `tracker qa --sections` / `balance`>
- **Scope:** <e.g. tavern acoustics / battle brass / exposed winds>
- **Rule:** <concrete adjustment for future scores>
```
