#!/usr/bin/env python3
"""The core (crates/untessellator-core/src) as a module to copy into another crate: every cargo feature taken as off,
the code behind it left out and no feature named, lib.rs as mod.rs, formatted (docs/agents/core.md, "A copy in another
crate").

    ci/mirror.py <new folder>    write it there (never over a folder that is there)
    ci/mirror.py --check         write it into a crate made for it, under target/, and lint that (the gate runs this)

It knows the gates the core uses: cfg(feature = ".."), cfg(not(feature = "..")) and cfg_attr of either, on a module, an
item, a field, a match arm, an element or a statement. Another (any, all, cfg!) ends it with an error, nothing written.
"""
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
CORE = ROOT / "crates/untessellator-core"
EDITION = "2024"

# comments, strings and characters: a bracket or a comma in them is none
SKIP = re.compile(r'//[^\n]*|/\*.*?\*/|r(#*)".*?"\1|"(?:\\.|[^"\\])*"|\'(?:\\[^\']+|\\\'|[^\'\\])\'', re.S)
GATE = re.compile(r'#(!?)\[(cfg|cfg_attr)\(\s*(not\(\s*)?feature\s*=\s*"[\w-]+"\s*(?(3)\)\s*)(?=[,)])')
NAMED = re.compile(r'\bfeature\s*=\s*"')
VISIBLE = r"(?:pub(?:\([^)]*\))?\s+)?"
# what ends at its semicolon alone, and what ends there or with its block
TO_SEMICOLON = re.compile(VISIBLE + r"(?:let|use|static|type|const(?!\s+(?:unsafe\s+)?fn))\b")
TO_BLOCK = re.compile(VISIBLE + r"(?:const\s+|async\s+|unsafe\s+|extern\s+)*(?:fn|struct|enum|union|trait|impl|mod|macro_rules)\b")
FIELD = re.compile(VISIBLE + r"\w+\s*:(?!:)")
MODULE = re.compile(VISIBLE + r"mod\s+(\w+)\s*;")


class Odd(Exception):
    """A source this does not know how to strip."""


def closing(s, i):
    """Past the bracket that closes the one at i."""
    depth = 0
    while i < len(s):
        if m := SKIP.match(s, i):
            i = m.end()
            continue
        depth += (s[i] in "([{") - (s[i] in ")]}")
        i += 1
        if depth == 0:
            return i
    raise Odd("a bracket is never closed")


def past_blank(s, i):
    """Past the blanks, comments and attributes at i."""
    while m := re.compile(r"\s+|//[^\n]*|/\*.*?\*/", re.S).match(s, i) or re.compile(r"#(?=\[)").match(s, i):
        i = closing(s, m.end()) if m[0] == "#" else m.end()
    return i


def item_end(s, i):
    """Past the item, field, arm, element or statement that begins at i (its other attributes first)."""
    i = past_blank(s, i)
    to_semicolon, to_block, field = (x.match(s, i) for x in (TO_SEMICOLON, TO_BLOCK, FIELD))
    angles = 0
    while i < len(s):
        if m := SKIP.match(s, i):
            i = m.end()
            continue
        c = s[i]
        if c == ";" or (c == "," and not to_semicolon and not to_block and angles == 0):
            return i + 1
        if c in ")]}":  # the last of its list, no comma after it
            return i
        if field and c in "<>" and s[i - 1] not in "-=":  # a type's: no comma in them ends the field
            angles += 1 if c == "<" else -1
        if c not in "([{":
            i += 1
            continue
        i = closing(s, i)
        if c == "{" and not to_semicolon:
            if to_block:
                return i
            after = past_blank(s, i)
            if s[after : after + 1] == ",":
                return after + 1
            if not re.match(r"else\b|[.?]", s[after:]):
                return i
    return i


