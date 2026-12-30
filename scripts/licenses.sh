#!/usr/bin/env bash
# Writes THIRD-PARTY-LICENSES.txt. To run again when the dependencies change.
# Needs cargo-about, and `npm ci` done in ui/.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo about generate -c about.toml -m crates/app/Cargo.toml scripts/licenses.hbs > THIRD-PARTY-LICENSES.txt
for package in svelte @tauri-apps/api; do
  dir="ui/node_modules/$package"
  printf '%s\n%s %s\n\n' "$(printf '=%.0s' {1..80})" "$package" "$(node -p "require('./$dir/package.json').version")"
  cat "$dir"/LICENSE*
  echo
done >> THIRD-PARTY-LICENSES.txt
