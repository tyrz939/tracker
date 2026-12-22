#!/usr/bin/env python3
"""Generates compose/cards/o2.md directly from samples/orch2/pack.toml and data/orch2/instruments.toml."""

from __future__ import annotations

import statistics
import tomllib
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INST_TOML = ROOT / "data" / "orch2" / "instruments.toml"
PACK_TOML = ROOT / "samples" / "orch2" / "pack.toml"
OUT_MD = ROOT / "compose" / "cards" / "o2.md"

NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]

NOTES: dict[str, tuple[str, str]] = {
    "o2_violins": ("G3–E6 (sings best G4–C6)", "Carries upper lead & octaves; `@spic`/`@pizz`/`@trem` crisp."),
    "o2_violin_solo": ("G3–D7 (sings G4–E6)", "One fiddle with recorded vibrato. Exposed tunes, dances, and a leader over the section."),
    "o2_violas": ("C3–A5 (warmest G3–D5)", "Inner harmony, countermelody & hocketed `@spic` ostinati; bridges violins & celli."),
    "o2_celli": ("C2–E5 (rich C2–G4)", "Tenor melody, bass walk, or `@pizz`/`@spic` pulse; masks horns in 150–350 Hz if loud."),
    "o2_basses": ("E1–C4 (weight E1–G2)", "3 synthesized players; rest often, use `@pizz` for bounce, `@sus` for gravity. Wide intervals only."),
    "o2_flute": ("C4–C7 (sings above C5)", "`@stac` starts at G4 (67)! Below C5 is breathy/fragile and easily masked by strings."),
    "o2_oboe": ("Bb3–F6 (poignant C4–A5)", "Cuts cleanly through soft strings; avoid sustained `ff` doubling with flute in the same octave."),
    "o2_clarinet": ("D3–G6 (chalumeau D3–E4)", "Dark woody chalumeau register below E4; smooth lyrical middle E4–C6."),
    "o2_bassoon": ("Bb1–E5 (best C2–G4)", "Dry, woody bass & tenor; great staccato rhythmic bounce in tavern/chamber or reinforcing celli."),
    "o2_horn_solo": ("G1–G5 (rich F2–D4)", "Shares `horns` pack. Avoid exposed sustained notes in MIDI 63–71 (D#4–B4) sparse gap!"),
    "o2_horns": ("G1–G5 (rich F2–D4)", "3 players + brass `drive` above `e5`. Same MIDI 63–71 sparse gap as solo horn."),
    "o2_trumpets": ("Eb3–D6 (heroic G4–C6)", "2 players + `drive`; save for fanfares and climaxes. `@mute` adds tense bite."),
    "o2_trombones": ("G#1–G4 (warm C2–F4)", "2 players + `drive`; write open fifths/octaves below C3; `ff` blares."),
    "o2_tuba": ("Eb1–E4 (solid F1–G2)", "Foundation below trombones; keep sparse so low-end stays clear."),
    "o2_harp": ("D1–G7 (clear C3–C6)", "Ringing (`mode=ring`): damp with `.`! Watch 120–400 Hz buildup if bass chords sit below C3."),
    "o2_timpani": ("E2–G#3 (MIDI 40–56)", "Ringing: use `@roll` for crescendi and explicit `.` to damp. Strictly keep notes in 40–56."),
    "o2_gran_cassa": ("Unpitched (any key)", "Ringing concert bass drum; 7 velocity layers! Use `e2..e3` for heartbeat/hand-drum, `e6` for hits."),
    "o2_cymbals": ("Unpitched (any key)", "Ringing piatti + `@roll` swells; save crashes for 1–2 structural arrivals per piece."),
    "o2_bells": ("Bb2–D6 (best C4–C5)", "Tubular bells (Sonatina); ringing, 1 layer — keep modest `vel` for ceremonial punctuation."),
    "o2_glock": ("F5–D8 (sparkle C6–C7)", "Ringing; sits above the orchestra without muddying midrange. Use sparingly."),
    "o2_choir": ("F4–D6 (female, 1 layer)", "Sonatina baked stereo image; keep `vel <= 0.58` and save for late/climactic swells."),
    "o2_choir_men": ("F2–G#4 (male, 1 layer)", "Sonatina baked stereo image; deep chants & dark pads, keep `vel <= 0.60`."),
}


