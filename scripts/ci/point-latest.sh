#!/usr/bin/env bash
# .github/workflows/point-latest.yml: `latest` of both images = the builds of
# $COMMIT. Every check for both images comes before the first change.
set -euo pipefail

images=(ghcr.io/niach/exponential-web ghcr.io/niach/exponential-steer-relay)
tag="sha-${COMMIT:0:7}"
summary="${GITHUB_STEP_SUMMARY:-/dev/stdout}"

digest() { docker buildx imagetools inspect "$1" --format '{{json .Manifest}}' | jq -er .digest; }
# The commit an image was built from, the same for every platform of it.
revision() {
  docker buildx imagetools inspect "$1" --format '{{json .Image}}' |
    jq -er '[.[].config.Labels["org.opencontainers.image.revision"]] | unique | if length == 1 and .[0] != null then .[0] else error("no single revision label") end'
}

new=()
old=()
from=()
for image in "${images[@]}"; do
  manifest=$(docker buildx imagetools inspect "$image:$tag" --raw)
  for arch in amd64 arm64; do
    jq -e --arg a "$arch" 'any(.manifests[]; .platform.os == "linux" and .platform.architecture == $a)' <<<"$manifest" >/dev/null ||
      { echo "::error::$image:$tag has no linux/$arch build"; exit 1; }
  done
  built=$(revision "$image:$tag")
  [ "$built" = "$COMMIT" ] || { echo "::error::$image:$tag was built from $built, not from $COMMIT"; exit 1; }
  new+=("$(digest "$image:$tag")")
  old+=("$(digest "$image:latest")")
  from+=("$(revision "$image:latest")")
done

for i in "${!images[@]}"; do
  echo "- \`${images[$i]}:latest\`: ${old[$i]} (${from[$i]}) → ${new[$i]} ($COMMIT)" >>"$summary"
  if [ "${from[$i]}" != "$COMMIT" ] && ! git merge-base --is-ancestor "${from[$i]}" "$COMMIT"; then
    echo "::warning::$COMMIT is not newer than ${images[$i]}:latest (${from[$i]}): a server that already updated would run older code on a newer database"
    echo "  - **Warning:** this goes back. A server that already updated would run older code on a newer database." >>"$summary"
  fi
done

if [ "${CHECK_ONLY:-true}" != false ]; then
  echo "Checked only, nothing changed." >>"$summary"
  exit 0
fi

for i in "${!images[@]}"; do
  docker buildx imagetools create -t "${images[$i]}:latest" "${images[$i]}@${new[$i]}"
done
for i in "${!images[@]}"; do
  now=$(digest "${images[$i]}:latest")
  [ "$now" = "${new[$i]}" ] || { echo "::error::${images[$i]}:latest is $now, expected ${new[$i]}"; exit 1; }
done
echo "Done: \`latest\` of both images points at \`$tag\`." >>"$summary"
