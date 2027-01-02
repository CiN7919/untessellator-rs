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
        self.left('#[cfg_attr(feature = "x", inline)]\nfn a() {}\n', "fn a() {}\n")

    def test_a_gate_in_an_unknown_form_is_an_error(self):
        for source in ('#[cfg(any(feature = "x", test))]\nfn a() {}', '#[cfg(all(test, feature = "x"))]\nfn a() {}', 'if cfg!(feature = "x") {}',
                       '#![cfg(feature = "x")]\nfn a() {}'):
            with self.assertRaises(Odd):
                stripped(source)

    def test_a_wrapped_attribute_goes_too(self):
        self.left(f'#[derive(\n    Debug,\n)]\n{GATE}\nstruct B;\nstruct C;\n', "struct C;\n")
        self.left(f'#[doc = "]"]\n{GATE}\nstruct B;\nstruct C;\n', "struct C;\n")

    def test_a_gate_told_of_in_a_comment_or_a_string_is_none(self):
        for source in (f"/// Use {GATE} to gate.\nfn a() {{}}\nfn b() {{}}\n", f"/* {GATE} */\nfn a() {{}}\n", f"let a = r#\"{GATE}\"#;\n"):
            self.left(source, source)

    def test_what_is_before_the_gated_item_stays(self):
        self.left(f"#[inline] fn keep() {{}}\n{GATE}\nfn a() {{}}\nfn b() {{}}\n", "#[inline] fn keep() {}\nfn b() {}\n")
        self.left(f"struct S {{\n    a: u8, // of a\n    {GATE}\n    b: u8, // of b\n    c: u8,\n}}\n", "struct S {\n    a: u8, // of a\n    c: u8,\n}\n")
        self.left(f"//! Of the file.\n{GATE}\nmod_a!();\nfn b() {{}}\n", "//! Of the file.\nfn b() {}\n")
        self.left(f"// a section\n\n{GATE}\nfn a() {{}}\nfn b() {{}}\n", "// a section\n\nfn b() {}\n")

    def test_less_than_is_no_bracket(self):
        self.left(f"S {{ {GATE} a: b < c, d: 1, ..e }}", "S { d: 1, ..e }")
        self.left(f"S {{ {GATE} a: b < c, d: e > f, g }}", "S { d: e > f, g }")
        self.left(f"S {{ {GATE} a: 1 << c, d: e >> f, g }}", "S { d: e >> f, g }")

    def test_struct_patterns(self):
        self.left(f"match a {{ {GATE} A::B {{ c }} => d, _ => g, }}", "match a { _ => g, }")
        self.left(f"match a {{ {GATE} A {{ c }} | B {{ c }} if c {{ }} == d => {{ e }} _ => g, }}", "match a { _ => g, }")
        self.left(f"match a {{ {GATE} A => if b {{ c }} else {{ d }}, _ => g, }}", "match a { _ => g, }")
        self.left(f"{{ {GATE} if let S {{ a }} = b {{ c(); }} d(); }}", "{ d(); }")
        self.left(f"{{ {GATE} for S {{ a }} in b {{ c(); }} *d = 1; }}", "{ *d = 1; }")
        self.left(f"{{ {GATE} if a {{ b(); }} if c {{ d(); }} }}", "{ if c { d(); } }")

    def test_a_turbofish(self):
        self.left(f"{{ {GATE} foo::<A, B>(x); d(); }}", "{ d(); }")
        self.left(f"{GATE}\nimpl A<{{ N + 1 }}> for B {{\n}}\nfn d() {{}}\n", "fn d() {}\n")

    def test_a_block_in_a_condition_is_an_error(self):
        for source in ("if let Some(v) = match y { _ => z } { b(); }", "if unsafe { a() } { b(); }", "if { x } && y { b(); }", "if x == { y } { b(); }",
                       "for a in if b { c } else { d } { e(); }", "if a { b(); } else if match c { _ => d } { e(); }", "if let S { a } = match b { _ => c } { d(); }"):
            with self.assertRaises(Odd, msg=source):
                stripped(f"{{ {GATE} {source} f(); }}")

    def test_conditions_without_a_block(self):
        for source in ("if a { b(); } else if c(match d { _ => e }) { f(); } else { g(); }", "for i in 0.. { a(); }", "while a[{ 1 }]? { b(); }",
                       "'a: loop { b(); }", "if let S { a } = b && let T { c } = d { e(); }", "match a { _ => match b { _ => {} } }"):
            self.left(f"{{ {GATE} {source} {{ h() }} }}", "{ { h() } }")

    def test_a_const_block(self):
        self.left(f"{{ {GATE} const {{ a() }} b(); }}", "{ b(); }")

    def test_a_statement_that_begins_with_a_type(self):
        self.left(f"{{ {GATE} <A as B<C, D>>::e(); g(); }}", "{ g(); }")

    def test_a_gate_in_a_header_is_an_error(self):
        for source in (f"fn f<A, {GATE} B>(x: u8) {{ a(); }} fn g() {{}}", f"pub struct S<{GATE} A, B>(A, B);", f"mod m {{ impl<A, {GATE} B> C<A, B> for D {{}} }}",
                       f"fn f<A>(a: [A; 2]) where A: B, {GATE} A: C {{}}", f"type T<A, {GATE} B> = C;"):
            with self.assertRaises(Odd, msg=source):
                stripped(source)
        self.left(f"struct S {{ a: fn(u8), {GATE} b: u8, c: impl D }}", "struct S { a: fn(u8), c: impl D }")
        self.left(f"struct S(fn(u8), {GATE} B, C);", "struct S(fn(u8), C);")

    def test_a_cast_to_a_generic_type(self):
        self.left(f"S {{ {GATE} a: b as P<A, B>, d: 1 }}", "S { d: 1 }")
        self.left(f"S {{ {GATE} a: b as *const c::P<A, Q<B, C>>, d: 1 }}", "S { d: 1 }")
        self.left(f"S {{ {GATE} a: (b as u8) < c, d: e > f }}", "S { d: e > f }")

    def test_an_arm_that_begins_with_a_bar(self):
        for body in ("{ 5 }", "{ 5 },", "if b { 5 } else { 6 }", "if let S { a } | T { a } = b { 5 } else { 6 }", "match b { _ => 5 }", "unsafe { 5 }"):
            self.left(f"match a {{ {GATE} 1 => {body} | 2 => 6, _ => 7 }}", "match a { | 2 => 6, _ => 7 }")
        self.left(f"{{ {GATE} for S {{ a }} | T {{ a }} in b {{ c(); }} d(); }}", "{ d(); }")

    def test_closures_and_arms_with_no_comma(self):
        self.left(f"S {{ {GATE} a: |x, y| x + y, b: c || d, e }}", "S { b: c || d, e }")
        self.left(f"f({GATE} move |x: M<A, B>, y| x, || c, d)", "f(|| c, d)")
        self.left(f"match a {{ {GATE} | A | B => match b {{ C => 1, _ => 2 }} D => 3, }}", "match a { D => 3, }")
        self.left(f"match a {{ {GATE} A if b < c => S {{ d }}, D => 3, }}", "match a { D => 3, }")
        self.left(f"{{ {GATE} match a {{ _ => b }}.c(d); e }}", "{ e }")

    def test_types(self):
        self.left(f"{GATE}\nfn a<A, B>(a: A) -> M<A, B>\nwhere\n    A: F<B, C>,\n{{\n}}\nfn d() {{}}\n", "fn d() {}\n")
        self.left(f"fn a<A, B>({GATE} a: M<A, B>, b: B) {{}}", "fn a<A, B>(b: B) {}")
        self.left(f"struct S({GATE} M<A, B>, C);", "struct S(C);")
        self.left(f"enum E {{ {GATE} A = 1 << 2, B {{ {GATE} a: M<A, B>, b: u8 }}, {GATE} C(D), F }}", "enum E { B { b: u8 }, F }")

    def test_a_block_before_another_statement_keeps_its_braces(self):
        self.left(f"{{ {NOT} {{ a() }} b(); }}", "{ { a() } b(); }")

    def test_several_attributes_given_by_a_feature(self):
        self.left('#[cfg_attr(not(feature = "x"), inline, allow(a, b), doc = "c, d")]\nfn a() {}\n', '#[inline]#[allow(a, b)]#[doc = "c, d"]\nfn a() {}\n')

    def test_a_module_not_at_the_top_or_with_a_path_is_an_error(self):
        for source in (f"mod inl {{ {GATE} mod a; }}", f'{GATE}\n#[path = "b.rs"]\nmod a;', f'#[path = "b.rs"]\n{GATE}\nmod a;'):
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
