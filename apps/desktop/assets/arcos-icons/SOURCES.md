# arcOS agent icons: sources

The pictures of the Agent page's rows (`crates/runner/src/pages/clis.rs`), which
cannot go through `packages/icons/icons.json`: that registry holds one-colour
vector glyphs. Never recoloured or redrawn; only scaled to 48 × 48 (two pixels
per point) from the official files, downloaded on 2026-12-21.

| File | What | Owner | Made from | Source |
|---|---|---|---|---|
| `dots.png` | "Blossie", the default Dots character | OpenAI | 1000 × 760, its transparent margin left out (x 177-821, y 89-733), sha256 `2c815dd84932d4f30627a3449ae12b4c9ff1d1e02f7ec7ef0ef50b77537d4d7b` | Page: https://chatgpt.com/dots/ · File: https://images.ctfassets.net/8su2tbn87fck/4hQeAXYlr8nbucpAnVqwmd/249d9ac921d742f3b67f2c96c73d991e/image.png |
| `duet.png` | Claude Duet app icon | Anthropic PBC | 512 × 512, square and opaque (the row rounds its corners), sha256 `c55cf21f3f8b069ed3c80a87a1e66c5e06dd01dc2170702e19b0756444ac6a55` | Page: https://play.google.com/store/apps/details?id=com.anthropic.aibo · File: https://play-lh.googleusercontent.com/romrunMZudij577r7dfBKzPBVZdF7MvT-OzJr-aHXf9W3Nm3pVYcnSWu3wD_EAo1nRW5HJHL9erJxOtSaDvjibQ=s1024 |
| `arc-face.svg` | The ARC's pixel face, idle | ARC (ours) | 466 × 466, only the view box and size changed (the empty margin around the face) | Repo `exponential/arc-os`, `web/site/public/images/pip/idle.svg` at 18c2dcaeef2b |

Danny decided on 2026-12-21 to use the official icons as they are, with the
greyed state for what is coming. OpenAI's brand page
(https://openai.com/brand/) asks for permission to use its brand assets; none
is recorded here.
