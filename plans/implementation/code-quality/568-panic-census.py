#!/usr/bin/env python3
"""Plan 568 panic-site extractor.

Lists `.expect(`, `.expect_err(`, `.unwrap(`, and `.unwrap_err(` in the
scoped library crates and splits them into production code versus
test-only code. It does not classify category A versus B: that judgment
is recorded in `568-panic-census.md`. It does not fail on a count, so
unrelated churn cannot turn it into a red check.

Production means the call is compiled into the library. Test-only means
the call sits in `crates/<crate>/tests/` or under a `#[cfg(...)]` item
that is false whenever `test` is false (other cfg atoms are treated as
true, so `#[cfg(any(test, feature = "x"))]` stays in the production
list). Strings, comments, and `unwrap_or*` / `expect_err` lookalikes are
not calls.

Run from the repo root:

    python3 plans/implementation/code-quality/568-panic-census.py
    python3 plans/implementation/code-quality/568-panic-census.py --self-test
"""

from __future__ import annotations

import argparse
import sys
from dataclasses import dataclass
from pathlib import Path

CRATES = (
    "i2pr-netdb",
    "i2pr-client",
    "i2pr-tunnel",
    "i2pr-api",
    "i2pr-i2pcontrol",
    "i2pr-service-tunnels",
    "i2pr-proto",
)

CALLS = ("expect", "expect_err", "unwrap", "unwrap_err")

IDENT_START = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_")
IDENT_CONT = IDENT_START | set("0123456789")


@dataclass(frozen=True)
class Site:
    crate: str
    path: str
    line: int
    kind: str
    text: str
    production: bool


def _skip_ws_and_comments(text: str, i: int) -> int:
    n = len(text)
    while i < n:
        if text[i] in " \t\r\n":
            i += 1
            continue
        if text.startswith("//", i):
            nl = text.find("\n", i)
            i = n if nl < 0 else nl + 1
            continue
        if text.startswith("/*", i):
            end = text.find("*/", i + 2)
            i = n if end < 0 else end + 2
            continue
        break
    return i


def _cfg_test_only(expr: str) -> bool:
    """True when `cfg(expr)` is false for every production build.

    `test` is false. Every other atom, including `feature = "..."`, is
    assumed true so a cfg that can hold without `test` stays production.
    """

    tokens = _cfg_tokens(expr)
    node, pos = _parse_cfg(tokens, 0)
    if pos != len(tokens):
        # Unparsed tail: fail closed into the production set.
        return False
    return not _eval_cfg(node, test=False)


def _cfg_tokens(expr: str) -> list[str]:
    out: list[str] = []
    i = 0
    n = len(expr)
    while i < n:
        ch = expr[i]
        if ch.isspace():
            i += 1
            continue
        if ch in "(),=":
            out.append(ch)
            i += 1
            continue
        if ch == '"':
            j = i + 1
            while j < n and expr[j] != '"':
                if expr[j] == "\\":
                    j += 2
                else:
                    j += 1
            out.append(expr[i : j + 1])
            i = j + 1
            continue
        if ch in IDENT_START:
            j = i + 1
            while j < n and expr[j] in IDENT_CONT:
                j += 1
            out.append(expr[i:j])
            i = j
            continue
        # Unknown character: keep it so the parser fails closed.
        out.append(ch)
        i += 1
    return out


def _parse_cfg(tokens: list[str], i: int) -> tuple[object, int]:
    if i >= len(tokens):
        return ("atom", "?"), i
    tok = tokens[i]
    if tok in {"all", "any", "not"} and i + 1 < len(tokens) and tokens[i + 1] == "(":
        args: list[object] = []
        i += 2
        if i < len(tokens) and tokens[i] != ")":
            while True:
                node, i = _parse_cfg(tokens, i)
                args.append(node)
                if i < len(tokens) and tokens[i] == ",":
                    i += 1
                    continue
                break
        if i < len(tokens) and tokens[i] == ")":
            i += 1
        return (tok, args), i
    if tok in IDENT_START or (tok and tok[0] in IDENT_START):
        if i + 2 < len(tokens) and tokens[i + 1] == "=":
            return ("eq", tok, tokens[i + 2]), i + 3
        return ("atom", tok), i + 1
    return ("atom", tok), i + 1


def _eval_cfg(node: object, test: bool) -> bool:
    kind = node[0]
    if kind == "atom":
        return test if node[1] == "test" else True
    if kind == "eq":
        return True
    if kind == "not":
        return not _eval_cfg(node[1][0], test) if node[1] else True
    if kind == "all":
        return all(_eval_cfg(arg, test) for arg in node[1])
    if kind == "any":
        return any(_eval_cfg(arg, test) for arg in node[1]) if node[1] else False
    return True


