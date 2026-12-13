#!/usr/bin/env python3
"""Print the compose Coolify gets for the service `logs` (#EXP-2757).

compose.yaml binds ./vector.yaml and ./Caddyfile; Coolify instead creates
those files from a `content:` on the bind, so this inlines both. Neither file
may contain `$` (Coolify interpolates it)."""
import pathlib, sys

here = pathlib.Path(__file__).resolve().parent
out = []
for line in (here / "compose.yaml").read_text().splitlines():
    out.append(line)
    stripped = line.strip()
    for name in ("vector.yaml", "Caddyfile"):
        if stripped == f"source: ./{name}":
            body = (here / name).read_text()
            if "$" in body:
                sys.exit(f"{name} contains $, which Coolify would interpolate")
            indent = " " * (len(line) - len(line.lstrip()))
            out.append(f"{indent}content: |")
            out += [f"{indent}  {l}" if l else "" for l in body.splitlines()]
print("\n".join(out))
