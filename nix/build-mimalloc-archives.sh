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
# literal `nix build .#<package>` there as a release output. This is not one - it is `ci`-profile
# and installs no `bin/` - but the refusal reads the workflow YAML and not this file, and its own
# header says a step moved into `nix/*.sh` is outside its venue.
set -euo pipefail

nix build .#mimalloc-archives -L --no-link