def _attribute_is_test_only(body: str) -> bool:
    body = body.strip()
    if body.startswith("cfg_attr"):
        return False
    if not body.startswith("cfg"):
        return False
    rest = body[3:].lstrip()
    if not rest.startswith("(") or not rest.endswith(")"):
        return False
    return _cfg_test_only(rest[1:-1])


def _line_at(text: str, index: int) -> int:
    return text.count("\n", 0, index) + 1


def _line_text(text: str, index: int) -> str:
    start = text.rfind("\n", 0, index) + 1
    end = text.find("\n", index)
    if end < 0:
        end = len(text)
    return text[start:end].strip()


class Scanner:
    def __init__(self, text: str, crate: str, path: str) -> None:
        self.text = text
        self.crate = crate
        self.path = path
        self.n = len(text)
        self.i = 0
        self.brace = 0
        self.paren = 0
        self.bracket = 0
        self.test_frames: list[int] = []
        self.sites: list[Site] = []

    def production_here(self) -> bool:
        return not self.test_frames

    def scan(self) -> list[Site]:
        while self.i < self.n:
            self._skip_ignorable()
            if self.i >= self.n:
                break
            if self.text.startswith("#[", self.i) or self.text.startswith("#![", self.i):
                self._attributes()
                continue
            self._code_char()
        return self.sites

    def _skip_ignorable(self) -> None:
        while self.i < self.n:
            ch = self.text[self.i]
            if ch in " \t\r\n":
                self.i += 1
                continue
            if self.text.startswith("//", self.i):
                self._line_comment()
                continue
            if self.text.startswith("/*", self.i):
                self._block_comment()
                continue
            break

    def _line_comment(self) -> None:
        nl = self.text.find("\n", self.i)
        self.i = self.n if nl < 0 else nl + 1

    def _block_comment(self) -> None:
        end = self.text.find("*/", self.i + 2)
        self.i = self.n if end < 0 else end + 2

    def _attributes(self) -> None:
        """Consume a run of outer attributes and, when they gate on test, the item."""
        bodies: list[str] = []
        while self.i < self.n and (
            self.text.startswith("#[", self.i) or self.text.startswith("#![", self.i)
        ):
            inner = self.text.startswith("#![", self.i)
            self.i += 3 if inner else 2
            end = self._matching_bracket()
            bodies.append(self.text[self.i : end - 1] if end > self.i else "")
            self.i = end
            self._skip_ignorable()
            # Doc comments between attributes stay with the item.
            while self.i < self.n and (
                self.text.startswith("///", self.i)
                or self.text.startswith("//!", self.i)
                or self.text.startswith("/**", self.i)
            ):
                if self.text.startswith("/**", self.i):
                    self._block_comment()
                else:
                    self._line_comment()
                self._skip_ignorable()
        test_only = any(_attribute_is_test_only(body) for body in bodies)
        if test_only:
            self._test_item()

    def _matching_bracket(self) -> int:
        depth = 1
        i = self.i
        text = self.text
        n = self.n
        while i < n and depth:
            ch = text[i]
            if ch == "/" and text.startswith("//", i):
                nl = text.find("\n", i)
                i = n if nl < 0 else nl + 1
                continue
            if ch == "/" and text.startswith("/*", i):
                end = text.find("*/", i + 2)
                i = n if end < 0 else end + 2
                continue
            if ch == '"':
                i = _end_string(text, i)
                continue
            if ch == "'":
                i = _end_char_or_lifetime(text, i)
                continue
            if ch == "[":
                depth += 1
            elif ch == "]":
                depth -= 1
            i += 1
        return i

    def _test_item(self) -> None:
        """Skip one test-only item, recording calls inside it as non-production.

        The item ends at `;` or at the `}` matching the first `{`, both
        measured at the depth where the item started. Nested blocks stay
        inside the item.
        """
        base_brace = self.brace
        base_paren = self.paren
        base_bracket = self.bracket
        opened = False
        while self.i < self.n:
            self._skip_code_trivia_recording(production=False)
            if self.i >= self.n:
                break
            ch = self.text[self.i]
            if not opened and ch == "#" and self.text.startswith("#[", self.i):
                # A further attribute on the same item (`#[cfg(test)] #[allow(..)] fn`).
                # The caller already decided the item is test-only; consume attrs.
                self._attributes_keep_test()
                continue
            if ch == "{":
                if (
                    not opened
                    and self.brace == base_brace
                    and self.paren == base_paren
                    and self.bracket == base_bracket
                ):
                    opened = True
                    self.test_frames.append(base_brace)
                self.brace += 1
                self.i += 1
                continue
            if ch == "}":
                self.brace -= 1
                self.i += 1
                if opened and self.brace == base_brace:
                    if self.test_frames and self.test_frames[-1] == base_brace:
                        self.test_frames.pop()
                    return
                continue
            if ch == "(":
                self.paren += 1
                self.i += 1
                continue
            if ch == ")":
                self.paren = max(0, self.paren - 1)
                self.i += 1
                continue
            if ch == "[":
                self.bracket += 1
                self.i += 1
                continue
            if ch == "]":
                self.bracket = max(0, self.bracket - 1)
                self.i += 1
                continue
            if (
                ch == ";"
                and not opened
                and self.brace == base_brace
                and self.paren == base_paren
                and self.bracket == base_bracket
            ):
                self.i += 1
                return
            if ch == ".":
                self._maybe_call(production=False)
                continue
            self.i += 1

    def _attributes_keep_test(self) -> None:
        while self.i < self.n and self.text.startswith("#[", self.i):
            self.i += 2
            self.i = self._matching_bracket()
            self._skip_ignorable()

    def _skip_code_trivia_recording(self, production: bool) -> None:
        while self.i < self.n:
            if self.text[self.i] in " \t\r\n":
                self.i += 1
                continue
            if self.text.startswith("//", self.i):
                self._line_comment()
                continue
            if self.text.startswith("/*", self.i):
                self._block_comment()
                continue
            if self.text[self.i] == '"':
                self.i = _end_string(self.text, self.i)
                continue
            if self.text[self.i] == "'":
                self.i = _end_char_or_lifetime(self.text, self.i)
                continue
            break

    def _code_char(self) -> None:
        ch = self.text[self.i]
        if ch == "{":
            self.brace += 1
            self.i += 1
            return
        if ch == "}":
            self.brace -= 1
            self.i += 1
            while self.test_frames and self.brace == self.test_frames[-1]:
                # A test frame is popped by `_test_item`. Reaching here means
                # the braces drifted; drop the frame rather than swallow the
                # rest of the file.
                self.test_frames.pop()
            return
        if ch == "(":
            self.paren += 1
            self.i += 1
            return
        if ch == ")":
            self.paren = max(0, self.paren - 1)
            self.i += 1
            return
        if ch == "[":
            self.bracket += 1
            self.i += 1
            return
        if ch == "]":
            self.bracket = max(0, self.bracket - 1)
            self.i += 1
            return
        if ch == '"':
            self.i = _end_string(self.text, self.i)
            return
        if ch == "'":
            self.i = _end_char_or_lifetime(self.text, self.i)
            return
        if ch == ".":
            self._maybe_call(production=self.production_here())
            return
        self.i += 1

    def _maybe_call(self, production: bool) -> None:
        start = self.i
        j = self.i + 1
        while j < self.n and self.text[j] in " \t\r\n":
            j += 1
        name_start = j
        if j >= self.n or self.text[j] not in IDENT_START:
            self.i += 1
            return
        j += 1
        while j < self.n and self.text[j] in IDENT_CONT:
            j += 1
        name = self.text[name_start:j]
        k = j
        while k < self.n and self.text[k] in " \t\r\n":
            k += 1
        if name in CALLS and k < self.n and self.text[k] == "(":
            self.sites.append(
                Site(
                    crate=self.crate,
                    path=self.path,
                    line=_line_at(self.text, start),
                    kind=name,
                    text=_line_text(self.text, start),
                    production=production,
                )
            )
        self.i += 1


