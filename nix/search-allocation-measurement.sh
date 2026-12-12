#!/usr/bin/env bash
set -euo pipefail

probe=target/release/examples/search_allocation_probe
case "$1" in
  build)
    nix run .#cargo -- build --locked --release -p sutura-app --example search_allocation_probe
    ;;
  verify)
    "$probe" "$2"
    ;;
  sample)
    valgrind --error-exitcode=97 --tool=dhat --dhat-out-file="$3" --log-file="$3.log" "$probe" "$2" | tee "$3.stdout"
    ;;
  *)
    exit 2
    ;;
esac
