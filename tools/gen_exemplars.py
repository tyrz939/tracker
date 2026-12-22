#!/usr/bin/env python3
"""Generates compose/EXEMPLARS.md indexing the shipped repertoire by technique, genre, and paired arrangements."""

from __future__ import annotations

import json
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT_MD = ROOT / "compose" / "EXEMPLARS.md"

CURATED_LESSONS: list[tuple[str, str, str, str]] = [
    ("Exposed acoustic zone pacing & rests", "orch2-02-the-windward-vale", "Mist, Vale, Answer", "Long quiet breathing room, solo flute/horn/oboe handoffs, one earned C major tutti (Vista)."),
    ("Hocketed string ostinato & irregular 7/8", "orch2-04-throne-of-the-drowned-king", "PhaseOne, PhaseTwo", "Violas/celli trade changing spiccato shapes; 7/8 grouped 4+4+6 with distinct orchestral gestures."),
    ("Dramatic withdrawal (tension up, volume down)", "orch2-04-throne-of-the-drowned-king", "PhaseTwo -> Eye", "Strips full raid orchestra down to chamber harp, solo winds, glockenspiel & heartbeat timpani."),
    ("Pure classical chamber counterpoint & fugato", "orch2-05-evening-divertimento", "A, A2, B, Retrans", "Periodic G major theme, E minor 3-voice fugato, flute run lead-in, drier chamber hall (wet 0.38)."),
    ("Ceremonial brass processional & Cloister contrast", "orch2-03-the-high-bastion", "Herald, March, Cloister", "Antiphonal trumpets/horns + bells; lyrical Eb oboe/chalumeau clarinet contrast; plagal Coda."),
    ("Synth-to-orchestra translation (Lydian bloom)", "orch2-06-hearthlight", "Intro, A, B2", "Bootstrap `1-hearthlight` glass echo translated into harp + dotted-eighth glockenspiel; desk-by-desk string bloom."),
    ("Ascent climb -> sudden weightless release (MECO)", "orch2-07-max-q", "C, D -> E", "Stepwise brass chorale over spiccato engine, then total rhythmic subtraction into E major strings/flute."),
    ("Dwarf 6/8 forge build -> weightless Lydian benediction", "orch2-08-iron-and-apogee", "I, B, C -> D, E", "Carries `10-iron-and-apogee` cittern/horn/choir themes directly into real samples; zero sparse notes."),
    ("Intimate cosmic rubato & twin-harp texture", "orch2-09-the-small-blue-window", "Glass, Shadow, Return", "Two harps replace felt piano hands; hushed horn on Bb->Bbm Shadow; `+N` ms breaths throughout."),
    ("Lively 6/8 wooden-inn tavern jig", "orch2-10-the-copper-flagon", "A, B, Mid, Tag", "D mixolydian fiddle-style violins (`@sus`/`@spic`), lute-harp `1_3_5` strums, pizz bass, drier inn hall (wet 0.26)."),
    ("Cozy 3/4 fireside waltz", "orch2-11-the-ember-and-lute", "Intro, A, B, Coda", "D dorian <-> F major harp waltz, chalumeau clarinet + flute + soft horn refrain, glockenspiel embers."),
    ("Cross-genre motif unity (Kindle motif)", "data/sketch/*", "All 10 sketch pieces", "Same 5-note motif (`5, 1 2 5 - 3`) transformed across space FM, dwarf work song, cracktro, and ballad."),
]

PAIRED_EXPERIMENTS: list[tuple[str, str, str]] = [
    ("`orch-01..04` (procedural `ens` + FDN `[stage]`)", "`orch2-01..04` (sampled `o2_*` + Huddersfield `[hall]`)", "Compare static wavetable/pad writing against real independent string/wind/brass parts."),
    ("`1-hearthlight`, `3-max-q`, `10-iron-and-apogee`, `boot2-14-the-small-blue-window`", "`orch2-06..09`", "Study how synth arpeggios, dotted echoes, and pads translate into acoustic articulations and harp/glock gestures."),
]


def load_song_summary(path: Path) -> dict | None:
    try:
        if path.suffix == ".toml":
            d = tomllib.loads(path.read_text(encoding="utf-8"))
        elif path.suffix == ".json":
            d = json.loads(path.read_text(encoding="utf-8"))
        else:
            return None
    except Exception:
        return None
    secs = d.get("sections", {})
    sec_list = list(secs.keys()) if isinstance(secs, dict) else []
    return {
        "name": d.get("name", path.stem),
        "key": d.get("key", "?"),
        "mode": d.get("mode", "?"),
        "bpm": d.get("bpm", ""),
        "bar": d.get("bar", ""),
        "tracks": len(d.get("tracks", [])),
        "sections": ", ".join(sec_list[:8]) + ("..." if len(sec_list) > 8 else ""),
        "mood": d.get("mood", ""),
    }


def main() -> None:
    lines = [
        "# RT Repertoire Exemplar Index",
        "",
        "Generated from `data/` by `tools/gen_exemplars.py`. Study these passing scores with",
        "`tracker score SONG SEC --bars 1-4` and `tracker roll SONG` before inventing patterns from scratch.",
        "",
        "## Technique -> Exemplar Map",
        "",
        "| Technique | Song | Sections | What to study |",
        "|---|---|---|---|",
    ]
    for tech, song, secs, note in CURATED_LESSONS:
        lines.append(f"| {tech} | `{song}` | {secs} | {note} |")

    lines += [
        "",
        "## Paired Arrangement Studies (A/B in this repo)",
        "",
        "| Original | Re-orchestration | Lesson |",
        "|---|---|---|",
    ]
    for a, b, note in PAIRED_EXPERIMENTS:
        lines.append(f"| {a} | {b} | {note} |")

    banks = [
        ("RT Orchestra v2 (`data/orch2`)", ROOT / "data" / "orch2"),
        ("Project Bootstrap v2 Tuned (`data/boot2`)", ROOT / "data" / "boot2"),
        ("Procedural Orchestra v1 (`data/orch`)", ROOT / "data" / "orch"),
        ("Project Bootstrap (`data/music`)", ROOT / "data" / "music"),
        ("Sketchbook (`data/sketch`)", ROOT / "data" / "sketch"),
        ("Classic RT (`data/songs`)", ROOT / "data" / "songs"),
    ]
    for title, directory in banks:
        if not directory.is_dir():
            continue
        files = sorted(
            p for p in directory.iterdir()
            if p.suffix in {".toml", ".json"} and p.name not in {"instruments.toml", "instruments.json"}
        )
        rows = [s for p in files if (s := load_song_summary(p))]
        lines += [
            "",
            f"## {title} ({len(rows)} songs)",
            "",
            "| Song | Key / Mode | Tracks | Sections |",
            "|---|---|---:|---|",
        ]
        for s in rows:
            lines.append(f"| `{s['name']}` | {s['key']} {s['mode']} | {s['tracks']} | {s['sections']} |")

    OUT_MD.parent.mkdir(parents=True, exist_ok=True)
    OUT_MD.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Wrote {OUT_MD} ({len(lines)} lines)")


if __name__ == "__main__":
    main()
