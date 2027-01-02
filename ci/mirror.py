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

# comments, strings and characters: nothing in them is code
SKIP = re.compile(r'//[^\n]*|/\*.*?\*/|b?r(#*)".*?"\1|"(?:\\.|[^"\\])*"|\'(?:\\[^\']+|\\\'|[^\'\\])\'', re.S)
GATE = re.compile(r'#(!?)\[(cfg|cfg_attr)\(\s*(not\(\s*)?feature\s*=\s*"[\w-]+"\s*(?(3)\)\s*)(?=[,)])')
NAMED = re.compile(r'\bfeature\s*=\s*"')
VISIBLE = r"(?:pub(?:\([^)]*\))?\s+)?"
# what ends at its semicolon alone, and what ends there or with its block
TO_SEMICOLON = re.compile(VISIBLE + r"(?:let|use|static|type|const(?!\s+(?:(?:unsafe|async|extern)\b|fn\b|\{)))\b")
TO_BLOCK = re.compile(
    VISIBLE + r"(?:(?:const|async|unsafe|extern(?:\s+_+)?)\s+)*(?:(?:fn|struct|enum|trait|mod)\b|impl\b|union\s+\w|macro_rules\b)"
)
FIELD = re.compile(VISIBLE + r"\w+\s*:(?!:)")
# a statement (or an arm's body) that its block ends
BLOCKY = re.compile(r"(?:'\w+\s*:\s*)?(?:\{|(?:if|match|for|while|loop|unsafe|extern)\b|const\s*\{|[\w:]+!\s*\{)")
# one with a condition (or a list) before its block
CONDITION = re.compile(r"(?:'\w+\s*:\s*)?(?:if|match|for|while)\b")
MODULE = re.compile(VISIBLE + r"mod\s+(\w+)\s*;")
NO_OPERAND = re.compile(r"\b(?:move|return|break|else|in|if|while|match|async|static)$")


class Odd(Exception):
    """A source this does not know how to strip."""


def code(s):
    """`s` with its comments blank and its strings and characters as underscores, each as long as it was."""
    return SKIP.sub(lambda m: (" " if m[0].startswith(("//", "/*")) else "_") * len(m[0]), s)


def closing(c, i):
    """Past the bracket that closes the one at i, in code()'s text."""
    depth = 0
    for m in re.compile(r"[()\[\]{}]").finditer(c, i):
        depth += 1 if m[0] in "([{" else -1
        if depth == 0:
            return m.end()
    raise Odd("a bracket is never closed")


def past_blank(c, i):
    """Past the blanks and the attributes at i."""
    while True:
        i = re.compile(r"\s*").match(c, i).end()
        if not c.startswith("#[", i):
            return i
        i = closing(c, i + 1)


def around(c, i):
    """The places of the brackets open at i, the innermost last."""
    opened = []
    for m in re.compile(r"[()\[\]{}]").finditer(c, 0, i):
        if m[0] in "([{":
            opened.append(m.start())
        elif opened:
            opened.pop()
    return opened


def holds_types(c, opened):
    """Whether the innermost of the open brackets holds types: a struct's fields, a variant's, a function's parameters."""
    header = lambda at: re.split(r"[;{}]", c[:at])[-1]
    if not opened:
        return False
    at = opened[-1]
    if c[at] == "[":
        return False
    if re.search(r"\b(?:struct|union)\s+\w+", header(at)):
        return True
    if c[at] == "(" and re.search(r"\bfn\s+\w+\s*(?:<.*>)?\s*$", header(at), re.S):
        return True
    return len(opened) > 1 and c[opened[-2]] == "{" and bool(re.search(r"\benum\s+\w+", header(opened[-2])))


