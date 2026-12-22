"""Сверяет `tl_gen` с эталонным выводом Ren'Py 7.8, 8.3 и 8.6 (см. README.md)."""

import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
UNRPYC = HERE.parent / "unrpyc"
sys.path[:0] = [str(UNRPYC), str(UNRPYC / "unrpyc_lib")]

import tl_gen  # noqa: E402

VERSIONS = sorted((HERE / "fixtures").glob("renpy-*"))
BLOCK = re.compile(r"^translate russian (\S+):\n(.*?)(?=^\S|\Z)", re.MULTILINE | re.DOTALL)
SOURCE_COMMENT = re.compile(r"# (game/)?\S+\.rpy:\d+$")


def parse_tl(directory: Path):
    """Возвращает {tl_id: (файл, строки блока)} и множество строк `old`."""
    blocks, strings = {}, set()
    for path in sorted(directory.rglob("*.rpy")):
        for ident, body in BLOCK.findall(path.read_text(encoding="utf-8-sig")):
            lines = [ln.strip() for ln in body.splitlines() if ln.strip()]
            if ident == "strings":
                strings.update(ln for ln in lines if ln.startswith("old "))
                continue
            if ident in blocks:
                raise AssertionError(f"tl_id {ident} встречается дважды")
            blocks[ident] = (
                path.name,
                [ln for ln in lines if not SOURCE_COMMENT.match(ln)],
            )
    return blocks, strings


def expected_tl(version: Path):
    """Эталон без блоков, которые Ren'Py 7 создаёт, но сам же не может прочитать."""
    blocks, strings = parse_tl(version / "expected")
    if version.name.startswith("renpy-7"):
        blocks = {ident: b for ident, b in blocks.items() if ident.isascii()}
    return blocks, strings


def generate(version: Path, out: Path, context: Path | None = None):
    game = version / "game"
    files = [(p.relative_to(game).as_posix(), p) for p in sorted(game.glob("*.rpyc"))]
    results = tl_gen.generate_tl_for_files(files, None, "russian", out, context)
    errors = [r["error"] for r in results if r["status"] == "error"]
    added = sum(r["dialogues_added"] + r["strings_added"] for r in results)
    return errors, added


class GoldenTest(unittest.TestCase):
    maxDiff = None

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.assertEqual(len(VERSIONS), 3)

    def each_version(self):
        for version in VERSIONS:
            with self.subTest(version.name):
                yield version, self.tmp / version.name

    def test_matches_renpy(self):
        for version, out in self.each_version():
            context = self.tmp / f"{version.name}.json"
            errors, _ = generate(version, out, context)
            self.assertEqual(errors, [])
            blocks, strings = parse_tl(out)
            expected_blocks, expected_strings = expected_tl(version)
            self.assertEqual(blocks, expected_blocks)
            self.assertEqual(strings, expected_strings)
            entries = json.loads(context.read_text(encoding="utf-8"))["entries"]
            self.assertLessEqual(set(blocks), set(entries))

    def test_second_run_adds_nothing(self):
        for version, out in self.each_version():
            generate(version, out)
            before = {p: p.read_bytes() for p in out.rglob("*.rpy")}
            self.assertEqual(generate(version, out), ([], 0))
            self.assertEqual({p: p.read_bytes() for p in out.rglob("*.rpy")}, before)

    def test_recognizes_tl_created_by_renpy(self):
        for version, out in self.each_version():
            out.mkdir()
            for path in (version / "expected").glob("*.rpy"):
                (out / path.name).write_bytes(path.read_bytes())
            self.assertEqual(generate(version, out), ([], 0))

    def test_computed_ids_match_without_slot_2(self):
        """Запасной алгоритм. В 8.6 правила зависят от настроек игры, без слота они неизвестны."""
        for version, out in self.each_version():
            if version.name == "renpy-8.6.2":
                continue
            with mock.patch.object(tl_gen, "_read_renpy_ids", return_value={}):
                errors, _ = generate(version, out)
            self.assertEqual(errors, [])
            self.assertEqual(set(parse_tl(out)[0]), set(expected_tl(version)[0]))

    def test_non_ascii_labels_are_skipped_only_for_renpy_7(self):
        for version, out in self.each_version():
            files = [("script.rpyc", version / "game" / "script.rpyc")]
            (result,) = tl_gen.generate_tl_for_files(files, None, "russian", out, None)
            has_unicode = any(not ident.isascii() for ident in parse_tl(out)[0])
            if version.name.startswith("renpy-7"):
                self.assertFalse(has_unicode)
                self.assertIn("реплик пропущено: 2", result["error"])
            else:
                self.assertTrue(has_unicode)
                self.assertIsNone(result["error"])

    def test_non_utf8_target_is_left_untouched(self):
        version, out = VERSIONS[0], self.tmp / "out"
        out.mkdir()
        target = out / "a_first.rpy"
        content = "# Привет\n".encode("cp1251")
        target.write_bytes(content)
        errors, added = generate(version, out)
        self.assertEqual(len(errors), 1)
        self.assertIn("UTF-8", errors[0])
        self.assertGreater(added, 0)
        self.assertEqual(target.read_bytes(), content)


if __name__ == "__main__":
    unittest.main()
