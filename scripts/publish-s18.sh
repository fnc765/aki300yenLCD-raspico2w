#!/usr/bin/env bash
# Only release.yml calls this, after validating the artifact and pushing the annotated tag.
set -euo pipefail
: "${GH_REPO:?}" "${VERSION:?}" "${RUNNER_TEMP:?}"
test "$GH_REPO" = fnc765/aki300yenLCD-raspico2w
channel=refs/heads/s18-ota
latest=$(gh api "repos/$GH_REPO/releases/latest" --jq .tag_name)
test -n "$latest"
parent=()
previous=$(git ls-remote --heads origin "$channel")
if [[ -n "$previous" ]]; then
    git fetch --no-tags origin "$channel"
    old=$(git rev-parse FETCH_HEAD)
    git show "$old:manifest.json" > "$RUNNER_TEMP/previous.json"
    python3 - "$RUNNER_TEMP/previous.json" "$VERSION" <<'PY'
import json
import sys
with open(sys.argv[1]) as f:
    prev = json.load(f)
if prev["board"] != "s18" or tuple(map(int, prev["version"].split("."))) >= tuple(map(int, sys.argv[2].split("."))):
    sys.exit("non-increasing or wrong-board release")
PY
    parent=(-p "$old")
fi

# Legacy clients always follow Latest. Also keep their manifest filename out of this release.
cp out/manifest.json out/s18-manifest.json
gh release create "v$VERSION" out/ticker.{bin,uf2,sha256} out/ticker-plain.{bin,uf2,sha256} \
    out/pico2w-ab.uf2 out/s18-manifest.json --verify-tag --latest=false \
    --title "v$VERSION (S18)" \
    --notes "S18 (GP19) ticker only. Do not install on legacy GP0 boards. See docs/wifi-ota.md for first-time A/B setup."

verify=$(mktemp -d)
gh release download "v$VERSION" -p ticker.bin -p s18-manifest.json -D "$verify"
cmp out/ticker.bin "$verify/ticker.bin"
cmp out/manifest.json "$verify/s18-manifest.json"
test "$(gh api "repos/$GH_REPO/releases/latest" --jq .tag_name)" = "$latest"

# Independent history, no source tree, no force push. A concurrent change aborts the push.
blob=$(git hash-object -w out/manifest.json)
tree=$(printf '100644 blob %s\tmanifest.json\n' "$blob" | git mktree)
commit=$(git commit-tree "$tree" "${parent[@]}" -m "Publish S18 ticker v$VERSION")
git push origin "$commit:$channel"