def _end_string(text: str, i: int) -> int:
    """Return the index just past a string that starts at `i` (on the quote)."""
    n = len(text)
    hashes = 0
    j = i
    # Byte-string and raw-string prefixes sit immediately before the quote.
    prefix = i
    while prefix > 0 and text[prefix - 1] in IDENT_CONT:
        prefix -= 1
    head = text[prefix:i]
    raw = "r" in head.lower() or head.lower().endswith("r")
    if raw:
        while j + 1 < n and text[j + 1] == "#":
            hashes += 1
            j += 1
        # `j` is on the last `#` or still on the opening quote when hashes == 0.
        # The opening quote is at `i`; raw form is r#*" ... "#*.
        # Re-scan: opening quote, then `hashes` of `#` are AFTER the quote
        # only for r"..." which has hashes 0. For r#"..."# the `#` is before
        # the quote. This function is called with `i` on the quote, and the
        # caller has not consumed a prefix. Raw detection via the prefix
        # before the quote: `r"`, `r#"..."#`, `br#"..."#`.
    # Restart with the actual raw-string rule.
    return _end_string_at_quote(text, i)


def _end_string_at_quote(text: str, quote: int) -> int:
    n = len(text)
    prefix = quote
    while prefix > 0 and text[prefix - 1] in IDENT_CONT | set("#"):
        prefix -= 1
    head = text[prefix:quote]
    raw = "r" in head.lower()
    hashes = head.count("#")
    i = quote + 1
    if not raw:
        while i < n:
            if text[i] == "\\":
                i += 2
                continue
            if text[i] == '"':
                return i + 1
            i += 1
        return n
    closer = '"' + ("#" * hashes)
    end = text.find(closer, i)
    return n if end < 0 else end + len(closer)


