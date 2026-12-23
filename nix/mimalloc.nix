# What the allocator's build script reads from the environment, as attributes for a crane derivation.
#
# ITS OWN FILE for the reason `nix/api-docs.nix` gives: `flake.nix` sat at the line limit
# `cargo xtask max-lines` enforces. Nothing here reads crane, the flake inputs or the source filter,
# so the one input is `lib`.
#
# `libmimalloc-sys` is a registry crate, so crane builds its C with the `cc` crate in the dependency
# derivation, and the final derivation compiles it again (GitHub Actions run 51393562822 prints
# `Compiling libmimalloc-sys` in both). Its build script reads two kinds of variable that this file
# supplies:
#
# - `MIMALLOC_DEFINES`, the security defines, read from `.cargo/config.toml`'s `[env]` entry. The
#   same entry is what cargo applies to a build run from inside the repository (it is `force = true`
#   there), so the two paths take one list. This file only copies the entry. `cargo xtask
#   check-mimalloc-defines` refuses the two required and the two guarded define names in this
#   file's code; it does not refuse another define.
# - `CFLAGS_<triple>`, which the `cc` crate appends AFTER the flags the build script computed, so a
#   flag here wins over the same flag there. Upstream passes `-ftls-model=local-dynamic` for a musl
#   target. The shipped binaries are static, so `-ftls-model=initial-exec` is set for the musl
#   triples; the reasoning is in `crates/sutura-cli/src/main.rs`.
#
# NO `-march` IS SET. Upstream passes `-march=armv8.1-a` on aarch64 Linux when the Rust target
# feature `lse` is on (it is, for both aarch64 Linux triples, in `.cargo/config.toml`), so the
# allocator's C uses LSE atomics but not `LDAPR`. A `-march=armv8.3-a` here would reach every C
# compile `cc` does for the target and, being last, override the `-march` other crates choose:
# `aws-lc-sys` tests the compiler with `-march=armv8.4-a+sha3` to decide which assembly to build.
# Measured: the spike on a GitHub runner, 173 `ldapr` in the C with `-march=armv8.3-a`, 0 with
# `-march=armv8.1-a`; the arm64 container run, 142 in a whole probe binary with the flag, 0 with no
# `-march`.
# Better fix, not done: upstream's build script could pick the architecture from the target
# features, which is a change to `libmimalloc-sys`.
#
# `-DMI_LIBC_MUSL=1` is not set here: upstream's build script defines it for a musl target.
#
# LIMIT. `CFLAGS_<triple>` reaches every C compile `cc` does for that target, not only mimalloc's.
{ lib }:

let
  entry = (builtins.fromTOML (builtins.readFile ../.cargo/config.toml)).env.MIMALLOC_DEFINES;

  variable = triple: "CFLAGS_${builtins.replaceStrings [ "-" ] [ "_" ] triple}";
in
{
  # For every derivation that compiles the workspace, whatever the target.
  env = { MIMALLOC_DEFINES = entry.value; };

  # For the derivations of one target; empty for a triple that needs no flag.
  cflagsFor = triple:
    lib.optionalAttrs (lib.hasSuffix "-linux-musl" triple) { ${variable triple} = "-ftls-model=initial-exec"; };
}
