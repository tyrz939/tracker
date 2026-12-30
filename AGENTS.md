# RT Agent & Composer Guide

RT is a deterministic Rust degree-pattern tracker supporting classic FM/table/pluck/bell/drum,
6-op `dx` / `va` synths, procedural `ens` orchestra, and **RT Orchestra v2** (1,600+ real 48 kHz
recordings, articulations, divisi/runs, section buses, and Huddersfield concert-hall convolution).

## Build & Safety Rules
- **Zero new Cargo dependencies** without explicit user approval.
- **Cargo lock workaround on this machine:** set `CARGO_HOME=C:\Users\kille\Documents\GitHub\tracker\target\ch`
  and run `cargo` with `--frozen --offline --release`.
- **Legacy compatibility:** all 32 legacy songs (`jane-*`, `demo-1..4`, `data/music/*`, `data/sketch/*`)
  must remain byte-for-byte identical. Never alter existing RNG draw order or legacy DSP branches.
- **Pentium III build (`p3` feature, `docs/p3.md`):** anything that changes a sound for speed goes in `src/fast.rs`,
  `src/fastfx.rs` or behind `Engine::set_fast`, never in the plain path. A change to a voice or an effect must be
  made in both, and in `src/fx8010.rs` if it is an effect: `cargo test --no-default-features --features p3` compares them.
- **Draft without touching `src/engine.rs`:** pass `--file path/to/draft.toml` to any analysis/render command.
  (`--live` reloads `data/sketch`, `data/orch`, and `data/orch2` from disk; `data/music` stays embedded.)

## Composer CLI ("Ears" & Inspection)
Run with `.\target\release\tracker.exe` (add `--live` for disk banks or `--file draft.toml` for drafts):
- `score SONG [SEC] [--bars A-B]` — resolved absolute pitches (`D5`, `F#4`), articulations & dynamics per bar
- `roll SONG [SEC]` — compact ASCII orchestration timeline (bars song-wide; beats for one section)
- `lint SONG [--seeds 1,2,3]` — range/art errors, sparse-zone shifts (>2 st), low-interval mud, wind breaths, clashes
- `qa SONG --sections` — per-section LUFS, peak, limiter GR, 4-band spectrum, correlation, top-3 stems, `# intent:` check & abrupt endings
- `balance SONG` — single-pass `Track x Section` dB RMS matrix
- `review SONG` — one-command composer dashboard (`lint` + `roll` + `qa --sections` + `balance`)
- `render SONG out.wav [--section SEC] [--bars A-B] [--solo a,b] [--mute c]` — full-context render or audition clip
- `check --strict` — validates all songs and decodes every sample patch and IR

## Composing Session Doc Map (load ~3–4k tokens on demand, NOT everything)
1. Always start with `compose/CORE.md` (RT syntax traps, anti-median rules, spacing limits) + `compose/TASTE.md` (real listener feedback).
2. Follow `compose/LOOP.md` (Brief -> 3-track short score -> Section orchestration -> `review` -> max 3 fixes).
3. Load `compose/cards/o2.md` (generated instrument register cards & sparse gaps) when writing Orchestra v2.
4. Load **one** matching feel guide from `compose/feel/` + pick 1–2 references from `compose/EXEMPLARS.md`.
5. Use `compose/CRAFT.md` when shaping emotional arcs, withdrawal/climaxes, or 4-voice voice leading.
6. Copy `[hall]` settings from `compose/halls.toml` and starter files from `compose/templates/`.