def _end_char_or_lifetime(text: str, i: int) -> int:
    """Move past a char literal or a lifetime that starts at `'`.

    Returns the index just past the consumed text. A lifetime leaves the
    scanner on the character after the quote so the ident is still scanned;
    a char literal is consumed entirely.
    """
    n = len(text)
    if i + 1 >= n:
        return i + 1
    # Byte char: the quote is preceded by `b`.
    nxt = text[i + 1]
    if nxt == "\\":
        # '\n', '\u{...}', '\''
        j = i + 2
        if j < n and text[j] == "u" and j + 1 < n and text[j + 1] == "{":
            end = text.find("}", j)
            j = n if end < 0 else end + 1
        else:
            j += 1
        if j < n and text[j] == "'":
            return j + 1
        return i + 1
    if nxt == "'":
        # empty quote, treat as lifetime-like and step one
        return i + 1
    # 'x' is a char when the char after the content is a quote.
    if text[i + 1 : i + 3] == "''":
        return i + 1
    if i + 2 < n and text[i + 2] == "'" and nxt != "\\":
        return i + 3
    # Lifetime: consume the quote only.
    return i + 1


def scan_text(text: str, crate: str, path: str) -> list[Site]:
    return Scanner(text, crate, path).scan()


def scan_tree(root: Path) -> list[Site]:
    sites: list[Site] = []
    for crate in CRATES:
        src = root / "crates" / crate / "src"
        tests = root / "crates" / crate / "tests"
        for base, production_default in ((src, None), (tests, False)):
            if not base.is_dir():
                continue
            for path in sorted(base.rglob("*.rs")):
                text = path.read_text(encoding="utf-8")
                rel = path.relative_to(root).as_posix()
                found = scan_text(text, crate, rel)
                if production_default is False:
                    found = [
                        Site(
                            crate=site.crate,
                            path=site.path,
                            line=site.line,
                            kind=site.kind,
                            text=site.text,
                            production=False,
                        )
                        for site in found
                    ]
                sites.extend(found)
    return sites


def _summary(sites: list[Site]) -> str:
    lines = ["crate\tproduction\ttest_only\ttotal\texpect\tunwrap\texpect_err\tunwrap_err"]
    for crate in CRATES:
        rows = [site for site in sites if site.crate == crate]
        prod = [site for site in rows if site.production]
        test = [site for site in rows if not site.production]

        def kind_count(group: list[Site], kind: str) -> int:
            return sum(1 for site in group if site.kind == kind)

        lines.append(
            "\t".join(
                [
                    crate,
                    str(len(prod)),
                    str(len(test)),
                    str(len(rows)),
                    str(kind_count(rows, "expect")),
                    str(kind_count(rows, "unwrap")),
                    str(kind_count(rows, "expect_err")),
                    str(kind_count(rows, "unwrap_err")),
                ]
            )
        )
    lines.append(
        "\t".join(
            [
                "TOTAL",
                str(sum(site.production for site in sites)),
                str(sum(not site.production for site in sites)),
                str(len(sites)),
                str(sum(site.kind == "expect" for site in sites)),
                str(sum(site.kind == "unwrap" for site in sites)),
                str(sum(site.kind == "expect_err" for site in sites)),
                str(sum(site.kind == "unwrap_err" for site in sites)),
            ]
        )
    )
    return "\n".join(lines)


def _print_sites(sites: list[Site], production_only: bool) -> None:
    for site in sites:
        if production_only and not site.production:
            continue
        flag = "prod" if site.production else "test"
        print(f"{flag}\t{site.path}:{site.line}\t{site.kind}\t{site.text}")


