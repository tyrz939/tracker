# Composition Brief

Fill this out before writing notes. Paste the `# intent:` lines directly into the top of your `.toml` score so `tracker qa --sections` and `tracker review` verify your intent automatically.

- **Working title:**
- **Genre / Feel guide:** `compose/feel/<guide>.md`
- **One-sentence emotional claim:** *(what should the listener feel and remember?)*
- **Primary motif (3–7 scale degrees):**
- **Key, mode, meter, tempo:**
- **Acoustic preset (`compose/halls.toml`):**
- **Two exemplar sections (`compose/EXEMPLARS.md`):**
  1.
  2.

## Planned Arc & `# intent:` Header Lines

| Section | Bars | Purpose | Foreground (`lead`) | Energy (1–10) | Tension (1–10) | Withheld (`withhold`) |
|---|---:|---|---|---:|---:|---|
| Intro | 4 | Establish colour | `fl` | 2 | 2 | `tpt,choir,cym` |
| Statement | 8 | Present motif | `solo` | 4 | 3 | `tpt,choir,cym` |
| Withdrawal | 6 | Expose & delay payoff | `ob,harp` | 2 | 7 | `hns,tpt,tbn,choir,cym` |
| Climax | 8 | Earned return | `vln1,tpt` | 9 | 5 | |
| Coda | 4 | Resolve into hall | `cl` | 2 | 1 | `tpt,tbn,timp,cym` |

Copy-paste into `.toml` header:
```toml
# intent: Intro      lead=fl       energy=2 tension=2 withhold=tpt,choir,cym
# intent: Statement  lead=solo     energy=4 tension=3 withhold=tpt,choir,cym
# intent: Withdrawal lead=ob,harp  energy=2 tension=7 withhold=hns,tpt,tbn,choir,cym
# intent: Climax     lead=vln1,tpt energy=9 tension=5
# intent: Coda       lead=cl       energy=2 tension=1 withhold=tpt,tbn,timp,cym
```
