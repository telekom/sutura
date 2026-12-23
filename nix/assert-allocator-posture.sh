#!/usr/bin/env bash
# ASSERT that a linked `sutura` reports the allocator posture it was built with.
#
# `MIMALLOC_VERBOSE=1` makes mimalloc print its compile-time configuration to stderr when it
# starts. Three lines are the posture `.cargo/config.toml` asks for:
#
#   secure level: 4                  from MI_SECURE=4: the only line that reads the level
#   padding     : enabled            from MI_PADDING, which config.h derives from MI_SECURE>=4
#   free lists  : encoded (...)      from MI_ENCODE_FREELIST, which config.h derives from MI_SECURE>=1
#
# The last two show those features are on, not at which level: `encoded` also holds at level 1.
#
# A `guarded mode:` line must be ABSENT. mimalloc prints it only when compiled with `MI_GUARDED`
# (`src/util/options.c`), so its absence shows that guarded-sample mode is not compiled in.
#
# That is the one place an archive is read back from a linked binary: the `ci`-profile archive
# (-O0) the cross-link job links, not the release archive. Secure environment mode reads only
# `MIMALLOC_SHOW_STATS`, `MIMALLOC_VERBOSE`, `MIMALLOC_SHOW_ERRORS` and `MIMALLOC_ALLOW_THP` and
# ignores the other `MIMALLOC_*` variables (`src/util/options.c:827-837`); none of the four changes
# these compile-time lines.
#
# WHAT IT DOES NOT SHOW. `MI_PADDING_CHECK_BYTES=1`: the `padding` line says `byte precise` only for
# `MI_PADDING` above 1 (`src/util/options.c:343`), which `config.h` never sets, so byte-precise
# checking never prints. That define is held by
# `cargo xtask check-mimalloc-defines` (the one list) and by `nix/mimalloc.nix`, which preprocesses
# its own flags and refuses to build an archive that does not see it. And a triple whose CPU is not
# this runner's is not run: the script says so and passes, because a green there would otherwise
# read as a run. It then rests on the archive derivation's assertion alone.
#
# Usage: assert-allocator-posture.sh <rust-triple> <path-to-sutura>
set -euo pipefail

# The verdict over mimalloc's output, on stdin. Separate so the self-check below can drive it.
posture_verdict() {
  local out
  out="$(cat)"
  local refused=0
  local want
  for want in 'secure level: 4$' 'padding +: enabled$' 'free lists +: encoded'; do
    if ! grep -Eq -- "$want" <<<"$out"; then
      echo "missing: ${want%\$}"
      refused=1
    fi
  done
  if grep -q -- 'guarded mode' <<<"$out"; then
    echo "unexpected: a guarded mode line"
    refused=1
  fi
  return "$refused"
}

# A verdict nobody has seen refuse is not known to work: it must pass the real lines and refuse a
# weaker build before it is allowed to judge a binary.
good='secure level: 4\npadding     : enabled\nfree lists  : encoded (tagged offsets)\n'
printf '%b' "$good" | posture_verdict >/dev/null \
  || { echo "::error::posture_verdict refuses the lines a correct build prints"; exit 1; }
for weaker in 'secure level: 3\npadding     : enabled\nfree lists  : encoded (tagged offsets)\n' \
              'secure level: 4\npadding     : none\nfree lists  : encoded (tagged offsets)\n' \
              'secure level: 4\npadding     : enabled\n' \
              '' \
              "${good}guarded mode: enabled, rate=0\n"; do
  if printf '%b' "$weaker" | posture_verdict >/dev/null; then
    echo "::error::posture_verdict accepts a weaker build: ${weaker}"
    exit 1
  fi
done

triple="${1:?usage: assert-allocator-posture.sh <rust-triple> <path>}"
path="${2:?usage: assert-allocator-posture.sh <rust-triple> <path>}"

case "$triple" in
  x86_64-unknown-linux-*) arch=x86_64 ;;
  aarch64-unknown-linux-*) arch=aarch64 ;;
  # FAIL CLOSED, as `nix/assert-linked.sh` does: a triple with no stated CPU is not a pass.
  *)
    echo "::error::${triple}: nix/assert-allocator-posture.sh has no expectation for this triple. The allocator links on Linux only; add the triple here if that changed."
    exit 1
    ;;
esac

if [ ! -x "$path" ]; then
  echo "::error::${triple}: ${path} is not an executable file, so no linked binary was read."
  exit 1
fi

if [ "$(uname -m)" != "$arch" ]; then
  echo "::notice::${triple}: NOT RUN - this runner is $(uname -m), so the linked binary's allocator output was not read. The archive derivation's own assertion over the defines is the only check for this triple here."
  exit 0
fi

# `--version` returns before any command does work, so nothing else needs configuring.
output="$(MIMALLOC_VERBOSE=1 "$path" --version 2>&1)" || {
  echo "::error::${triple}: ${path} --version failed, so the allocator output was not read:"
  echo "$output"
  exit 1
}
echo "$output"
if ! missing="$(posture_verdict <<<"$output")"; then
  echo "::error::${triple}: ${path} does not report the posture .cargo/config.toml asks for (${missing//$'\n'/; }). The allocator was built without it, or reports it differently."
  exit 1
fi
echo "::notice::${triple}: ${path} reports secure level 4, padding, encoded free lists and no guarded mode line. MI_PADDING_CHECK_BYTES is not shown by this output."
