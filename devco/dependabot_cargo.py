"""Reconcile a verified lock-only Dependabot commit using trusted workspace inputs."""

import collections
import pathlib
import re
import subprocess
import sys

import tomllib

LOCKS = pathlib.Path("Cargo.lock"), pathlib.Path("fuzz/Cargo.lock")
PACKAGE = r"[A-Za-z0-9_-]+"
VERSION = r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?(?:\+[A-Za-z0-9.-]+)?"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def git(*args):
    return subprocess.check_output(["git", *args])


def targets(message):
    blocks = re.findall(
        r"^---\nupdated-dependencies:\n(.*?)^\.\.\.$", message, re.MULTILINE | re.DOTALL
    )
    if len(blocks) != 1:
        raise ValueError("expected one signed Dependabot update block")
    wanted = {}
    entries = blocks[0].strip().split("\n- dependency-name: ")
    for i, entry in enumerate(entries):
        if i == 0:
            entry = entry.removeprefix("- dependency-name: ")
        match = re.fullmatch(
            rf"({PACKAGE})\n  dependency-version: ({VERSION})(?:\n  [^\n]+)*", entry
        )
        if match is None:
            raise ValueError("unsupported signed Dependabot update entry")
        name, version = match.groups()
        if wanted.setdefault(name, version) != version:
            raise ValueError(f"conflicting update targets for {name}")
    return wanted


def pins(lock):
    packages = collections.defaultdict(set)
    for package in tomllib.loads(lock.read_text())["package"]:
        packages[package["name"]].add((package["version"], package.get("source")))
    return packages


def update(lock, name, current, version):
    subprocess.run(
        [
            "nix",
            "run",
            ".#cargo",
            "--",
            "update",
            "--manifest-path",
            str(lock.with_name("Cargo.toml")),
            "-p",
            f"{name}@{current}",
            "--precise",
            version,
        ],
        check=True,
        stdout=sys.stderr,
    )


def precise(lock, name, current, version):
    if (version, REGISTRY) in current:
        return
    if len(current) != 1:
        raise ValueError(f"{lock} has an ambiguous locked package for {name}")
    old_version, source = next(iter(current))
    if source != REGISTRY:
        raise ValueError(f"{lock} cannot reconcile {name} outside crates.io")
    update(lock, name, old_version, version)


def reconcile(wanted):
    for name, version in wanted.items():
        present = False
        for lock in LOCKS:
            current = pins(lock).get(name)
            if current:
                present = True
                precise(lock, name, current, version)
        if not present:
            raise ValueError(f"neither workspace locks {name}")

    root = pins(LOCKS[0])
    for _ in range(8):
        fuzz = pins(LOCKS[1])
        drift = [
            (name, root[name] - fuzz[name])
            for name in root.keys() & fuzz.keys()
            if fuzz[name] - root[name]
        ]
        if not drift:
            break
        for name, candidates in sorted(drift):
            if len(candidates) != 1:
                raise ValueError(
                    f"root lock has no unique reconciliation target for {name}"
                )
            version, source = next(iter(candidates))
            if source != REGISTRY:
                raise ValueError(
                    f"root lock reconciliation target for {name} is outside crates.io"
                )
            precise(LOCKS[1], name, pins(LOCKS[1]).get(name, set()), version)
    else:
        raise ValueError("Cargo locks did not converge within eight passes")

    for lock in LOCKS:
        resolved = pins(lock)
        for name, version in wanted.items():
            if name in resolved and (version, REGISTRY) not in resolved[name]:
                raise ValueError(f"{lock} lost the requested update for {name}")


def main(head):
    changes = {
        tuple(line.split("\t"))
        for line in git("diff-tree", "--no-commit-id", "--name-status", "-r", head)
        .decode()
        .splitlines()
    }
    if not changes or changes - {("M", str(lock)) for lock in LOCKS}:
        raise ValueError("only modifications to the two Cargo locks are supported")
    reconcile(targets(git("show", "-s", "--format=%B", head).decode()))
    print(
        "changed="
        + str(
            any(lock.read_bytes() != git("show", f"{head}:{lock}") for lock in LOCKS)
        ).lower()
    )


if __name__ == "__main__":
    main(sys.argv[1])
