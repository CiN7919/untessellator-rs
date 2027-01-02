#!/usr/bin/env python3
"""What ci/mirror.py leaves of each form of gate: python3 ci/mirror_test.py (the gate runs it)."""
import pathlib
import sys
import unittest

sys.dont_write_bytecode = True
from mirror import Odd, mirrored, stripped  # noqa: E402

GATE = '#[cfg(feature = "x")]'
NOT = '#[cfg(not(feature = "x"))]'


class Mirror(unittest.TestCase):
    def left(self, source, kept):
        self.assertEqual(stripped(source)[0], kept)

    def test_an_item_goes_with_its_comments_and_attributes(self):
        self.left(f"fn a() {{}}\n\n/// Of x.\n// so\n#[inline]\n{GATE}\n#[test]\nfn b() {{\n    c(\"}}\", '}}'); // }}\n}}\nfn d() {{}}\n", "fn a() {}\n\nfn d() {}\n")

    def test_commas_in_generics_end_no_item(self):
        for item in ("fn b<A, B>(a: A, b: B) -> (A, B) { (a, b) }", "impl<A, B> T<A, B> for C {\n}", "pub(crate) struct S<A, B>(A, B);",
                     "pub const fn n<A, B>() {}", "pub const N: [T<A, B>; 2] = [{ 1 }, 2];", "type T = M<A, B>;"):
            self.left(f"{GATE}\n{item}\nfn d() {{}}\n", "fn d() {}\n")

    def test_a_use_or_a_let_ends_at_its_semicolon(self):
        self.left(f"{GATE}\npub use a::{{b, c}};\nuse d;\n", "use d;\n")
        self.left(f"{GATE}\nlet a = if b {{ c }} else {{ d }};\ne();\n", "e();\n")

    def test_fields_arms_and_elements(self):
        self.left(f"struct S {{\n    a: u8,\n    /// Of x.\n    {GATE}\n    pub b: M<K, fn(u8) -> V>,\n    c: u8,\n}}\n", "struct S {\n    a: u8,\n    c: u8,\n}\n")
        self.left(f"S {{\n    {GATE}\n    b: B {{ c, d }},\n    e,\n}}", "S {\n    e,\n}")
        self.left(f"match a {{\n    {GATE}\n    A::B => c(d, e)?,\n    {GATE}\n    A::C => {{ f }}\n    _ => g,\n}}", "match a {\n    _ => g,\n}")
        self.left(f"&[\n    {GATE}\n    A::B,\n    C,\n]", "&[\n    C,\n]")

    def test_the_last_element_without_a_comma(self):
        self.left(f"f(a, {GATE} b)", "f(a, )")

    def test_an_expression_goes_whole(self):
        self.left(f"{{\n    {GATE}\n    if a {{\n        b;\n    }} else {{\n        c;\n    }}\n    d\n}}", "{\n    d\n}")

    def test_what_is_there_without_the_feature_stays(self):
        self.left(f"{NOT}\nlet a = 1;\n", "let a = 1;\n")
        self.left(f"{{\n    {NOT}\n    {{\n        false\n    }}\n}}", "{\n    false\n}")
        self.left(f"{NOT}\n{{\n    a;\n}}\n", "{\n    a;\n}\n")

    def test_attributes_given_by_a_feature(self):
        self.left('#![cfg_attr(\n    not(feature = "x"),\n    allow(dead_code, reason = "so")\n)]\n', '#![allow(dead_code, reason = "so")]\n')
        self.left('#[cfg_attr(feature = "x", inline)]\nfn a() {}\n', "\nfn a() {}\n")

    def test_a_gate_in_an_unknown_form_is_an_error(self):
        for source in ('#[cfg(any(feature = "x", test))]\nfn a() {}', '#[cfg(all(test, feature = "x"))]\nfn a() {}', 'if cfg!(feature = "x") {}',
                       '#![cfg(feature = "x")]\nfn a() {}'):
            with self.assertRaises(Odd):
                stripped(source)

    def test_a_module_goes_with_its_files(self):
        p = pathlib.PurePath
        files = {p("lib.rs"): f"{GATE}\npub mod a;\npub mod b;\n", p("a.rs"): "mod in_a;", p("a/in_a.rs"): "", p("b.rs"): f"{GATE}\nmod c;\nmod d;\n",
                 p("b/c.rs"): "", p("b/c/e.rs"): "", p("b/d.rs"): "", p("c.rs"): "another"}
        out, gone = mirrored(files)
        self.assertEqual(out, {p("mod.rs"): "pub mod b;\n", p("b.rs"): "mod d;\n", p("b/d.rs"): "", p("c.rs"): "another"})
        self.assertEqual(gone, [p("a"), p("b/c")])


if __name__ == "__main__":
    unittest.main()
