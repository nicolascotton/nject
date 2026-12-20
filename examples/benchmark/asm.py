#!/usr/bin/env python3
"""Compares the assembly of nject's messaging with the same functions called by hand.

Builds the `perf` library in release mode with `--emit asm`, then, for each operation of
`src/messaging.rs` (`asm` module), compares the function using nject with its handwritten twin.
Identical machine code is reported as such: the compiler merges the two functions. Else, it
reports their instruction counts and the functions they call. With `--show NAME`, it prints the
assembly of a function.

Run it from the workspace root: `python3 examples/benchmark/asm.py`.
"""

import argparse
import glob
import os
import re
import subprocess
import sys

PAIRS = [
    ("nject_send_sync", "manual_send_sync"),
    ("nject_send_async", "manual_send_async"),
    ("nject_send_on_new_scope", "manual_send_on_new_scope"),
    ("nject_publish_now", "manual_publish_now"),
    ("nject_publish_fallible", "manual_publish_fallible"),
    ("nject_publish_async", "manual_publish_async"),
    ("iter_dyn", "manual_publish_now"),
]


def build():
    """Builds the library and returns the path of its assembly."""
    subprocess.run(
        ["cargo", "rustc", "-q", "-p", "perf", "--release", "--lib", "--",
         "--emit", "asm", "-C", "debuginfo=0"],
        check=True,
    )
    files = glob.glob("target/release/**/perf-*.s", recursive=True)
    if not files:
        sys.exit("no assembly found under target/release")
    return max(files, key=os.path.getmtime)


def demangle(symbol):
    """The last identifier of a v0 symbol (ex: `_RNvNtCs..._4perf9messaging7compute`: `compute`),
    followed by `::{closure}` for a closure or the body of an `async fn` (`_RNC...`)."""
    # A closure's own identifier is empty (`0`), and a back reference to its path ends the symbol
    # (ex: `B5_`): it isn't an identifier.
    rest = re.sub(r"B[0-9A-Za-z]*_$", "", symbol.split("_4perf", 1)[-1])
    closure = "::{closure}" if re.match(r"_?_RNC", symbol) else ""
    names, i = [], 0
    while i < len(rest):
        length = re.match(r"\d+", rest[i:])
        if not length:
            i += 1
            continue
        start = i + len(length.group(0))
        name = rest[start:start + int(length.group(0))]
        if re.fullmatch(r"[A-Za-z_]\w*", name or "-"):
            names.append(name)
            i = start + len(name)
        else:
            i = start
    return names[-1] + closure if names else symbol


def parse(path):
    """The instructions of each function, and the functions that are aliases of others."""
    bodies, aliases, current = {}, {}, None
    for line in open(path):
        line = line.rstrip("\n")
        alias = re.match(r"^_?(\w+) = _?(\w+)$", line)
        if alias:
            aliases[alias.group(1)] = alias.group(2)
            continue
        # Functions start at column 0 (`_name:` on macOS, `name:` on Linux); local labels (`L…`,
        # `.L…`) don't.
        label = re.match(r"^_?(\w+):", line)
        if label and not re.match(r"^\.?L", line):
            current = label.group(1)
            bodies[current] = []
            continue
        stripped = line.split(";")[0].split("//")[0].strip()
        if current is None or not stripped or stripped.startswith(".") or re.match(r"^\.?L\w*:", stripped):
            continue
        bodies[current].append(re.sub(r"_?_R\w+", lambda m: demangle(m.group(0)), stripped))
    return bodies, aliases


def resolve(name, aliases):
    while name in aliases:
        name = aliases[name]
    return name


def calls(body):
    branches = ("bl", "b", "blr", "br", "call", "jmp")
    out = []
    for instruction in body:
        parts = instruction.split(None, 1)
        if len(parts) == 2 and parts[0] in branches and not re.match(r"^\.?L", parts[1]):
            out.append(parts[1])
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--show", action="append", default=[], help="print the assembly of a function")
    args = parser.parse_args()
    bodies, aliases = parse(build())
    for nject, manual in PAIRS:
        nject_body, manual_body = resolve(nject, aliases), resolve(manual, aliases)
        if nject_body == manual_body:
            print(f"{nject:26} identical machine code to {manual}")
            continue
        for name, real in ((nject, nject_body), (manual, manual_body)):
            body = bodies.get(real, [])
            print(f"{name:26} {len(body):4} instructions, calls: {', '.join(calls(body)) or '-'}")
        print()
    for name in args.show:
        print(f"\n{name}:")
        for instruction in bodies.get(resolve(name, aliases), []):
            print(f"    {instruction}")


if __name__ == "__main__":
    main()
