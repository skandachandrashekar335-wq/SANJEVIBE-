# YouTube Mix & Watch-Next Algorithm Study (Sanitized, Read-Only)

Observed read-only on `2026-12-26` via an isolated Ego Browser TaskSpace against a logged-in `www.youtube.com` session. No cookies, auth headers, emails, or account identifiers were logged or saved. The three probe seeds are used strictly to study structural algorithm behavior — none are hardcoded into SanjeVibe's production ranking logic.

## Probes Summary (Anonymized Structural Metrics)

| Probe | Seed Category | Mix Prefix | Panel Items | Dominant Language % | Crossover % | Same-Album / Movie Spacing | Notable Observation |
| --- | --- | --- | ---: | ---: | ---: | --- | --- |
| **A** | Tamil popular hit (`b68HETiNO98`, Music Video) | `RD<seed>` | 25 | ~80% Tamil | ~16–20% (Kannada ~8%, Malayalam ~4%, English ~4%) | `SCENE`: slots 2 & 19; `Dragon`: 5 & 14; `Jailer 2`: 7, 10, 21, 24; `OM`: 9, 15, 16, 18 | Unplugged variant placed at slot 17; two distinct songs sharing the same title (`Sony Music South` vs `Paal Dabba`) both kept |
| **B** | Kannada popular hit (Music Video) | `RD<seed>` | 20 | ~55% Kannada | ~45% personal-taste bleed-in (Tamil/Malayalam/English) | `Kirik Party`: slots 7 & 14; `Sanjith Hegde`: 1, 3, 13, 19 | User's dominant listening graph strongly blends favorites into regional mixes |
| **C** | English popular hit (Official Video) | `RD<seed>` | 20 | ~85–90% English | ~10–15% personal-history favorites | `Tame Impala`: slots 3 & 9; `The Weeknd`: 4, 11, 12 | Personal history track injected as early as slot 2 alongside global genre hits |
| **D** | `RDMM` & `www.youtube.com` Home | `RD` / `RDMM` / `RDEM` | 24 Home `RD*` links | Multi-language user mix | Matches user's top language shares | — | Standalone `/playlist?list=RDMM` renders 0 rows; `RDMM` must be requested via `youtubei/v1/next` (`playlistId: "RDMM"` + seed/optional `videoId`). Modern 2026 Watch-Next uses `yt-lockup-view-model` (`lockupViewModel`) and `playlistPanelVideoRenderer`. |

## Key Structural Differences: `www.youtube.com` (`WEB`) vs `music.youtube.com` (`WEB_REMIX`)

1. **Mix ID prefixes observed:**
   - `RD<videoId>`: seeded YouTube Mix (`Mix - <Seed Title>`), blends ~80–90% seed-cluster tracks with ~10–20% personal-history crossover.
   - `RDMM`: personalized **My Mix** driven directly by main YouTube watch history.
   - `RDEM...`: artist radio mixes surfaced on Watch-Next cards.
   - `RDAMVM<videoId>`: YouTube Music watch radio (served by `WEB_REMIX`).
2. **Renderer shapes:**
   - `www.youtube.com` Watch-Next queue panel uses `playlistPanelVideoRenderer`.
   - Side recommendation shelves use `lockupViewModel` (`yt-lockup-view-model`) alongside legacy `compactVideoRenderer`.
3. **Content quality rules learned:**
   - Official **`Visualizer`**, **`Lyric Video`**, **`Video with Lyrics`**, **`Music Video`**, **`Video Song`**, and **`From "<Movie>"`** releases from official labels are first-class songs and MUST NOT be filtered out as junk.
   - True spam remains filtered (`1 hour` loops, `reaction`, `podcast`, `interview`, `shorts`, `unboxing`, `karaoke`, `sped up`, `slowed + reverb`, `8d audio`, `nightcore`, `chipmunk`).
4. **Deduplication & spacing rules learned:**
   - Deduplicate on `(normalized_title, normalized_primary_artist)` — never bare title alone — so distinct tracks sharing a title by different artists/labels stay intact while `(Official Video)` vs `(Lyric Video)` by the same artist collapse.
   - Interleave tracks sharing the same movie/soundtrack (`From "<Movie>"` / `| <Movie> |`) or artist with a gap (`>= 2` slots when alternatives exist) instead of hard-blocking them.
   - Inject personal crossover favorites from `RDMM` / `VLLM` / `FEmusic_history` at roughly **1-in-5 to 1-in-7 slots** (~14–20%) **only when** the user's synced history proves multi-language listening.