def stripped(s):
    """`s` with every feature off, and the modules (by name) whose lines went."""
    gone = []
    while m := GATE.search(s):
        end = closing(s, m.start() + len(m[1]) + 1)
        line = s.rfind("\n", 0, m.start()) + 1
        if m[2] == "cfg_attr":
            kept = s[m.end() : end - 2].strip().strip(",").strip()
            s = s[: m.start()] + (f"#{m[1]}[{kept}]" if m[3] else "") + s[end:]
        elif m[1]:
            raise Odd("a whole file behind a feature: gate its mod line instead")
        elif m[3]:
            rest = s[end:].lstrip()
            # a block there only to carry the gate: what is in it, where that is one expression
            if rest.startswith("{") and ";" not in rest[: (past := closing(rest, 0))]:
                rest = rest[1 : past - 1].strip() + rest[past:]
            s = s[: m.start()] + rest
        else:
            last = item_end(s, end)
            if module := MODULE.fullmatch(s, past_blank(s, end), last):
                gone.append(module[1])
            first = m.start()
            if not s[line:first].strip():
                # from the start of its line, with the comments and attributes on the lines above
                first = line
                while first > 0:
                    above = s.rfind("\n", 0, first - 1) + 1
                    if not re.match(r"\s*(?://(?!!)|#\[)", s[above:first]):
                        break
                    first = above
                s = s[:first] + s[last:].lstrip("\n")
            else:
                s = s[:first] + s[last:].lstrip()
    if NAMED.search(s):
        at = s[: NAMED.search(s).start()].count("\n") + 1
        raise Odd(f"a feature in a form this does not know (line {at} of what is left)")
    return s, gone


def mirrored(files):
    """The files of a src/ (path in it: text) as the module's, and the modules left out."""
    out, gone = {}, []
    for path, text in files.items():
        try:
            text, names = stripped(text)
        except Odd as e:
            raise Odd(f"{path}: {e}") from e
        home = path.parent if path.name in ("lib.rs", "mod.rs") else path.with_suffix("")
        gone += [home / n for n in names]
        out[path.with_name("mod.rs") if path == pathlib.PurePath("lib.rs") else path] = text
    left_out = lambda p: any(p == g.with_suffix(".rs") or g in p.parents for g in gone)
    return {p: t for p, t in out.items() if not left_out(p)}, gone


def write(to):
    """The core's module in the new folder `to`: what was left out."""
    src = CORE / "src"
    files = {pathlib.PurePath(p.relative_to(src)): p.read_text() for p in sorted(src.rglob("*.rs"))}
    out, gone = mirrored(files)
    to.mkdir(parents=True)  # refuses one that is there
    for p, text in out.items():
        (to / p).parent.mkdir(parents=True, exist_ok=True)
        (to / p).write_text(text)
    subprocess.run(["rustfmt", "--edition", EDITION, "--config-path", ROOT, to / "mod.rs"], check=True)
    return gone


def check():
    """The module in a crate that has no feature, as its host: every warning an error."""
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="mirror-", dir=ROOT / "target") as tmp:
        host = pathlib.Path(tmp)
        write(host / "src/untessellator")
        (host / "src/lib.rs").write_text("pub mod untessellator;\n")
        (host / "clippy.toml").write_text((CORE / "clippy.toml").read_text())
        lints = re.search(r"^\[workspace\.lints\.clippy\]\n(?:[^\[].*\n|\n)*", (ROOT / "Cargo.toml").read_text(), re.M)
        (host / "Cargo.toml").write_text(
            f'[package]\nname = "mirror-host"\nversion = "0.0.0"\nedition = "{EDITION}"\n\n[lints]\nworkspace = true\n\n[workspace]\n\n'
            + lints[0]
        )
        return subprocess.run(
            ["cargo", "clippy", "--quiet", "--all-targets", "--target-dir", ROOT / "target/mirror", "--", "-D", "warnings"], cwd=host
        ).returncode


def main(args):
    if len(args) != 1 or args[0] in ("-h", "--help") or (args[0].startswith("-") and args[0] != "--check"):
        print(__doc__, file=sys.stderr)
        return 2
    try:
        if args[0] == "--check":
            return check()
        gone = write(pathlib.Path(args[0]))
    except (Odd, FileExistsError, FileNotFoundError, subprocess.CalledProcessError) as e:
        print(f"mirror.py: {e}", file=sys.stderr)
        return 1
    print("written to", args[0], "without", ", ".join(map(str, gone)))
    print("of", subprocess.run(["git", "describe", "--tags", "--always", "--dirty"], cwd=ROOT, capture_output=True, text=True).stdout.strip())
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
