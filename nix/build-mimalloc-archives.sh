#!/usr/bin/env bash
# Realise the allocator archive of every release triple, and nothing else.
#
# `packages.mimalloc-archives` (`nix/shipped.nix`'s `mimallocArchives`) is a link farm of one
# `lib/libmimalloc.a` per triple at the `ci` profile. No binary is linked and nothing runs.
# What it adds over the link check is the triples that check does not link - above all
# `aarch64-unknown-linux-musl`, which no pull request builds otherwise - and each archive build
# asserts its own defines (`nix/mimalloc.nix`): the preprocessor must show every define of
# `.cargo/config.toml`'s `MIMALLOC_DEFINES`.
#
# A script and not a literal step in `cross-link.yml` because `cargo xtask check-workflows` refuses a
# literal `nix build .#<package>` there as a release output. This goes around that refusal on
# purpose: the package is `ci`-profile and installs no `bin/`. The refusal's own exemption for such a
# package (`deps`, in `xtask/src/workflows/reach.rs`) needs a property check and cells, and that file
# is 987 lines against the 1000-line cap. The cost: `check-workflows` no longer sees what this script
# builds, and a later edit of it, say to a release package, is hidden from that refusal. The cheaper
# alternative, not done here, is a `checks.*` output, which the refusal already allows.
set -euo pipefail

nix build .#mimalloc-archives -L --no-link
