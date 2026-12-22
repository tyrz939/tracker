# Composer Iteration Loop

Follow this loop to write moving, technically clean pieces in **1–2 passes** instead of blind trial-and-error.

## Step 1 — Brief & Intent (2 minutes)
Fill out `compose/templates/brief.md` (in your notes or as header comments in the `.toml`):
- **One-sentence emotional claim:** what the listener should feel and remember.
- **Primary motif** (3–7 notes) + **2 exemplar sections** from `compose/EXEMPLARS.md`.
- **Per-section `# intent:` header lines** directly in the `.toml` file:
  ```toml
  # intent: Intro   lead=fl       energy=2 tension=2 withhold=tpt,choir,cymbals
  # intent: Mid     lead=ob,hn    energy=4 tension=7 withhold=choir,cymbals
  # intent: Climax  lead=vln1,tpt energy=9 tension=5
  # intent: Coda    lead=cl       energy=2 tension=1 withhold=perc,tpt
  ```
- Load `compose/CORE.md`, `compose/TASTE.md`, `compose/cards/o2.md` (for `orch2`), and **one** genre guide from `compose/feel/`.

## Step 2 — Short Score First (3 tracks only)
Draft the piece in `drafts/<name>.toml` with **only 3 tracks**:
1. Principal melody / motif handoffs
2. Bass line (roots, inversions, walking motion)
3. Inner harmonic guide (2–3 moving voices, not block triads)

Verify with:
```powershell
.\target\release\tracker.exe score --file drafts\piece.toml
.\target\release\tracker.exe render --file drafts\piece.toml target\sketch.wav --allow-fallback
```
If the melody, bass motion, and emotional arc do not work on 3 tracks, adding 16 tracks will only hide the problem.

## Step 3 — Orchestrate Section by Section (Climax First)
Expand into the full ensemble, starting with the **climax / loudest section** so every quieter section scales naturally below it:
- Assign distinct roles (`vln1`, `vln2`, `vla`, `vc`, `cb`, winds, brass, perc) and real rests.
- Run `score`, `roll`, and `lint` as you build:
  ```powershell
  .\target\release\tracker.exe lint --file drafts\piece.toml --seeds 1,2,3
  .\target\release\tracker.exe roll --file drafts\piece.toml
  ```
- Audition a single section or transition with full hall/articulation context:
  ```powershell
  .\target\release\tracker.exe render --file drafts\piece.toml target\clip.wav --section Climax --bars 1-4
  ```

## Step 4 — Full Review Dashboard (Single Command)
Run the unified dashboard against the real baked samples (NO `--allow-fallback`):
```powershell
.\target\release\tracker.exe review --file drafts\piece.toml
```
Inspect all four sections of the report:
1. **`lint`:** zero `ERR`, zero unintended `SAMPLE_SPARSE` / `LOW_INTERVAL` / `WIND_BREATH`.
2. **`roll`:** check visual breathing room, handoffs, and that the climax stands out visually.
3. **`qa --sections` + Intent arc check:** verify per-section LUFS arc, spectral balance (watch `120–500 Hz` > 65% mud), limiter GR (`<= 0.5 dB`, ideally `0.00 dB`), and that every declared `lead` sits near the top while `withhold` tracks stay silent.
4. **`balance`:** confirm no track is accidentally silent or overpowering the foreground in any section.

## Step 5 — Focused Critique & Revision (Max 3 Changes per Pass)
Answer five questions citing numbers from `review`:
1. What is the single most memorable musical gesture?
2. Where does the piece lose direction or sit flat?
3. Is the foreground clear in *every* section (`balance` / `Top-3`)?
4. Is the emotional peak earned by contrast and withdrawal?
5. Which technical issue (`lint`, `120–500 Hz` thickness, sparse horn note, tail length) most affects a listener?

Pick the **top 3 highest-impact fixes**, apply them, and re-run `review`.

## Step 6 — Stop Condition & Graduation
- **Stop after 2 revision passes** unless a hard error or clear intent-vs-metric contradiction remains. Do not endlessly micro-tweak numbers without human ears.
- When ready to ship: move into `data/orch2/` (or target bank), add to `ORCH2_SONGS` in `src/engine.rs`, rebuild (`CARGO_HOME=target\ch`, `--frozen --offline --release`), run `check --strict`, render final WAV, and record the user's actual listening verdict in `compose/TASTE.md`.