def marks(c, i, types):
    """What can end an item, from i on and outside every bracket: (mark, its place, past it), the mark one of `;`, `,`, `=>`,
    `{` (a whole block) and `)` (the bracket around it all closes, or the text ends). In types each `<` is a bracket; elsewhere
    only a path's is, any other being a comparison or a shift. No comma of a closure's parameters is a mark."""
    start, angles, closure = i, 0, False
    while i < len(c):
        ch = c[i]
        before = c[max(start, i - 200) : i].rstrip()
        cast = ch == "<" and re.search(r"\bas\s+(?:\*\s*(?:const|mut)\s+)?[\w:]+$", before)  # never compared without brackets
        operand = bool(re.search(r"[\w)\]}?]$", before)) and not NO_OPERAND.search(before)
        if ch in ")]}":
            break
        if ch in "([{":
            past = closing(c, i)
            if ch == "{" and angles == 0 and not closure:
                yield "{", i, past
            i = past
            continue
        if c.startswith("=>", i):
            closure = False
            yield "=>", i, i + 2
            i += 2
            continue
        if c.startswith(("->", "||"), i) or (operand and not types and not angles and not cast and c.startswith(("<<", "<="), i)):
            i += 2
            continue
        if ch == "|" and not types and (closure or not operand):
            closure = not closure
        elif ch == "<" and (types or angles or before.endswith("::") or cast or not operand):
            angles += 1
        elif ch == ">" and angles:
            angles -= 1
        elif ch == ";" or (ch == "," and angles == 0 and not closure):
            if angles:
                raise Odd("a `<` is never closed")
            yield ch, i, i + 1
        i += 1
    if angles:
        raise Odd("a `<` is never closed")
    yield ")", i, i


def outer(c):
    """Text with each closed group in it as one sign: `$` for a block, `_` for another."""
    group = re.compile(r"[(\[{][^()\[\]{}]*[)\]}]")
    while group.search(c):
        c = group.sub(lambda m: "$" if m[0][0] == "{" else "_", c)
    return c


def block_end(c, i):
    """Past the statement or the arm's body at i, which a block ends: past that, with its else's, and what is called on it."""
    called, condition = False, CONDITION.match(c, i)
    head = condition.end() if condition else i
    for mark, at, past in marks(c, i, False):
        if mark in ";,":
            return past
        if mark == ")":
            return at
        if mark == "{" and not called:
            if condition:  # the block after it, not one in it
                before = outer(c[head:at]).rstrip()
                if before.strip() != "else":
                    before = re.sub(r"^\s*else\s+if\b", "", before)
                    if re.search(r"\b(?:if|match|for|while|loop|unsafe|const|async|move)\b", before) or not re.search(r"(?:[\w$?]|\.\.)$", before):
                        raise Odd("a block inside a condition")
                head = past
            after = re.compile(r"\s*").match(c, past).end()
            if re.compile(r"[.?]").match(c, after):
                called = True
                continue
            if c[after : after + 1] in (";", ","):
                return after + 1
            # a pattern's braces: what follows is still the statement's, where after a body a `|` begins the next arm
            pattern = condition and re.search(r"\blet\b[^=]*$|^[^=]*\bfor\b(?!.*\bin\b)", outer(c[i:at]), re.S)
            if not re.compile(r"else\b|in\b|=(?![=>])|\|(?!\|)" if pattern else r"else\b").match(c, after):
                return past
    raise Odd("an item without an end")


def item_end(c, gate, i):
    """Past the item, field, arm, element or statement that begins at i (its other attributes first), its first at `gate`."""
    opened = around(c, i)
    i = past_blank(c, i)
    in_braces = not opened or c[opened[-1]] == "{"
    if in_braces:
        header = re.split(r"[;$]", outer(c[opened[-1] + 1 if opened else 0 : gate]))[-1]
        header = re.sub(r"^(?:\s|#!?_)+", "", header)
        if TO_BLOCK.match(header) or re.match(VISIBLE + r"type\b", header):
            raise Odd("a gate inside an item's header (a generic parameter, a bound)")
    if TO_SEMICOLON.match(c, i):
        while c[i : i + 1] != ";":
            if i >= len(c) or c[i] in ")]}":
                raise Odd("no semicolon ends an item")
            i = closing(c, i) if c[i] in "([{" else i + 1
        return i + 1
    if TO_BLOCK.match(c, i):
        for mark, at, past in marks(c, i, True):
            if mark in ";{":
                return past
            if mark == ")":
                raise Odd("an item without an end")
    types = holds_types(c, opened)
    if in_braces and not types and not FIELD.match(c, i):
        for mark, at, past in marks(c, i, False):
            if mark == "=>":  # an arm
                body = re.compile(r"\s*").match(c, past).end()
                if BLOCKY.match(c, body):
                    return block_end(c, body)
                i = body
                break
            if mark in ";,)":
                break
        else:
            raise Odd("an item without an end")
        if mark != "=>" and BLOCKY.match(c, i):
            return block_end(c, i)
    for mark, at, past in marks(c, i, types):
        if mark in ";,":
            return past
        if mark == ")":
            return at
    raise Odd("an item without an end")