def midi_name(m: int) -> str:
    return f"{NAMES[m % 12]}{m // 12 - 1}"


def main() -> None:
    inst_data = tomllib.loads(INST_TOML.read_text(encoding="utf-8"))
    pack_data = tomllib.loads(PACK_TOML.read_text(encoding="utf-8")) if PACK_TOML.is_file() else {"zone": []}

    by_id_art: dict[tuple[str, str], list[dict]] = defaultdict(list)
    for z in pack_data.get("zone", []):
        if not z.get("release", False):
            by_id_art[(z["id"], z["art"])].append(z)

    lines = [
        "# RT Orchestra v2 Instrument Register Cards",
        "",
        "Generated from `data/orch2/instruments.toml` and `samples/orch2/pack.toml` by `tools/gen_cards.py`.",
        "Always check **Sparse keys (>2 st shift)** before writing exposed melodies.",
        "",
        "> Remember: `@leg`, `@marc`, `@sfz` and `@nv` map onto `@sus` recordings (scripted crossfade / shaped attack / no vibrato).",
        "> Ringing instruments (`o2_harp`, `o2_timpani`, `o2_gran_cassa`, `o2_cymbals`, `o2_bells`, `o2_glock`) ring until damped by `.`.",
        "",
    ]

    for inst in inst_data.get("instrument", []):
        name = inst["name"]
        spec = inst.get("sample", {})
        pid = spec.get("id", "")
        lo, hi = spec.get("range", [0, 127])
        players = spec.get("players", 1)
        drive = spec.get("drive", 0.0)
        arts = spec.get("arts", [])
        sweet, tip = NOTES.get(name, (f"{midi_name(lo)}–{midi_name(hi)}", ""))

        lines.append(f"## `{name}` (pack `{pid}`, players={players}, drive={drive:.2f})")
        lines.append(f"- **Playable range:** {midi_name(lo)}–{midi_name(hi)} (MIDI {lo}–{hi}) | **Sweet spot:** {sweet}")
        if tip:
            lines.append(f"- **Craft:** {tip}")

        art_rows = []
        sparse_notes = []
        for art in arts:
            zones = by_id_art.get((pid, art), [])
            if not zones:
                continue
            alo = min(z["lo"] for z in zones)
            ahi = max(z["hi"] for z in zones)
            layers_by_root: dict[int, set[int]] = defaultdict(set)
            rr_by_root_layer: dict[tuple[int, int], int] = defaultdict(int)
            onsets = [z.get("onset_ms", 0.0) for z in zones]
            mode = zones[0].get("mode", "loop")
            for z in zones:
                layers_by_root[z["root"]].add(z.get("layer", 0))
                rr_by_root_layer[(z["root"], z.get("layer", 0))] += 1
            max_layers = max((len(v) for v in layers_by_root.values()), default=1)
            max_rr = max(rr_by_root_layer.values(), default=1)
            med_onset = statistics.median(onsets) if onsets else 0.0
            art_rows.append(
                f"`@{art}` {midi_name(alo)}–{midi_name(ahi)} ({alo}–{ahi}), "
                f"layers={max_layers}, rr={max_rr}, onset~{med_onset:.0f}ms, {mode}"
            )

            # Detect sparse keys (>2 st shift from nearest recorded root).
            if not zones[0].get("unpitched", False):
                bad = []
                for m in range(alo, ahi + 1):
                    cands = [z["root"] for z in zones if z["lo"] <= m <= z["hi"]]
                    if cands:
                        nearest = min(cands, key=lambda r: abs(m - r))
                        if abs(m - nearest) > 2:
                            bad.append(f"{midi_name(m)}({m}<-{nearest})")
                if bad:
                    sparse_notes.append(f"`@{art}`: " + ", ".join(bad))

        if art_rows:
            lines.append("- **Articulations:** " + " ; ".join(art_rows))
        if sparse_notes:
            lines.append("- **Sparse keys (>2 st shift):** " + " | ".join(sparse_notes))
        lines.append("")

    OUT_MD.parent.mkdir(parents=True, exist_ok=True)
    OUT_MD.write_text("\n".join(lines), encoding="utf-8")
    print(f"Wrote {OUT_MD} ({len(lines)} lines)")


if __name__ == "__main__":
    main()
