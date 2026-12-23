# What the allocator's build script reads from the environment, as attributes for a crane derivation.
#
# ITS OWN FILE for the reason `nix/api-docs.nix` gives: `flake.nix` sat at the line limit
# `cargo xtask max-lines` enforces. Nothing here reads crane, the flake inputs or the source filter,
# so the one input is `lib`.
#
# `libmimalloc-sys` is a registry crate, so crane builds its C in the shared dependency layer with
# the `cc` crate, and its build script reads two kinds of variable that this file supplies:
#
# - `MIMALLOC_DEFINES`, the security defines, read from `.cargo/config.toml`'s `[env]` entry. The
#   same entry is what cargo applies to a build run from inside the repository (it is `force = true`
#   there), so the two paths take one list. This file only copies the entry; it writes no define,
#   and `cargo xtask check-mimalloc-defines` refuses one written here.
# - `CFLAGS_<triple>`, which the `cc` crate appends AFTER the flags the build script computed, so a
#   flag here wins over the same flag there. Two decisions need it, and each is a flag the upstream
#   build script does not choose for the triples named:
#     - musl: `-ftls-model=initial-exec`. Upstream picks `local-dynamic` for a musl target. The
#       reasoning for `initial-exec` is in `crates/sutura-cli/src/main.rs`.
#     - aarch64: `-march=armv8.3-a`. Upstream passes `-march=armv8.1-a` when the Rust target feature
#       `lse` is on (it is, for both aarch64 linux triples, in `.cargo/config.toml`) and no `-march`
#       otherwise. v8.3 brings `LDAPR` (FEAT_LRCPC) for the C11 acquire loads, and
#       `.cargo/config.toml` sets `+lse,+rcpc` so the Rust side targets the same floor. The aarch64
#       artifacts therefore REQUIRE ARMv8.3-A or later.
#   `-DMI_LIBC_MUSL=1` is not set here: upstream's build script defines it for a musl target.
#
# LIMIT. `CFLAGS_<triple>` reaches every C compile `cc` does for that target, not only mimalloc's.
{ lib }:

let
  entry = (builtins.fromTOML (builtins.readFile ../.cargo/config.toml)).env.MIMALLOC_DEFINES;

  variable = triple: "CFLAGS_${builtins.replaceStrings [ "-" ] [ "_" ] triple}";

  flagsFor = triple:
    lib.optional (lib.hasSuffix "-linux-musl" triple) "-ftls-model=initial-exec"
    ++ lib.optional (lib.hasPrefix "aarch64-" triple) "-march=armv8.3-a";
in
{
  # For every derivation that compiles the workspace, whatever the target.
  env = { MIMALLOC_DEFINES = entry.value; };

  # For the derivations of one target; empty for a triple that needs no flag.
  cflagsFor = triple:
    let flags = flagsFor triple; in
    lib.optionalAttrs (flags != [ ]) { ${variable triple} = lib.concatStringsSep " " flags; };
}
