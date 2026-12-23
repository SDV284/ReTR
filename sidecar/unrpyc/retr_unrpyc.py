#!/usr/bin/env python3
"""ReTR — sidecar-обёртка unrpyc.

Режимы запуска:

1. Декомпиляция `.rpyc` → `.rpy`:
    retr-unrpyc --json [--clobber] [--try-harder] <file.rpyc> [<file.rpyc> ...]

2. Генерация/мердж `game/tl/<lang>/*.rpy` и/или `context.json` из AST:
    retr-unrpyc --json --generate-tl <lang> --source-root <dir> [--out <tl_dir>]
                [--context-out <context.json>] [--try-harder] <file.rpyc> [...]

3. Извлечение только `context.json` без записи `tl/`:
    retr-unrpyc --json --extract-context <context.json> --source-root <dir>
                [--lang <lang>] [--try-harder] <file.rpyc> [...]

Протокол: на каждый файл в stdout печатается ровно одна JSON-строка:

    {"file": "...", "status": "ok"|"skipped"|"error", "error": null|"...", "out": null|"..."}

Весь прочий вывод (логи unrpyc) уходит в stderr — stdout зарезервирован под JSON.
Код возврата: 0 — без ошибок, 1 — были ошибки, 2 — неверные аргументы.
"""

import argparse
import contextlib
import json
import sys
import traceback
from pathlib import Path

_HERE = Path(__file__).resolve().parent
_LIB = _HERE / "unrpyc_lib"
if str(_LIB) not in sys.path:
    sys.path.insert(0, str(_LIB))
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import tl_gen  # noqa: E402
import unrpyc  # noqa: E402  (unrpyc_lib/unrpyc.py)


def process_one(path: Path, clobber: bool, try_harder: bool) -> dict:
    context = unrpyc.Context()
    status = "error"
    error = None
    try:
        # Всё, что unrpyc вдруг напечатает, отправляем в stderr, не в stdout.
        with contextlib.redirect_stdout(sys.stderr):
            unrpyc.decompile_rpyc(path, context, overwrite=clobber, try_harder=try_harder)
        state = context.state
        if state == "ok":
            status = "ok"
        elif state == "skip":
            status = "skipped"
        elif state == "bad_header":
            status = "error"
            error = "bad rpyc header"
        else:
            status = "error"
    except SystemExit:
        status = "error"
        error = "unrpyc exited unexpectedly"
    except Exception as exc:  # noqa: BLE001 — sidecar обязан вернуть статус
        status = "error"
        error = str(exc)
        context.log(traceback.format_exc())

    if error is None and context.error is not None:
        error = str(context.error)

    return {
        "file": str(path),
        "status": status,
        "error": error,
        "out": "\n".join(context.log_contents) if context.log_contents else None,
    }


def main() -> int:
    parser = argparse.ArgumentParser(prog="retr-unrpyc")
    parser.add_argument(
        "--json",
        action="store_true",
        required=True,
        help="вывод статуса JSON-строками в stdout",
    )
    parser.add_argument(
        "--clobber",
        action="store_true",
        help="перезаписывать существующие .rpy (в режиме декомпиляции)",
    )
    parser.add_argument(
        "--try-harder",
        action="store_true",
        help="обход простых обфускаций rpyc",
    )
    parser.add_argument(
        "--generate-tl",
        metavar="LANG",
        default=None,
        help="генерация/мердж game/tl/<LANG>/*.rpy напрямую из AST .rpyc",
    )
    parser.add_argument(
        "--extract-context",
        metavar="CONTEXT_JSON",
        default=None,
        help="извлечение только context.json (сцены, ремарки, Character) без записи tl",
    )
    parser.add_argument(
        "--source-root",
        metavar="DIR",
        default=None,
        help="корневая папка game/ (или кэша) для вычисления относительных путей",
    )
    parser.add_argument(
        "--out",
        metavar="TL_DIR",
        default=None,
        help="папка назначения game/tl/<LANG>/ для --generate-tl",
    )
    parser.add_argument(
        "--context-out",
        metavar="CONTEXT_JSON",
        default=None,
        help="путь для записи context.json вместе с --generate-tl",
    )
    parser.add_argument(
        "--lang",
        default="russian",
        help="язык для --extract-context (по умолчанию russian)",
    )
    parser.add_argument(
        "--files-manifest",
        metavar="MANIFEST_JSON",
        default=None,
        help='JSON-список [{"rel": "...", "path": "..."}] (обход лимита длины командной строки и смешанных корней)',
    )
    parser.add_argument("files", nargs="*", metavar="FILE")
    args = parser.parse_args()

    had_errors = False

    if args.generate_tl is not None or args.extract_context is not None:
        lang = args.generate_tl if args.generate_tl is not None else args.lang
        out_dir = Path(args.out) if args.out else None
        context_out = (
            Path(args.context_out)
            if args.context_out
            else (Path(args.extract_context) if args.extract_context else None)
        )
        valid_items: list[Path] | list[tuple[str, Path]] = []
        if args.files_manifest:
            manifest_data = json.loads(Path(args.files_manifest).read_text(encoding="utf-8"))
            manifest_pairs: list[tuple[str, Path]] = []
            for entry in manifest_data:
                rel_s = entry["rel"]
                raw_p = entry["path"]
                p = Path(raw_p)
                if not p.is_file():
                    line = {
                        "file": raw_p,
                        "status": "error",
                        "error": "file not found",
                        "out": None,
                    }
                    print(json.dumps(line, ensure_ascii=False), flush=True)
                    had_errors = True
                else:
                    manifest_pairs.append((rel_s, p))
            valid_items = manifest_pairs
        else:
            raw_paths: list[Path] = []
            for raw in args.files:
                p = Path(raw)
                if not p.is_file():
                    line = {
                        "file": raw,
                        "status": "error",
                        "error": "file not found",
                        "out": None,
                    }
                    print(json.dumps(line, ensure_ascii=False), flush=True)
                    had_errors = True
                else:
                    raw_paths.append(p)
            valid_items = raw_paths

        if valid_items:
            if args.source_root:
                source_root = Path(args.source_root)
            elif not args.files_manifest and isinstance(valid_items[0], Path):
                source_root = valid_items[0].resolve().parent
            else:
                source_root = None
            with contextlib.redirect_stdout(sys.stderr):
                results = tl_gen.generate_tl_for_files(
                    rpyc_files=valid_items,
                    source_root=source_root,
                    lang=lang,
                    out_dir=out_dir,
                    context_out=context_out,
                    try_harder=args.try_harder,
                )
            for line in results:
                if line["status"] == "error":
                    had_errors = True
                print(json.dumps(line, ensure_ascii=False), flush=True)
        return 1 if had_errors else 0

    if not args.files:
        parser.error("at least one FILE is required")

    for raw in args.files:
        path = Path(raw)
        try:
            resolved = path.resolve(strict=True)
        except OSError:
            line = {"file": raw, "status": "error", "error": "file not found", "out": None}
            had_errors = True
        else:
            line = process_one(resolved, args.clobber, args.try_harder)
            if line["status"] == "error":
                had_errors = True
        print(json.dumps(line, ensure_ascii=False), flush=True)

    return 1 if had_errors else 0


if __name__ == "__main__":
    sys.exit(main())
