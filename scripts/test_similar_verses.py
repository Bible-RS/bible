"""Tests for scripts/similar-verses.py's model table and helpers; standard library only.

    python3 -m unittest -v scripts/test_similar_verses.py
"""

import contextlib
import importlib.util
import io
import re
import unittest
from pathlib import Path

_PATH = Path(__file__).with_name("similar-verses.py")
_spec = importlib.util.spec_from_file_location("similar_verses", _PATH)
assert _spec is not None and _spec.loader is not None
sv = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(sv)

ALLOWED_LICENCES = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause"}
MPNET = "sentence-transformers/paraphrase-multilingual-mpnet-base-v2"
E5 = "intfloat/multilingual-e5-large"
ROWS = [{"key": 1, "ref": "A 1:1", "text": "In the beginning"}, {"key": 2, "ref": "A 1:2", "text": "And the earth"}]


class ModelTable(unittest.TestCase):
    def test_every_model_is_pinned_to_a_commit(self):
        for name, spec in sv.MODELS.items():
            with self.subTest(name):
                self.assertRegex(spec.revision, r"^[0-9a-f]{40}$")

    def test_every_model_has_a_redistributable_licence(self):
        for name, spec in sv.MODELS.items():
            with self.subTest(name):
                self.assertIn(spec.licence, ALLOWED_LICENCES)

    def test_default_model_keeps_todays_pin(self):
        self.assertEqual(sv.DEFAULT_MODEL, MPNET)
        self.assertEqual(sv.MODELS[MPNET].revision, "4328cf26390c98c5e3c738b4460a05b95f4911f5")

    def test_names_look_like_hub_ids(self):
        for name in sv.MODELS:
            with self.subTest(name):
                self.assertRegex(name, r"^[\w.-]+/[\w.-]+$")


class Prefix(unittest.TestCase):
    def test_e5_texts_get_the_query_prefix(self):
        self.assertEqual(sv.texts_for(sv.MODELS[E5], ROWS), ["query: In the beginning", "query: And the earth"])

    def test_mpnet_texts_are_unchanged(self):
        self.assertEqual(sv.texts_for(sv.MODELS[MPNET], ROWS), ["In the beginning", "And the earth"])

    def test_every_prefixed_model_prefixes_every_verse(self):
        for name, spec in sv.MODELS.items():
            with self.subTest(name):
                texts = sv.texts_for(spec, ROWS)
                self.assertEqual(texts, [spec.prefix + r["text"] for r in ROWS])


class UnknownModel(unittest.TestCase):
    def test_lookup_refuses_an_unknown_name(self):
        with self.assertRaises(KeyError) as cm:
            sv.model_spec("no-such/model")
        self.assertIn(MPNET, str(cm.exception))

    def test_command_line_refuses_an_unknown_name_and_lists_the_keys(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err), self.assertRaises(SystemExit) as cm:
            sv.parse_args(["in.jsonl", "out.tsv", "--model", "no-such/model"])
        self.assertEqual(cm.exception.code, 2)
        for name in sv.MODELS:
            self.assertIn(name, err.getvalue())

    def test_command_line_defaults_to_the_default_model(self):
        args = sv.parse_args(["in.jsonl", "out.tsv"])
        self.assertEqual(args.model, sv.DEFAULT_MODEL)


class Header(unittest.TestCase):
    def test_model_line_is_name_at_revision(self):
        self.assertEqual(sv.model_id(MPNET), f"{MPNET}@4328cf26390c98c5e3c738b4460a05b95f4911f5")
        self.assertTrue(re.fullmatch(r"[\w./-]+@[0-9a-f]{40}", sv.model_id(E5)))


if __name__ == "__main__":
    unittest.main()
