#!/usr/bin/env bash
set -euo pipefail

case "${1:-}" in
  ci) checks=(check fork) ;;
  full) checks=(check fork pacing membership adversarial prove) ;;
  *) echo "usage: nix develop -c bash formal/suite.sh ci|full" >&2; exit 2 ;;
esac

python3 --version
rustc --version
cargo --version

# Keep cold compilation outside the timeout on individual replay runs.
time cargo test --locked -p bfte-consensus-tests --test adversarial --no-run
for check in "${checks[@]}"; do
    echo "=== formal/$check.py ==="
    time python3 -B -u "formal/$check.py"
done
echo "Consensus verification ($1) passed in ${SECONDS}s"