def next_gate(s, c, i):
    """The first gate from i on, and where what it gates begins: at the first of the attributes and comments before it."""
    first, plain = None, True  # plain: only comments so far that document nothing
    while i < len(s):
        if blank := re.compile(r"\s+").match(s, i):
            if plain and blank[0].count("\n") > 1:
                first = None
            i = blank.end()
        elif (m := SKIP.match(s, i)) and m[0].startswith(("//", "/*")):
            if m[0].startswith(("//!", "/*!")):
                first = None
            elif first is not None or not s[s.rfind("\n", 0, i) + 1 : i].strip():
                plain = (first is None or plain) and not m[0].startswith(("///", "/**"))
                first = i if first is None else first
            i = m.end()
        elif c[i] == "#" and (m := GATE.match(s, i)):
            return m, i if first is None else first
        elif c.startswith("#[", i):
            first, plain = i if first is None else first, False
            i = closing(c, i + 1)
        else:
            first, plain = None, True
            i = m.end() if m else re.compile(r"\w+|.", re.S).match(s, i).end()
    return None, i


def listed(s):
    """The parts of `s` between its outer commas."""
    c, parts, start, i = code(s), [], 0, 0
    while i < len(c):
        if c[i] in "([{":
            i = closing(c, i)
            continue
        if c[i] == ",":
            parts.append(s[start:i])
            start = i + 1
        i += 1
    return [p.strip() for p in [*parts, s[start:]] if p.strip()]


def without_line(before, after):
    """The two joined, without the line between them where nothing is left on it but a comment."""
    if not before[before.rfind("\n") + 1 :].strip():
        if rest := re.compile(r"[ \t]*(?://[^\n]*)?(?:\n+|$)").match(after):
            return before[: before.rfind("\n") + 1] + after[rest.end() :]
        return before + after.lstrip(" \t")
    return before + after.lstrip()


def stripped(s):
    """`s` with every feature off, and the modules (by name) whose lines went."""
    gone, at = [], 0
    while True:
        c = code(s)
        m, at = next_gate(s, c, at)
        if not m:
            break
        end = closing(c, m.start() + len(m[1]) + 1)
        if m[2] == "cfg_attr":
            if m[3]:
                s = s[: m.start()] + "".join(f"#{m[1]}[{a}]" for a in listed(s[m.end() : end - 2])) + s[end:]
            else:
                s = without_line(s[: m.start()], s[end:])
        elif m[1]:
            raise Odd("a whole file behind a feature: gate its mod line instead")
        elif m[3]:
            start = re.compile(r"\s*").match(s, end).end()
            rest = s[start:]
            if rest.startswith("{"):
                # a block there only to carry the gate: what is in it, where that is the one expression its parent ends with
                past = closing(c, start) - start
                ends = re.compile(r"\s*\}").match(c, start + past)
                if ends and ";" not in rest[:past] and "//" not in rest[:past]:
                    rest = rest[1 : past - 1].strip() + rest[past:]
            s = s[: m.start()] + rest
        else:
            last, item = item_end(c, at, end), past_blank(c, end)
            if module := MODULE.fullmatch(c, item, last):
                if around(c, item):
                    raise Odd(f"the gated module {module[1]} is inside another item")
                if re.search(r"\bpath\s*=", c[at:item]):
                    raise Odd(f"the gated module {module[1]} has a path of its own")
                gone.append(module[1])
            s = without_line(s[:at], s[last:])
    for m in NAMED.finditer(s):
        if c[m.start()] == "f":
            raise Odd(f"a feature in a form this does not know (line {s[: m.start()].count(chr(10)) + 1} of what is left)")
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
