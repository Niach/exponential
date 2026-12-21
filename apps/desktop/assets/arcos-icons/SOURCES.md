# arcOS wizard icons: sources

Official files, byte for byte as downloaded on 2026-12-21. No crop, resize or recolour.

| File | What | Owner | Size | Source |
|---|---|---|---|---|
| `dots.png` | "Blossie", the default Dots character | OpenAI | 1000 × 760, transparent (character fills x 177-821, y 89-732) | Page: https://chatgpt.com/dots/ · File: https://images.ctfassets.net/8su2tbn87fck/4hQeAXYlr8nbucpAnVqwmd/249d9ac921d742f3b67f2c96c73d991e/image.png |
| `duet.png` | Claude Duet app icon | Anthropic PBC | 512 × 512, square and opaque (round the corners when drawing) | Page: https://play.google.com/store/apps/details?id=com.anthropic.aibo · File: https://play-lh.googleusercontent.com/romrunMZudij577r7dfBKzPBVZdF7MvT-OzJr-aHXf9W3Nm3pVYcnSWu3wD_EAo1nRW5HJHL9erJxOtSaDvjibQ=s1024 |
| `arc.png` | The round ARC device, front view | ARC (ours) | 2600 × 2600, transparent (device fills 304-2296 both ways) | Repo `exponential/arc-os`, `web/site/renders/arc-hero-front.png`, last changed in b68eedd8de54 (2026-12-16) · 1200 px WebP on the site: https://agentremotecontrols.com/images/arc-hero-front.webp |

## Notes

- **Dots:** no SVG of a character found on OpenAI's Dots pages. The brand page (https://openai.com/brand/) says separate permission is needed to use OpenAI's proprietary brand assets, and logos may not be modified. No permission is recorded here.
- **Duet:** the App Store file (1024 px) has a lighter ring baked in at the edge, so the Google Play one is used. An official SVG exists, but on a lavender tile: https://assets.claude.com/a1dfa29eb8cc8993f5a1b91b2cc420ce3eb24179.svg (from https://claude.com/product/claude-duet). Anthropic's trademark terms were not checked.
- **ARC:** no SVG of the device found in the `arc` or `arc-os` repos. The approved mockup (910fea26f3) shows the face instead of the device in this row; the official face is an SVG in `arc-os`, `web/site/public/images/pip/idle.svg`.
