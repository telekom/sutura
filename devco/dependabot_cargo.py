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


def pins(text):
    packages = collections.defaultdict(set)
    for package in tomllib.loads(text)["package"]:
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


def precise(lock, name, old, target):
    if old[1] != REGISTRY or target[1] != REGISTRY:
        raise ValueError(f"{lock} cannot reconcile {name} outside crates.io")
    update(lock, name, old[0], target[0])


def resolve_target(name, version, parents, proposed):
    target = (version, REGISTRY)
    removed = {
        lock: parents[lock].get(name, set()) - proposed[lock].get(name, set())
        for lock in LOCKS
    }
    indicated = set().union(*removed.values())
    for lock in LOCKS:
        current = pins(lock.read_text()).get(name, set())
        if not current:
            continue
        candidates = current & (removed[lock] or indicated)
        if len(candidates) == 1:
            old = next(iter(candidates))
        elif target in current and not candidates:
            yield lock, None
            continue
        else:
            raise ValueError(
                f"{lock} has no unique signed preimage or exact target for {name}"
            )
        if old != target:
            precise(lock, name, old, target)
        yield lock, old if old != target else None


def align_fuzz():
    root = pins(LOCKS[0].read_text())
    seen = set()
    for attempt in range(33):
        fuzz = pins(LOCKS[1].read_text())
        drift = sorted(
            (name, pin)
            for name in root.keys() & fuzz.keys()
            for pin in fuzz[name] - root[name]
        )
        if not drift:
            return
        fingerprint = tuple(drift)
        if attempt == 32 or fingerprint in seen:
            raise ValueError("Cargo locks did not converge within 32 updates")
        seen.add(fingerprint)
        name, old = drift[0]
        candidates = root[name] - fuzz[name]
        if len(candidates) != 1:
            raise ValueError(
                f"root lock has no unique reconciliation target for {name}"
            )
        precise(LOCKS[1], name, old, next(iter(candidates)))


def reconcile(head, wanted):
    parents = {lock: pins(git("show", f"{head}^:{lock}").decode()) for lock in LOCKS}
    proposed = {lock: pins(git("show", f"{head}:{lock}").decode()) for lock in LOCKS}
    expected = []
    for name, version in wanted.items():
        updated = list(resolve_target(name, version, parents, proposed))
        if not updated:
            raise ValueError(f"neither workspace locks {name}")
        expected.extend((lock, name, version, old) for lock, old in updated)
    align_fuzz()
    locks = {lock: pins(lock.read_text()) for lock in LOCKS}
    for lock, name, version, old in expected:
        resolved = locks[lock].get(name, set())
        if (version, REGISTRY) not in resolved or old in resolved:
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
    reconcile(head, targets(git("show", "-s", "--format=%B", head).decode()))
    print(
        "changed="
        + str(
            any(lock.read_bytes() != git("show", f"{head}:{lock}") for lock in LOCKS)
        ).lower()
    )


if __name__ == "__main__":
    main(sys.argv[1])