def _self_test() -> None:
    cases = [
        (
            "prod unwrap",
            "fn f() { let x = Some(1); x.unwrap(); }\n",
            [("unwrap", 1, True)],
        ),
        (
            "test module",
            "fn f() { let x = Some(1); x.unwrap(); }\n#[cfg(test)]\nmod tests {\n fn t() { None::<u8>.unwrap(); }\n}\n",
            [("unwrap", 1, True), ("unwrap", 4, False)],
        ),
        (
            "test method beside prod method",
            "impl Foo {\n #[cfg(test)]\n fn t(&self) { self.x.unwrap(); }\n fn p(&self) { self.y.expect(\"y\"); }\n}\n",
            [("unwrap", 3, False), ("expect", 4, True)],
        ),
        (
            "string and comment",
            'fn f() {\n // x.unwrap()\n let s = ".unwrap()";\n let t = r#".expect("#);\n None::<u8>.expect("no");\n}\n',
            [("expect", 5, True)],
        ),
        (
            "unwrap_or is not a call",
            "fn f(x: Option<u8>) -> u8 { x.unwrap_or(1) }\n",
            [],
        ),
        (
            "expect_err and unwrap_err",
            "fn f(r: Result<u8, u8>) { r.unwrap_err(); r.expect_err(\"e\"); }\n",
            [("unwrap_err", 1, True), ("expect_err", 1, True)],
        ),
        (
            "cfg(not(test)) is production",
            "#[cfg(not(test))]\nfn f() { None::<u8>.unwrap(); }\n",
            [("unwrap", 2, True)],
        ),
        (
            "cfg(any(test, feature)) stays production",
            '#[cfg(any(test, feature = "x"))]\nfn f() { None::<u8>.unwrap(); }\n',
            [("unwrap", 2, True)],
        ),
        (
            "cfg(all(test, feature)) is test",
            '#[cfg(all(test, feature = "x"))]\nconst X: u8 = None::<u8>.unwrap();\n',
            [("unwrap", 2, False)],
        ),
        (
            "multiline expect",
            'fn f(x: Option<u8>) {\n x\n .expect(\n "msg"\n );\n}\n',
            [("expect", 3, True)],
        ),
        (
            "nested block does not leak",
            "#[cfg(test)]\nfn t() { { { None::<u8>.unwrap(); } } }\nfn p() { None::<u8>.expect(\"p\"); }\n",
            [("unwrap", 2, False), ("expect", 3, True)],
        ),
        (
            "lifetime and char do not desync",
            "fn f<'a>(s: &'a str) -> u8 { let c = 'x'; None::<u8>.unwrap() }\n",
            [("unwrap", 1, True)],
        ),
        (
            "test fn inside production fn body is test",
            "fn outer() {\n #[cfg(test)]\n { None::<u8>.unwrap(); }\n None::<u8>.expect(\"p\");\n}\n",
            [("unwrap", 3, False), ("expect", 4, True)],
        ),
        (
            "allow plus cfg test",
            "#[cfg(test)]\n#[allow(dead_code)]\nfn t() { None::<u8>.unwrap(); }\n",
            [("unwrap", 3, False)],
        ),
    ]
    failed = 0
    for name, source, expected in cases:
        found = [
            (site.kind, site.line, site.production) for site in scan_text(source, "t", "t.rs")
        ]
        if found != expected:
            failed += 1
            print(f"FAIL {name}\n  expected {expected}\n  found    {found}", file=sys.stderr)
    # cfg helper spot checks
    checks = [
        ("test", True),
        ("not(test)", False),
        ('any(test, feature = "x")', False),
        ('all(test, feature = "x")', True),
        ("all(test, not(unix))", True),
        ("unix", False),
    ]
    for expr, want in checks:
        got = _cfg_test_only(expr)
        if got != want:
            failed += 1
            print(f"FAIL cfg {expr}: got {got} want {want}", file=sys.stderr)
    if failed:
        raise SystemExit(f"{failed} self-test(s) failed")
    print(f"self-test ok ({len(cases)} snippets, {len(checks)} cfg expressions)")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument(
        "--production-only",
        action="store_true",
        help="print only calls compiled into the library",
    )
    parser.add_argument(
        "--summary-only",
        action="store_true",
        help="print the per-crate table and no sites",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[3],
        help="repository root (default: three parents above this script)",
    )
    args = parser.parse_args()
    if args.self_test:
        _self_test()
        return
    sites = scan_tree(args.root)
    print(_summary(sites))
    if not args.summary_only:
        print()
        _print_sites(sites, args.production_only)


if __name__ == "__main__":
    main()
