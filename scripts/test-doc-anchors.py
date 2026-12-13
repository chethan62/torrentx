#!/usr/bin/env python3
"""Tests for scripts/check-doc-anchors.py.

Run: ./scripts/test-doc-anchors.py   (exit 0 = pass)

The script's name has a hyphen, so it cannot be imported by name; load it from
its path instead.
"""
import importlib.util
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location(
    "check_doc_anchors", HERE / "check-doc-anchors.py"
)
assert spec and spec.loader
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


def test_an_ambiguous_link_warns_but_does_not_fail():
    text = "## Foo\n\n[a](#foo)\n\n## Foo\n"
    broken, warnings, checked = mod.scan(text)
    assert not broken, broken
    assert checked == 1, checked
    assert len(warnings) == 1, warnings
    assert "ambiguous" in warnings[0] and "1, 5" in warnings[0], warnings[0]


def test_duplicate_headings_nobody_links_to_stay_silent():
    # CHANGELOG repeats ### Added under every release; warning there is noise.
    text = "### Added\n\nx\n\n### Added\n\ny\n"
    broken, warnings, checked = mod.scan(text)
    assert not broken and not warnings, (broken, warnings)
    assert checked == 0, checked


def test_a_link_to_no_heading_is_broken():
    broken, warnings, checked = mod.scan("## Foo\n\n[a](#bar)\n")
    assert len(broken) == 1 and not warnings, (broken, warnings)
    assert broken[0].startswith("3 -> #bar"), broken[0]
    assert checked == 1


def test_code_spans_and_fences_are_examples_not_links():
    text = "## Foo\n\n`](#nope)`\n\n```\n](#nope)\n```\n"
    broken, warnings, checked = mod.scan(text)
    assert not broken and not warnings, (broken, warnings)
    assert checked == 0, checked


def test_the_slug_matches_github():
    assert mod.slug("Filters & sorting") == "filters--sorting"
    assert mod.slug("Filters (apply within results)") == "filters-apply-within-results"
    assert mod.slug("  Spaced  out  ") == "spaced--out"


def main() -> int:
    tests = [v for k, v in sorted(globals().items()) if k.startswith("test_")]
    failed = 0
    for t in tests:
        try:
            t()
            print(f"  ok   {t.__name__}")
        except AssertionError as e:
            failed += 1
            print(f"  FAIL {t.__name__}: {e}")
    print(f"test-doc-anchors: {len(tests) - failed}/{len(tests)} passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
