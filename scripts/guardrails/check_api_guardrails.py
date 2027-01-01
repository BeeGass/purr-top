#!/usr/bin/env python3
"""Zero-dependency polyglot Public/Private API, Design, Hardware, Perf, ASM, Lean & Seam Guardrails.

Enforces 40 rules across:
  - Rust (`.rs`): stubs, blanket allows, unowned `#[ignore]`, redacted `Debug`, lock-poison
    swallowing, `# Safety` / `# Errors` / `///` docs, `#[must_use]`, panics, silent `let _ =`
    discards, FFI `AbortOnPanic`, `#[non_exhaustive]`, boolean state matrices, wildcard enum
    matches, stringly-typed `Result<T, String>`, repeated primitive validation, unmasked
    bitfield shifts, inline `asm!` option contracts, `"momo"` generic bloat, oversized error
    enums, untrusted `with_capacity` preallocation, and unbounded atomic spin loops.
  - Python (`.py`, `ast`-backed): blind/swallowed `except`, unsafe deserialization/eval/shell,
    mutable defaults, and `__all__` + docstring + type-annotation completeness.
  - TypeScript / JavaScript (`.ts`, `.tsx`, `.mjs`, `.js`): `: any` / `@ts-ignore`, raw
    `JSON.stringify` inside JSON-LD / `dangerouslySetInnerHTML`, `catch (e: any)` / empty
    `catch {}`, and unbounded `Uint8Array` / `ArrayBuffer` / `Buffer.alloc` preallocation.
  - Lean 4 (`.lean`, nested-comment & string-stripped): `sorry`, `sorryAx`, `native_decide`,
    `ofReduceBool`, `trustCompiler`, and tactic `admit`.
  - TLA+ & TLC (`.tla`, `.cfg`, nested `(* ... *)` & `\\*`-stripped): `DA-TLA-MODULE-MISMATCH`
    (`---- MODULE <Name> ----` vs filename stem), `UpperCamelCase.tla` filenames, and plan-leak /
    placeholder checks across `MODULE`, `CONSTANTS`, `VARIABLES`, operators (`Op ==`), `THEOREM`s,
    and `.cfg` `SPECIFICATION` / `INIT` / `NEXT` / `INVARIANT` / `PROPERTY` bindings.
  - Manifests, Docs & Pins: `DA-LIC-MISSING`, `DA-DOC-HYGIENE`, and `DA-PIN-DRIFT`.
  - Multi-Language File & Identifier Naming Conventions (`src/` + `tests/` + `specs/` + `proof/tla/`):
    `DA-NAME-PLAN-ARTIFACT`, `DA-NAME-PLACEHOLDER`, `DA-NAME-FILE-CONVENTION`, and
    `DA-NAME-SYMBOL-CONVENTION`.

Inline scoped exemption syntax (requires owner & reason):
  `// GUARDRAIL-ALLOW(<CODE>): owner=<TASK_ID> reason=<why>`  (or `# GUARDRAIL-ALLOW(...)`)

Exit codes:
  0  Zero hard ERRORs (warnings permitted in default baseline mode).
  1  At least one hard ERROR, or at least one WARNING when `--strict` is passed.
"""

from __future__ import annotations

import argparse
import ast
import fnmatch
import hashlib
import json
import os
import re
import sys
import time
from dataclasses import asdict, dataclass
from pathlib import Path

__all__ = [
    "Finding",
    "check_ident_plan_or_placeholder",
    "is_allowed",
    "is_path_naming_exempt",
    "is_tlc_cfg_file",
    "iter_source_files",
    "load_exempt_naming_paths",
    "main",
    "normalize_ident_tokens",
    "returns_stringly_result",
    "scan_lean_file",
    "scan_manifests_docs_and_pins",
    "scan_naming_conventions",
    "scan_python_file",
    "scan_rust_asm_contracts",
    "scan_rust_file",
    "scan_tla_file",
    "scan_ts_js_file",
    "strip_c_like_line_code",
    "strip_cfg_test_tail",
    "strip_lean_comments_and_strings",
    "strip_rust_comments_and_strings",
    "strip_tla_comments_and_strings",
]

SKIP_DIRS = {
    ".git",
    ".agents",
    ".agent",
    ".claude",
    ".codex",
    ".grok",
    ".muse",
    ".ravel",
    ".lake",
    "target",
    "node_modules",
    ".next",
    "dist",
    "build",
    "out",
    "out-pages",
    "out-public",
    "out-public-launch",
    "out-public-measure",
    "out-review",
    "out-review-demo",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".venv",
    ".venv-training",
    "vendor",
    "private",
    "runs",
    "tests",
    "benches",
    "examples",
}

ALLOW_MARKER_RE = re.compile(
    r"GUARDRAIL-ALLOW\(\s*(?P<code>[A-Z0-9-]+)\s*\)\s*:\s*owner=\S+"
)

SECRET_FIELD_RE = re.compile(
    r"(?:^|[^A-Za-z0-9])(secret|token|password|passwd|api_key|private_key|signing_key|bearer|credential)s?(?:[^A-Za-z0-9]|$)",
    re.IGNORECASE,
)
LOCK_SWALLOW_RE = re.compile(
    r"(?:\.\s*(?:lock|read|write)\s*\(\s*\)\s*\.\s*ok\s*\(\s*\)"
    r"|\bif\s+let\s+Ok\s*\([^)]*\)\s*=\s*[A-Za-z0-9_.]+\s*\.\s*(?:lock|read|write)\s*\(\s*\))"
)
RUST_PUB_ITEM_RE = re.compile(
    r"^(?P<indent>\s*)pub(?:\s*\(\s*(?P<vis>[^)]+)\s*\))?\s+"
    r"(?:(?P<const>const)\s+)?(?:(?P<async>async)\s+)?(?:(?P<unsafe>unsafe)\s+)?"
    r"(?P<kind>fn|struct|enum|trait)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)"
)


def returns_stringly_result(sig: str) -> bool:
    """Linear-time O(N) check for `-> Result<..., String | &str>` with arbitrary generic nesting."""
    for m in re.finditer(r"->\s*(?:core::result::|std::result::)?Result\s*<", sig):
        depth = 1
        comma_pos: int | None = None
        i = m.end()
        n = len(sig)
        while i < n and depth > 0:
            ch = sig[i]
            if ch == "<":
                depth += 1
            elif ch == ">" and (i == 0 or sig[i - 1] != "-"):
                depth -= 1
                if depth == 0 and comma_pos is not None:
                    err_ty = sig[comma_pos + 1 : i].strip()
                    if err_ty in {"String", "std::string::String", "alloc::string::String"} or re.match(
                        r"^&(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?str$", err_ty
                    ):
                        return True
            elif ch == "," and depth == 1 and comma_pos is None:
                comma_pos = i
            i += 1
    return False


RUST_RETURNS_RESULT_RE = re.compile(r"->\s*(?:[A-Za-z0-9_]+::)*Result\s*<")
RUST_NON_UNIT_RETURN_RE = re.compile(r"->\s*(?!\(\s*\))(?P<ret>\S.+)")
UNMASKED_SHIFT_RE = re.compile(
    r"\(\s*[A-Za-z_][A-Za-z0-9_.]*\s+as\s+(?:u8|u16|u32|u64|u128|usize)\s*\)\s*<<\s*(?!0\b)[A-Za-z0-9_]+"
)
MOMO_GENERIC_RE = re.compile(
    r"(?:\bimpl\s+(?:AsRef|Into)\s*<|<\s*[A-Za-z_][A-Za-z0-9_]*\s*:\s*(?:AsRef|Into)\s*<)"
)
LARGE_BYTE_ARRAY_RE = re.compile(r"\[\s*u8\s*;\s*([0-9_]+)\s*\]")
ASM_START_RE = re.compile(r"\b(?:core::arch::|std::arch::)?asm!\s*\(")
WITH_CAPACITY_RE = re.compile(
    r"\b(?:Vec|String|HashMap|HashSet|VecDeque)(?:::<[^>;]+>)?::with_capacity\s*\(\s*([^)]+)\)"
)
SAFE_CAP_ARG_RE = re.compile(
    r"^(?:[0-9_]+|[A-Z][A-Z0-9_]*(?:\s*[+*/-]\s*[0-9A-Z_]+)*)$"
)
PREALLOC_BOUND_HINT_RE = re.compile(
    r"(?:\.min\s*\(|cmp::min\s*\(|\.clamp\s*\(|try_reserve|try_alloc_capped|MAX_[A-Z0-9_]+|(?<![-<>=])<(?![<>=])|(?<![-<>=])<=(?![<>=]))"
)
BLANKET_ALLOW_RE = re.compile(
    r"#!\[\s*allow\s*\(\s*(?:warnings|dead_code|unused|clippy::all)\s*\)\s*\]"
)
STUB_MACRO_RE = re.compile(r"\b(?:todo|unimplemented|dbg)!\s*\(")
PANIC_CALL_RE = re.compile(r"(?:\.\s*(?:unwrap|expect)\s*\(|\bpanic!\s*\()")
SILENT_DISCARD_RE = re.compile(
    r"^\s*let\s+_\s*=\s*(?!core::hint::black_box|std::hint::black_box|black_box)([A-Za-z0-9_.:]+)\s*\("
)
FFI_EXTERN_FN_RE = re.compile(
    r'^\s*(?:pub\s+)?(?:unsafe\s+)?extern\s+"(?:C|\s)"\s+fn\s+([A-Za-z_][A-Za-z0-9_]*)'
)

TS_ANY_RE = re.compile(
    r"(?:(?<!:):\s*any\b|\bas\s+any\b|<\s*any\s*>|@ts-nocheck\b|@ts-ignore(?!\s+\S)|@ts-expect-error(?!\s*:?\s*\S))"
)
TS_UNSAFE_JSONLD_RE = re.compile(r"(?:application/ld\+json|dangerouslySetInnerHTML)")
TS_CATCH_ANY_RE = re.compile(r"\bcatch\s*\(\s*[A-Za-z_$][A-Za-z0-9_$]*\s*:\s*any\s*\)")
TS_EMPTY_CATCH_RE = re.compile(r"\bcatch(?:\s*\([^)]*\))?\s*\{\s*\}")
TS_PREALLOC_RE = re.compile(
    r"(?:\bnew\s+(?:Uint8Array|ArrayBuffer|SharedArrayBuffer)\s*\(\s*([^)]+)\)"
    r"|\bBuffer\.(?:alloc|allocUnsafe)\s*\(\s*([^)]+)\))"
)

MD_LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")
HOST_PATH_RE = re.compile(r"(?:/home/[A-Za-z0-9_.-]+|/Users/[A-Za-z0-9_.-]+|/var/tmp/[A-Za-z0-9_.-]+)")
DOT_AGENTS_TOKEN_RE = re.compile(r"(?:^|[\s`(/])\.agents(?:/|[\s`.,):]|$)")

NAMING_SKIP_DIRS = {
    ".git",
    ".agents",
    ".agent",
    ".claude",
    ".codex",
    ".grok",
    ".muse",
    ".ravel",
    ".lake",
    "target",
    "node_modules",
    ".next",
    "dist",
    "build",
    "out",
    "out-pages",
    "out-public",
    "out-public-launch",
    "out-public-measure",
    "out-review",
    "out-review-demo",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".venv",
    ".venv-training",
    "vendor",
    "private",
    "runs",
}

PLAN_CORE_TOKEN_SEQ_RE = re.compile(
    r"(?:^|_)(?:"
    r"phase_?\d+|task_?\d+|subtasks?|workstreams?|milestone_?\d+|sprint_?\d+|open_items?|"
    r"wp_(?:[a-f]|\d+)|t[1-9]\d*_[1-9]\d*(?:_[1-9]\d*)+|t[1-9]\d*_[1-9]\d*_(?:verify|bridge|check|baseline)|"
    r"pillar_(?:[a-f]|\d+)|pillar\d+|"
    r"wave_?[1-9]|part_?[1-9]|"
    r"ticket_?\d{3,}|jira_?\d+|issue_?\d+|pull_request_?\d+|"
    r"hotfix|quickfix|bandaid|temp_fix|tmp_fix"
    r")(?:_|$)"
)
PLAN_SECTION_SEQ_RE = re.compile(r"(?:^|_)section_(?:[a-f]\d*|\d+(?:_\d+)*)(?:_|$)")
EXTERNAL_STD_SECTION_RE = re.compile(r"(?:^|_)(?:rfc|ieee|iso|ansi|nist|fips|usc)_?\d+_section_")
PLAN_FILENAME_EXTRA_RE = re.compile(r"(?:^|_)(?:step_?\d+|batch_?\d+|round_?[1-9])(?:_|$)")
PLAN_SYMBOL_STEP_PREFIX_RE = re.compile(r"^(?:test_)?step_?[1-9](?:_|$)")

METASYNTACTIC_TOKENS = {
    "foo",
    "baz",
    "qux",
    "quux",
    "corge",
    "grault",
    "garply",
    "waldo",
    "xyzzy",
    "blah",
    "asdf",
    "qwerty",
}
STANDALONE_BAD_FILENAMES = {
    "bar",
    "temp",
    "tmp",
    "misc",
    "stuff",
    "things",
    "scratch",
    "test2",
    "utils2",
    "helpers2",
    "common2",
}
STANDALONE_BAD_SYMBOLS = {
    "bar",
    "misc",
    "stuff",
    "things",
    "test2",
    "utils2",
    "helpers2",
    "common2",
}
PLACEHOLDER_SEQ_RE = re.compile(
    r"(?:^|_)(?:"
    r"do_stuff|do_work|do_thing|handle_stuff|handle_thing|process_stuff|"
    r"my_func|my_function|my_struct|my_class|my_enum|my_trait|my_var|my_type"
    r")(?:_|$)"
)

RUST_DECL_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?"
    r"(?:extern\s+\"[^\"]*\"\s+)?"
    r"(?P<kind>fn|struct|enum|trait|type|mod|const|static)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)"
)
RUST_LET_RE = re.compile(r"\blet\s+(?:mut\s+)?(?P<name>[A-Za-z_][A-Za-z0-9_]*)\s*(?::|=)")
TS_DECL_RE = re.compile(
    r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?"
    r"(?P<kind>function|class|interface|type|enum|const|let|var)\s+(?P<name>[A-Za-z_$][A-Za-z0-9_$]*)"
)
LEAN_DECL_RE = re.compile(
    r"^\s*(?:private\s+|protected\s+|noncomputable\s+)*"
    r"(?P<kind>def|theorem|lemma|structure|inductive|class|abbrev)\s+(?P<name>[A-Za-z_][A-Za-z0-9_']*)"
)
TLA_MODULE_HEADER_RE = re.compile(r"-{4,}\s*MODULE\s+(?P<name>[A-Za-z0-9_]+)\s*-{4,}")
TLA_OP_DEF_RE = re.compile(
    r"^(?P<name>[A-Za-z_][A-Za-z0-9_]*)\s*(?:\([^)]*\))?\s*==(?!=)"
)
TLA_THM_DEF_RE = re.compile(
    r"^\s*(?P<kind>THEOREM|LEMMA|COROLLARY|PROPOSITION)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)\s*=="
)
TLC_CFG_KEYWORD_RE = re.compile(
    r"^\s*(?:SPECIFICATION|INIT|NEXT|INVARIANTS?|PROPERT(?:Y|IES)|CONSTANTS?|SYMMETRY|CONSTRAINTS?|ACTION_CONSTRAINTS?|VIEW|CHECK_DEADLOCK)\b"
)
PY_UNITTEST_CAMEL_ALLOW = {
    "setUp",
    "tearDown",
    "setUpClass",
    "tearDownClass",
    "setUpModule",
    "tearDownModule",
}


@dataclass
class Finding:
    """Single static guardrail diagnostic finding."""

    severity: str  # ERROR | WARNING | INFO
    category: str
    code: str
    path: str
    line: int
    message: str


def is_allowed(code: str, window_text: str) -> bool:
    """Return True if `window_text` carries an owned `GUARDRAIL-ALLOW(<code>)` marker."""
    for m in ALLOW_MARKER_RE.finditer(window_text):
        if m.group("code") == code:
            return True
    return False


def strip_c_like_line_code(line: str) -> str:
    """Strip `//` line comments and string literal contents without tripping on `https://` inside strings."""
    out: list[str] = []
    i = 0
    n = len(line)
    in_str: str | None = None
    while i < n:
        ch = line[i]
        if in_str is not None:
            if ch == "\\":
                i += 2
                continue
            if ch == in_str:
                in_str = None
                out.append(ch)
            else:
                out.append(" ")
            i += 1
            continue
        if ch in {'"', "'"}:
            if ch == "'" and i + 2 < n and line[i + 1].isalpha() and line[i + 2] != "'":
                out.append(ch)
                i += 1
                continue
            in_str = ch
            out.append(ch)
            i += 1
            continue
        if ch == "/" and i + 1 < n and line[i + 1] == "/":
            break
        out.append(ch)
        i += 1
    return "".join(out)


def strip_rust_comments_and_strings(src: str) -> list[str]:
    """Strip `//`, nested `/* ... */`, `\"...\"`, and `r#*\"...\"#*` raw strings across lines, preserving line count."""
    out: list[str] = []
    i = 0
    n = len(src)
    block_depth = 0
    in_line_comment = False
    in_str = False
    raw_hashes = -1
    while i < n:
        ch = src[i]
        if in_line_comment:
            if ch == "\n":
                in_line_comment = False
                out.append("\n")
            i += 1
            continue
        if block_depth > 0:
            if ch == "/" and i + 1 < n and src[i + 1] == "*":
                block_depth += 1
                i += 2
                continue
            if ch == "*" and i + 1 < n and src[i + 1] == "/":
                block_depth -= 1
                i += 2
                continue
            if ch == "\n":
                out.append("\n")
            i += 1
            continue
        if raw_hashes >= 0:
            if ch == '"' and src[i + 1 : i + 1 + raw_hashes] == "#" * raw_hashes:
                out.append('"')
                i += 1 + raw_hashes
                raw_hashes = -1
                continue
            out.append("\n" if ch == "\n" else " ")
            i += 1
            continue
        if in_str:
            if ch == "\\" and i + 1 < n:
                if src[i + 1] == "\n":
                    out.append("\n")
                else:
                    out.append("  ")
                i += 2
                continue
            if ch == '"':
                in_str = False
                out.append('"')
                i += 1
                continue
            out.append("\n" if ch == "\n" else " ")
            i += 1
            continue
        if ch == "/" and i + 1 < n and src[i + 1] == "/":
            in_line_comment = True
            i += 2
            continue
        if ch == "/" and i + 1 < n and src[i + 1] == "*":
            block_depth = 1
            i += 2
            continue
        if ch in {"r", "b", "c"} and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            p = i
            if ch in {"b", "c"} and p + 1 < n and src[p + 1] == "r":
                p += 2
            elif ch == "r":
                p += 1
            else:
                p = -1
            if p != -1:
                h = 0
                while p + h < n and src[p + h] == "#":
                    h += 1
                if p + h < n and src[p + h] == '"':
                    raw_hashes = h
                    out.append('"')
                    i = p + h + 1
                    continue
        if ch == '"':
            in_str = True
            out.append('"')
            i += 1
            continue
        if ch == "'":
            if i + 2 < n and src[i + 1] != "\\" and src[i + 2] == "'":
                out.append("   ")
                i += 3
                continue
            if i + 3 < n and src[i + 1] == "\\" and src[i + 3] == "'":
                out.append("    ")
                i += 4
                continue
        out.append(ch)
        i += 1
    return "".join(out).splitlines()


def strip_lean_comments_and_strings(src: str) -> list[str]:
    """Strip nested `/- ... -/` block comments, `--` line comments, and `"..."` strings, preserving line count."""
    out_chars: list[str] = []
    i = 0
    n = len(src)
    block_depth = 0
    in_line_comment = False
    in_str = False
    while i < n:
        ch = src[i]
        if ch == "\n":
            in_line_comment = False
            out_chars.append("\n")
            i += 1
            continue
        if in_line_comment:
            i += 1
            continue
        if in_str:
            if ch == "\\":
                i += 2
                continue
            if ch == '"':
                in_str = False
            out_chars.append(" ")
            i += 1
            continue
        if block_depth > 0:
            if ch == "/" and i + 1 < n and src[i + 1] == "-":
                block_depth += 1
                i += 2
                continue
            if ch == "-" and i + 1 < n and src[i + 1] == "/":
                block_depth -= 1
                i += 2
                continue
            i += 1
            continue
        if ch == "/" and i + 1 < n and src[i + 1] == "-":
            block_depth = 1
            i += 2
            continue
        if ch == "-" and i + 1 < n and src[i + 1] == "-":
            in_line_comment = True
            i += 2
            continue
        if ch == '"':
            in_str = True
            out_chars.append(" ")
            i += 1
            continue
        out_chars.append(ch)
        i += 1
    return "".join(out_chars).splitlines()


def _should_prune_dir(d: str, skip_set: set[str]) -> bool:
    return d in skip_set or d.startswith(("target-", "target_", "out-"))


def strip_tla_comments_and_strings(src: str) -> list[str]:
    """Strip TLA+ `\\*` line comments, nested `(* ... *)` block comments, and `\"...\"` strings, preserving line count."""
    out_chars: list[str] = []
    i = 0
    n = len(src)
    block_depth = 0
    in_line_comment = False
    in_str = False
    while i < n:
        ch = src[i]
        if ch == "\n":
            in_line_comment = False
            out_chars.append("\n")
            i += 1
            continue
        if in_line_comment:
            i += 1
            continue
        if in_str:
            if ch == "\\" and i + 1 < n:
                if src[i + 1] == "\n":
                    out_chars.append("\n")
                else:
                    out_chars.append("  ")
                i += 2
                continue
            if ch == '"':
                in_str = False
            out_chars.append(" ")
            i += 1
            continue
        if block_depth > 0:
            if ch == "(" and i + 1 < n and src[i + 1] == "*":
                block_depth += 1
                i += 2
                continue
            if ch == "*" and i + 1 < n and src[i + 1] == ")":
                block_depth -= 1
                i += 2
                continue
            i += 1
            continue
        if ch == "(" and i + 1 < n and src[i + 1] == "*":
            block_depth = 1
            i += 2
            continue
        if ch == "\\" and i + 1 < n and src[i + 1] == "*":
            in_line_comment = True
            i += 2
            continue
        if ch == '"':
            in_str = True
            out_chars.append(" ")
            i += 1
            continue
        out_chars.append(ch)
        i += 1
    return "".join(out_chars).splitlines()


def is_tlc_cfg_file(fpath: Path, text: str | None = None) -> bool:
    """Return True if `fpath` is a TLC model-checking configuration file."""
    if fpath.suffix != ".cfg":
        return False
    if fpath.name in {"setup.cfg", "pyvenv.cfg", "rustfmt.cfg"}:
        return False
    parts_lower = {p.lower() for p in fpath.parts}
    if parts_lower & {"tla", "specs", "tlc"}:
        return True
    sample = text if text is not None else fpath.read_text(encoding="utf-8", errors="replace")
    for cl in strip_tla_comments_and_strings(sample):
        if TLC_CFG_KEYWORD_RE.match(cl):
            return True
    return False


def scan_tla_file(rel: str, fpath: Path, text: str, *, exempt_naming: bool = False) -> list[Finding]:
    """Validate TLA+ `.tla` module header parity (`DA-TLA-MODULE-MISMATCH`)."""
    findings: list[Finding] = []
    if exempt_naming:
        return findings
    raw_lines = text.splitlines()
    clean_lines = strip_tla_comments_and_strings(text)
    head_ctx = "\n".join(raw_lines[:10])
    if is_allowed("DA-TLA-MODULE-MISMATCH", head_ctx):
        return findings
    mod_match = None
    mod_line = 1
    for idx, cl in enumerate(clean_lines, start=1):
        m = TLA_MODULE_HEADER_RE.search(cl)
        if m:
            mod_match = m
            mod_line = idx
            break
    if mod_match is None:
        findings.append(
            Finding(
                "ERROR",
                "formal",
                "DA-TLA-MODULE-MISMATCH",
                rel,
                1,
                f"TLA+ specification `{fpath.name}` is missing `---- MODULE {fpath.stem} ----` header.",
            )
        )
    elif mod_match.group("name") != fpath.stem:
        findings.append(
            Finding(
                "ERROR",
                "formal",
                "DA-TLA-MODULE-MISMATCH",
                rel,
                mod_line,
                f"TLA+ `MODULE {mod_match.group('name')}` does not match filename stem `{fpath.stem}` (breaks SANY/TLC).",
            )
        )
    return findings


def iter_source_files(root: Path) -> list[Path]:
    """Yield non-test polyglot source files under `root`, honoring `SKIP_DIRS`."""
    out: list[Path] = []
    for dp, dns, fns in os.walk(root):
        dns[:] = sorted(d for d in dns if not _should_prune_dir(d, SKIP_DIRS))
        for fn in sorted(fns):
            if fn.endswith(
                (".test.ts", ".test.tsx", ".test.mjs", ".test.js", ".spec.ts", ".spec.js", "_test.py")
            ) or fn.startswith("test_"):
                continue
            p = Path(dp) / fn
            if p.suffix in {".rs", ".py", ".ts", ".tsx", ".mjs", ".js", ".lean", ".tla"}:
                out.append(p)
            elif p.suffix == ".cfg" and is_tlc_cfg_file(p):
                out.append(p)
    return out


def strip_cfg_test_tail(lines: list[str]) -> list[str]:
    """Truncate Rust source lines at the start of a trailing `#[cfg(test)]` module."""
    for idx, line in enumerate(lines):
        if re.match(r"^\s*#\[\s*cfg\s*\(\s*(?:test|all\s*\(\s*test\b[^)]*\))\s*\)\s*\]", line):
            return lines[:idx]
    return lines


def _is_standalone_test_file(rel: str) -> bool:
    name = Path(rel).name
    return name == "tests.rs" or name.endswith(("_tests.rs", "_test.rs")) or name == "tests_fixture.rs"


def _collect_cfg_test_modules(root: Path, files: list[Path]) -> set[str]:
    """Collect relative paths of Rust files declared as `#[cfg(test)] mod <name>;`."""
    test_mods: set[str] = set()
    cfg_test_mod_re = re.compile(
        r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"
    )
    for fpath in files:
        if fpath.suffix != ".rs":
            continue
        text = fpath.read_text(encoding="utf-8", errors="replace")
        for m in cfg_test_mod_re.finditer(text):
            mod_name = m.group(1)
            stem = fpath.stem
            base_dir = fpath.parent if stem in {"lib", "main", "mod"} else fpath.parent / stem
            cand = base_dir / f"{mod_name}.rs"
            if cand.exists():
                test_mods.add(cand.relative_to(root).as_posix())
    return test_mods


def scan_rust_asm_contracts(rel: str, raw_lines: list[str], code_lines: list[str]) -> list[Finding]:
    """Audit inline `asm!` blocks for `nomem`, `clobber_abi`, and `options(...)` contracts."""
    findings: list[Finding] = []
    joined_raw = "\n".join(raw_lines)
    joined_code = "\n".join(code_lines)
    for am in ASM_START_RE.finditer(joined_code):
        line_no = joined_code.count("\n", 0, am.start()) + 1
        depth = 1
        pos = am.end()
        while pos < len(joined_code) and depth > 0:
            if joined_code[pos] == "(":
                depth += 1
            elif joined_code[pos] == ")":
                depth -= 1
            pos += 1
        raw_blk = joined_raw[am.start() : pos]
        if is_allowed("ASM-OPTIONS-CONTRACT", raw_blk) or "asm-contract-ok:" in raw_blk:
            continue
        if re.search(r"\bnomem\b", raw_blk) and re.search(r'"[^"]*\[[^"\]]+\][^"]*"', raw_blk):
            findings.append(
                Finding(
                    "WARNING",
                    "asm",
                    "ASM-OPTIONS-CONTRACT",
                    rel,
                    line_no,
                    "`asm!` combines `options(..., nomem)` with `[...]` memory dereference (UB).",
                )
            )
        elif re.search(r'"[^"]*\bcall\s+', raw_blk) and "clobber_abi" not in raw_blk:
            findings.append(
                Finding(
                    "WARNING",
                    "asm",
                    "ASM-OPTIONS-CONTRACT",
                    rel,
                    line_no,
                    "`asm!` executes `call` without `clobber_abi(...)`.",
                )
            )
        elif "options(" not in raw_blk and "clobber_abi(" not in raw_blk:
            findings.append(
                Finding(
                    "WARNING",
                    "asm",
                    "ASM-OPTIONS-CONTRACT",
                    rel,
                    line_no,
                    "`asm!` omits explicit `options(...)` / `clobber_abi(...)` contract.",
                )
            )
    return findings


def scan_rust_file(rel: str, text: str, *, cfg_test_module: bool = False) -> list[Finding]:
    """Scan a Rust source file for API, safety, design, hardware, perf, and seam diagnostics."""
    findings: list[Finding] = []
    all_lines = text.splitlines()
    is_test_file = cfg_test_module or _is_standalone_test_file(rel)
    for idx, raw in enumerate(all_lines, start=1):
        code_l = strip_c_like_line_code(raw)
        if re.match(r"^\s*#\[\s*ignore(?:\s*\]|\s*=)", raw):
            ctx = "\n".join(all_lines[max(0, idx - 2) : min(len(all_lines), idx + 1)])
            if "owner=" not in raw and not is_allowed("DA-MASK-IGNORED-TEST", ctx):
                findings.append(
                    Finding(
                        "ERROR",
                        "private",
                        "DA-MASK-IGNORED-TEST",
                        rel,
                        idx,
                        "Unowned `#[ignore]` masks test execution; require `#[ignore = \"owner=...\"]` or `DEFERRED_EXTERNAL`.",
                    )
                )
        if BLANKET_ALLOW_RE.search(code_l) and not is_allowed("DA-MASK-BLANKET-ALLOW", raw):
            findings.append(
                Finding(
                    "ERROR",
                    "private",
                    "DA-MASK-BLANKET-ALLOW",
                    rel,
                    idx,
                    "Blanket `#![allow(warnings/dead_code/unused/clippy::all)]` is forbidden.",
                )
            )

    lines = strip_cfg_test_tail(all_lines)
    code_lines = [strip_c_like_line_code(l) for l in lines]
    has_size_of_assert = "size_of::<" in "\n".join(code_lines)

    test_fn_depth = 0
    saw_test_attr = False
    for idx, (raw, code_part) in enumerate(zip(lines, code_lines), start=1):
        if re.match(r"^\s*#\[\s*(?:core::prelude::v\d+::)?test\s*\]", raw):
            saw_test_attr = True
        elif saw_test_attr and test_fn_depth == 0:
            if "{" in code_part:
                test_fn_depth = code_part.count("{") - code_part.count("}")
                saw_test_attr = False
        elif test_fn_depth > 0:
            test_fn_depth += code_part.count("{") - code_part.count("}")
        in_test_fn = saw_test_attr or test_fn_depth > 0
        ctx_prev = "\n".join(lines[max(0, idx - 5) : idx])
        if STUB_MACRO_RE.search(code_part) and not is_allowed("DA-STUB-MACRO", ctx_prev):
            findings.append(
                Finding(
                    "ERROR",
                    "private",
                    "DA-STUB-MACRO",
                    rel,
                    idx,
                    "Unowned `todo!()` / `unimplemented!()` / `dbg!()` macro in non-test source.",
                )
            )
        if LOCK_SWALLOW_RE.search(code_part) and not is_allowed("DA-LOCK-SWALLOW", ctx_prev):
            findings.append(
                Finding(
                    "ERROR",
                    "seam",
                    "DA-LOCK-SWALLOW",
                    rel,
                    idx,
                    "Swallowed lock PoisonError via `.lock().ok()` or `if let Ok(..) = mu.lock()`.",
                )
            )
        if (
            not is_test_file
            and not in_test_fn
            and PANIC_CALL_RE.search(code_part)
            and not is_allowed("API-PRIV-PANIC-CALL", ctx_prev)
        ):
            findings.append(
                Finding(
                    "WARNING",
                    "private",
                    "API-PRIV-PANIC-CALL",
                    rel,
                    idx,
                    "Panic-capable `.unwrap()` / `.expect()` / `panic!()` in non-test library code.",
                )
            )
        if SILENT_DISCARD_RE.search(code_part) and not is_allowed("API-PRIV-SILENT-DISCARD", ctx_prev):
            findings.append(
                Finding(
                    "WARNING",
                    "private",
                    "API-PRIV-SILENT-DISCARD",
                    rel,
                    idx,
                    "Silent `let _ = call(...)` result discard; handle error explicitly.",
                )
            )
        if (
            "<<" in code_part
            and "&" not in code_part
            and "bitmask-ok:" not in raw
            and not is_allowed("HW-UNMASKED-BITFIELD", ctx_prev)
            and UNMASKED_SHIFT_RE.search(code_part)
        ):
            findings.append(
                Finding(
                    "WARNING",
                    "hardware",
                    "HW-UNMASKED-BITFIELD",
                    rel,
                    idx,
                    "Raw cast + `<<` shift without `& MASK` width masking (svd2rust bit-bleed risk).",
                )
            )

        cap_m = WITH_CAPACITY_RE.search(code_part)
        if cap_m and not is_allowed("DA-RS-UNTRUSTED-PREALLOC", ctx_prev):
            arg = cap_m.group(1).strip()
            bound_window = "\n".join(code_lines[max(0, idx - 5) : idx])
            bound_clean = re.sub(r"(?:->|=>|::\s*<[^>]+>|Vec<[^>]+>)", " ", bound_window)
            if (
                not SAFE_CAP_ARG_RE.match(arg)
                and ".len()" not in arg
                and not PREALLOC_BOUND_HINT_RE.search(bound_clean)
            ):
                findings.append(
                    Finding(
                        "WARNING",
                        "seam",
                        "DA-RS-UNTRUSTED-PREALLOC",
                        rel,
                        idx,
                        f"`with_capacity({arg})` without visible byte/ceiling clamp (wire OOM DoS risk).",
                    )
                )

        if (
            re.search(r"\b(?:while|loop)\b", code_part)
            and not is_allowed("DA-RS-UNBOUNDED-SPIN", ctx_prev)
        ):
            spin_raw_win = "\n".join(lines[idx - 1 : min(len(lines), idx + 8)])
            spin_code_win = "\n".join(code_lines[idx - 1 : min(len(code_lines), idx + 8)])
            is_atomic_while = bool(re.search(r"\bwhile\b.*\bOrdering::", code_part))
            is_unbounded_loop_spin = bool(
                re.match(r"^\s*loop\s*\{", code_part) and "spin_loop(" in spin_code_win
            )
            if is_atomic_while or is_unbounded_loop_spin:
                without_spin_fn = spin_code_win.replace("spin_loop", "")
                has_budget = bool(
                    re.search(
                        r"(?:yield_now|MAX_SPIN|budget|attempts|spins\s*<|iters\s*<)",
                        without_spin_fn,
                        re.IGNORECASE,
                    )
                )
                if (is_atomic_while and "spin_loop" not in spin_code_win and "yield_now" not in spin_code_win) or (
                    not has_budget and "spin-bounded:" not in spin_raw_win
                ):
                    findings.append(
                        Finding(
                            "WARNING",
                            "seam",
                            "DA-RS-UNBOUNDED-SPIN",
                            rel,
                            idx,
                            "Atomic spin-wait loop lacks `spin_loop()` + bounded iteration/yield budget.",
                        )
                    )

        m_ffi = FFI_EXTERN_FN_RE.match(code_part)
        if m_ffi and "{" in code_part and not is_allowed("DA-FFI-UNSAFE-EXTERN", ctx_prev):
            ffi_win = "\n".join(code_lines[idx - 1 : min(len(code_lines), idx + 20)])
            if "AbortOnPanic" not in ffi_win and "catch_unwind" not in ffi_win:
                findings.append(
                    Finding(
                        "WARNING",
                        "seam",
                        "DA-FFI-UNSAFE-EXTERN",
                        rel,
                        idx,
                        f"`extern \"C\" fn {m_ffi.group(1)}` lacks `AbortOnPanic` unwind firewall (panic across FFI is UB).",
                    )
                )

    findings.extend(scan_rust_asm_contracts(rel, lines, code_lines))

    i = 0
    while i < len(lines):
        m_struct = re.match(
            r"^\s*(?P<pub>pub(?:\([^)]*\))?\s+)?struct\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)",
            code_lines[i],
        )
        if m_struct and "{" in code_lines[i]:
            sname = m_struct.group("name")
            is_pub_struct = bool(m_struct.group("pub") and "(" not in m_struct.group("pub"))
            attr_raw = lines[max(0, i - 6) : i + 1]
            attr_code = [
                strip_c_like_line_code(a)
                for a in attr_raw
                if not a.lstrip().startswith(("///", "//!", "/**"))
            ]
            attr_code_joined = "\n".join(attr_code)
            attr_raw_joined = "\n".join(attr_raw)
            derives_debug = bool(re.search(r"#\[\s*derive\([^\]]*\bDebug\b", attr_code_joined))
            has_non_exhaustive = bool(re.search(r"#\[\s*non_exhaustive\s*\]", attr_code_joined))
            if (
                is_pub_struct
                and sname.endswith(("Config", "Options"))
                and not has_non_exhaustive
                and "EXHAUSTIVE-CLOSED-DOMAIN:" not in attr_raw_joined
                and not is_allowed("DA-API-NON-EXHAUSTIVE", attr_raw_joined)
            ):
                findings.append(
                    Finding(
                        "WARNING",
                        "public",
                        "DA-API-NON-EXHAUSTIVE",
                        rel,
                        i + 1,
                        f"Public `{sname}` lacks `#[non_exhaustive]` attribute (or `// EXHAUSTIVE-CLOSED-DOMAIN:`).",
                    )
                )
            j = i + 1
            bool_count = 0
            secret_hit = False
            while j < len(lines) and "}" not in code_lines[j]:
                fline = code_lines[j]
                if re.search(r":\s*bool\b", fline):
                    bool_count += 1
                if ":" in fline and SECRET_FIELD_RE.search(fline.split(":", 1)[0]):
                    secret_hit = True
                j += 1
            if derives_debug and secret_hit and not is_allowed("DA-SECRET-DEBUG", attr_raw_joined):
                findings.append(
                    Finding(
                        "ERROR",
                        "public",
                        "DA-SECRET-DEBUG",
                        rel,
                        i + 1,
                        f"Struct `{sname}` derives `Debug` while holding secret/token/key fields; implement `[REDACTED]` `Debug`.",
                    )
                )
            if bool_count >= 3 and not is_allowed("DESIGN-BOOL-STATE-MATRIX", attr_raw_joined):
                findings.append(
                    Finding(
                        "WARNING",
                        "design",
                        "DESIGN-BOOL-STATE-MATRIX",
                        rel,
                        i + 1,
                        f"Struct `{sname}` has {bool_count} `bool` fields; replace flag matrix with phase enum or typestate.",
                    )
                )
            i = j + 1
            continue

        m_err_enum = re.match(r"^\s*pub\s+enum\s+([A-Za-z_][A-Za-z0-9_]*Error)\b", code_lines[i])
        if m_err_enum and "{" in code_lines[i]:
            ename = m_err_enum.group(1)
            attr_raw = lines[max(0, i - 6) : i + 1]
            attr_code = [
                strip_c_like_line_code(a)
                for a in attr_raw
                if not a.lstrip().startswith(("///", "//!", "/**"))
            ]
            attr_code_joined = "\n".join(attr_code)
            attr_raw_joined = "\n".join(attr_raw)
            if (
                not re.search(r"#\[\s*non_exhaustive\s*\]", attr_code_joined)
                and "EXHAUSTIVE-CLOSED-DOMAIN:" not in attr_raw_joined
                and not is_allowed("DA-API-NON-EXHAUSTIVE", attr_raw_joined)
            ):
                findings.append(
                    Finding(
                        "WARNING",
                        "public",
                        "DA-API-NON-EXHAUSTIVE",
                        rel,
                        i + 1,
                        f"Public error enum `{ename}` lacks `#[non_exhaustive]` attribute.",
                    )
                )
            depth = code_lines[i].count("{") - code_lines[i].count("}")
            j = i + 1
            cur_var_line = i + 1
            cur_fields = 0
            in_struct_var = False
            while j < len(lines) and depth > 0:
                code_l = code_lines[j]
                if not has_size_of_assert and not is_allowed("API-PERF-LARGE-ERROR", attr_raw_joined):
                    for arr_m in LARGE_BYTE_ARRAY_RE.finditer(code_l):
                        arr_n = int(arr_m.group(1).replace("_", ""))
                        if arr_n >= 64 and "Box<" not in code_l:
                            findings.append(
                                Finding(
                                    "WARNING",
                                    "perf",
                                    "API-PERF-LARGE-ERROR",
                                    rel,
                                    j + 1,
                                    f"`{ename}` embeds unboxed `[u8; {arr_n}]` without `size_of` budget pin.",
                                )
                            )
                if not in_struct_var and re.match(r"^\s*[A-Z][A-Za-z0-9_]*\s*\{", code_l):
                    in_struct_var = True
                    cur_var_line = j + 1
                    cur_fields = code_l.split("{", 1)[1].count(":")
                elif in_struct_var:
                    cur_fields += code_l.count(":")
                if in_struct_var and "}" in code_l:
                    if cur_fields >= 4 and not has_size_of_assert and not is_allowed("API-PERF-LARGE-ERROR", attr_raw_joined):
                        findings.append(
                            Finding(
                                "WARNING",
                                "perf",
                                "API-PERF-LARGE-ERROR",
                                rel,
                                cur_var_line,
                                f"`{ename}` variant carries {cur_fields} inline fields without `size_of` budget pin.",
                            )
                        )
                    in_struct_var = False
                    cur_fields = 0
                depth += code_l.count("{") - code_l.count("}")
                j += 1
            i = j
            continue
        i += 1

    prim_validate_fns = 0
    for idx, code_line in enumerate(code_lines):
        m_pub = RUST_PUB_ITEM_RE.match(code_line)
        if not m_pub or m_pub.group("vis") is not None:
            continue
        kind = m_pub.group("kind")
        name = m_pub.group("name")
        is_unsafe = bool(m_pub.group("unsafe"))
        is_async = bool(m_pub.group("async"))

        prev = idx - 1
        doc_lines: list[str] = []
        attr_lines: list[str] = []
        in_multiline_attr = False
        while prev >= 0:
            s = lines[prev].strip()
            if in_multiline_attr:
                attr_lines.append(s)
                if s.startswith("#["):
                    in_multiline_attr = False
            elif s.startswith(("///", "/**")):
                doc_lines.append(s)
            elif s.startswith("#["):
                attr_lines.append(s)
            elif s.endswith(")]") and "]" in s and not s.startswith("//"):
                attr_lines.append(s)
                in_multiline_attr = True
            elif s.startswith("//"):
                pass
            else:
                break
            prev -= 1
        doc_blob = "\n".join(reversed(doc_lines))
        attr_blob = "\n".join(reversed(attr_lines))
        ctx_blob = "\n".join(lines[max(0, prev + 1) : idx + 1])

        if not doc_lines and len(m_pub.group("indent")) <= 4 and not is_allowed("API-PUB-MISSING-DOC", ctx_blob):
            findings.append(
                Finding(
                    "WARNING",
                    "public",
                    "API-PUB-MISSING-DOC",
                    rel,
                    idx + 1,
                    f"Public {kind} `{name}` lacks `///` documentation.",
                )
            )
        has_safety_heading = bool(
            re.search(r"^\s*(?:///|\*\*?)\s*#\s*Safety\b", doc_blob, flags=re.MULTILINE)
        )
        if is_unsafe and not has_safety_heading and not is_allowed("API-PUB-SAFETY-DOC", ctx_blob):
            findings.append(
                Finding(
                    "ERROR",
                    "public",
                    "API-PUB-SAFETY-DOC",
                    rel,
                    idx + 1,
                    f"`pub unsafe {kind} {name}` must document caller invariants under `/// # Safety`.",
                )
            )

        if kind != "fn":
            continue

        sig_parts: list[str] = []
        k = idx
        while k < min(len(code_lines), idx + 10):
            sig_parts.append(code_lines[k].strip())
            if "{" in code_lines[k] or ";" in code_lines[k]:
                break
            k += 1
        sig = " ".join(sig_parts)

        returns_result = bool(RUST_RETURNS_RESULT_RE.search(sig))
        has_errors_heading = bool(
            re.search(r"^\s*(?:///|\*\*?)\s*#\s*Errors\b", doc_blob, flags=re.MULTILINE)
        )
        if returns_result and doc_lines and not has_errors_heading and not is_allowed("API-PUB-ERRORS-DOC", ctx_blob):
            findings.append(
                Finding(
                    "WARNING",
                    "public",
                    "API-PUB-ERRORS-DOC",
                    rel,
                    idx + 1,
                    f"Fallible `pub fn {name}` returns `Result` without a `/// # Errors` doc section.",
                )
            )
        if (
            not returns_result
            and not is_async
            and not is_unsafe
            and "->" in sig
            and RUST_NON_UNIT_RETURN_RE.search(sig)
            and "impl Future" not in sig
            and "impl Iterator" not in sig
            and "&mut self" not in sig
            and "must_use" not in attr_blob
            and len(m_pub.group("indent")) <= 4
            and not is_allowed("API-PUB-MUST-USE", ctx_blob)
        ):
            findings.append(
                Finding(
                    "WARNING",
                    "public",
                    "API-PUB-MUST-USE",
                    rel,
                    idx + 1,
                    f"Pure value-returning `pub fn {name}` lacks `#[must_use]`.",
                )
            )

        if returns_stringly_result(sig) and not is_allowed("DESIGN-STRINGLY-ERR", ctx_blob):
            findings.append(
                Finding(
                    "WARNING",
                    "design",
                    "DESIGN-STRINGLY-ERR",
                    rel,
                    idx + 1,
                    f"`pub fn {name}` returns stringly-typed `Result<_, String/&str>`; use a typed error enum.",
                )
            )

        body_window = "\n".join(code_lines[idx : min(len(code_lines), idx + 18)])
        if ".is_empty()" in body_window or ".is_finite()" in body_window or ".is_nan()" in body_window:
            prim_validate_fns += 1

        if MOMO_GENERIC_RE.search(sig) and "{" in sig and not is_allowed("API-PERF-MOMO-BLOAT", ctx_blob):
            depth = 0
            started = False
            body_code_lines = 0
            delegates_inner = False
            b = idx
            while b < len(code_lines):
                cl = code_lines[b]
                if "{" in cl:
                    started = True
                if started:
                    stripped = cl.strip()
                    if stripped and stripped not in {"{", "}"}:
                        body_code_lines += 1
                    if "_inner(" in cl:
                        delegates_inner = True
                depth += cl.count("{") - cl.count("}")
                if started and depth <= 0:
                    break
                b += 1
            if body_code_lines > 20 and not delegates_inner:
                findings.append(
                    Finding(
                        "WARNING",
                        "perf",
                        "API-PERF-MOMO-BLOAT",
                        rel,
                        idx + 1,
                        f"Generic `pub fn {name}` (`AsRef`/`Into`) has {body_code_lines} code lines without `_inner` delegation.",
                    )
                )

    if prim_validate_fns >= 3 and not is_allowed("DESIGN-PARSE-DONT-VALIDATE", "\n".join(lines[:10])):
        findings.append(
            Finding(
                "WARNING",
                "design",
                "DESIGN-PARSE-DONT-VALIDATE",
                rel,
                1,
                f"Module repeats `.is_empty()`/`.is_finite()` across {prim_validate_fns} public functions; use a validated newtype (`try_new`).",
            )
        )

    for idx, code_l in enumerate(code_lines):
        if re.search(r"\bmatch\b", code_l) and "{" in code_l:
            window_code = code_lines[idx : min(len(code_lines), idx + 30)]
            window_raw = lines[idx : min(len(lines), idx + 30)]
            has_enum_arm = any(
                re.search(r"^\s*[A-Z][A-Za-z0-9_]*::[A-Z][A-Za-z0-9_]*", w.split("=>", 1)[0])
                and not re.search(r"\b(?:Option|Result|Ordering|ErrorKind|Poll)::", w)
                for w in window_code
                if "=>" in w
            )
            if has_enum_arm:
                for off, (wc, wr) in enumerate(zip(window_code, window_raw)):
                    next_raw = window_raw[off + 1] if off + 1 < len(window_raw) else ""
                    if (
                        re.match(r"^\s*_\s*=>", wc)
                        and "exhaustive-ok:" not in wr
                        and "exhaustive-ok:" not in next_raw
                        and not is_allowed("DESIGN-WILDCARD-ENUM", wr)
                    ):
                        findings.append(
                            Finding(
                                "WARNING",
                                "design",
                                "DESIGN-WILDCARD-ENUM",
                                rel,
                                idx + off + 1,
                                "Wildcard `_ =>` arm in internal enum `match`; prefer exhaustive variant matching.",
                            )
                        )
                        break

    return findings


def scan_python_file(rel: str, text: str) -> list[Finding]:
    """Scan a Python module via AST for exception, deserialization, default, and API hygiene."""
    findings: list[Finding] = []
    lines = text.splitlines()
    try:
        tree = ast.parse(text, filename=rel)
    except SyntaxError as exc:
        findings.append(Finding("ERROR", "private", "DA-PY-SYNTAX", rel, exc.lineno or 1, f"Python syntax error: {exc.msg}"))
        return findings

    def line_ctx(lineno: int) -> str:
        return "\n".join(lines[max(0, lineno - 3) : min(len(lines), lineno + 1)])

    mod_name = Path(rel).name
    exported_names: set[str] | None = None
    for node in tree.body:
        if isinstance(node, ast.Assign):
            for tgt in node.targets:
                if isinstance(tgt, ast.Name) and tgt.id == "__all__" and isinstance(node.value, (ast.List, ast.Tuple)):
                    exported_names = {
                        elt.value for elt in node.value.elts if isinstance(elt, ast.Constant) and isinstance(elt.value, str)
                    }
    if not mod_name.startswith("_") and exported_names is None and not is_allowed("API-PY-MISSING-DOC-OR-TYPE", "\n".join(lines[:8])):
        findings.append(
            Finding(
                "WARNING",
                "public",
                "API-PY-MISSING-DOC-OR-TYPE",
                rel,
                1,
                "Public Python module lacks explicit `__all__ = [...]` export declaration.",
            )
        )

    for top in tree.body:
        if isinstance(top, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            is_pub = (top.name in exported_names) if exported_names is not None else (not top.name.startswith("_"))
            if not is_pub or is_allowed("API-PY-MISSING-DOC-OR-TYPE", line_ctx(top.lineno)):
                continue
            if ast.get_docstring(top) is None:
                findings.append(
                    Finding(
                        "WARNING",
                        "public",
                        "API-PY-MISSING-DOC-OR-TYPE",
                        rel,
                        top.lineno,
                        f"Public Python symbol `{top.name}` lacks a docstring.",
                    )
                )
            if isinstance(top, (ast.FunctionDef, ast.AsyncFunctionDef)):
                all_args = list(top.args.posonlyargs) + list(top.args.args) + list(top.args.kwonlyargs)
                untyped = [a.arg for a in all_args if a.arg not in {"self", "cls"} and a.annotation is None]
                if untyped or top.returns is None:
                    findings.append(
                        Finding(
                            "WARNING",
                            "public",
                            "API-PY-MISSING-DOC-OR-TYPE",
                            rel,
                            top.lineno,
                            f"Public Python function `{top.name}` lacks complete parameter/return type annotations.",
                        )
                    )

    for node in ast.walk(tree):
        if isinstance(node, ast.ExceptHandler) and not is_allowed("DA-PY-BLIND-EXCEPT", line_ctx(node.lineno)):
            is_bare = node.type is None
            is_broad = isinstance(node.type, ast.Name) and node.type.id in {"Exception", "BaseException"}
            is_swallowed = len(node.body) == 1 and (
                isinstance(node.body[0], (ast.Pass, ast.Continue))
                or (
                    isinstance(node.body[0], ast.Expr)
                    and isinstance(node.body[0].value, ast.Constant)
                    and node.body[0].value.value is Ellipsis
                )
            )
            if is_bare or (is_broad and is_swallowed):
                findings.append(
                    Finding(
                        "ERROR",
                        "private",
                        "DA-PY-BLIND-EXCEPT",
                        rel,
                        node.lineno,
                        "Bare `except:` or swallowed `except Exception: pass` hides failures.",
                    )
                )

        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and not is_allowed("DA-PY-MUTABLE-DEFAULT", line_ctx(node.lineno)):
            defaults = list(node.args.defaults) + [d for d in node.args.kw_defaults if d is not None]
            for d in defaults:
                if isinstance(d, (ast.List, ast.Dict, ast.Set)) or (
                    isinstance(d, ast.Call) and isinstance(d.func, ast.Name) and d.func.id in {"list", "dict", "set"}
                ):
                    findings.append(
                        Finding(
                            "ERROR",
                            "design",
                            "DA-PY-MUTABLE-DEFAULT",
                            rel,
                            node.lineno,
                            f"Function `{node.name}` uses a mutable default argument (`list`/`dict`/`set`).",
                        )
                    )
                    break

        if isinstance(node, ast.Call) and not is_allowed("DA-PY-UNSAFE-DESER", line_ctx(node.lineno)):
            call_name = ""
            if isinstance(node.func, ast.Name):
                call_name = node.func.id
            elif isinstance(node.func, ast.Attribute) and isinstance(node.func.value, ast.Name):
                call_name = f"{node.func.value.id}.{node.func.attr}"
            kw_map = {kw.arg: kw.value for kw in node.keywords if kw.arg}

            unsafe_reason: str | None = None
            if call_name in {"eval", "exec", "pickle.load", "pickle.loads", "marshal.load", "marshal.loads"}:
                unsafe_reason = f"Unsafe code execution / deserialization `{call_name}(...)`."
            elif call_name == "yaml.load":
                loader_kw = kw_map.get("Loader")
                loader_txt = ast.unparse(loader_kw) if loader_kw is not None else ""
                if "SafeLoader" not in loader_txt and "CSafeLoader" not in loader_txt:
                    unsafe_reason = "`yaml.load(...)` without `SafeLoader` enables arbitrary object execution."
            elif call_name == "torch.load":
                wo = kw_map.get("weights_only")
                if not (isinstance(wo, ast.Constant) and wo.value is True):
                    unsafe_reason = "`torch.load(...)` without `weights_only=True` executes pickle payloads."
            elif call_name.startswith("subprocess."):
                sh = kw_map.get("shell")
                if isinstance(sh, ast.Constant) and sh.value is True:
                    unsafe_reason = f"`{call_name}(..., shell=True)` enables shell injection."

            if unsafe_reason:
                findings.append(Finding("ERROR", "seam", "DA-PY-UNSAFE-DESER", rel, node.lineno, unsafe_reason))

    return findings


def scan_ts_js_file(rel: str, text: str) -> list[Finding]:
    """Scan a TypeScript or JavaScript source file for soundness, sink, and allocation hazards."""
    findings: list[Finding] = []
    lines = text.splitlines()
    code_lines = [strip_c_like_line_code(l) for l in lines]

    for idx, (raw, code_l) in enumerate(zip(lines, code_lines), start=1):
        ctx = "\n".join(lines[max(0, idx - 3) : min(len(lines), idx + 2)])
        if (
            (re.search(r"@ts-nocheck\b|@ts-ignore(?!\s+\S)|@ts-expect-error(?!\s*:?\s*\S)", raw) or TS_ANY_RE.search(code_l))
            and not is_allowed("DA-TS-ANY-OR-SUPPRESS", ctx)
        ):
            findings.append(
                Finding(
                    "ERROR",
                    "public",
                    "DA-TS-ANY-OR-SUPPRESS",
                    rel,
                    idx,
                    "Explicit `any` or undocumented `@ts-ignore` / `@ts-nocheck` weakens TypeScript soundness.",
                )
            )

        if TS_UNSAFE_JSONLD_RE.search(raw) and not is_allowed("DA-TS-UNSAFE-JSONLD-SINK", ctx):
            sink_win = "\n".join(lines[max(0, idx - 4) : min(len(lines), idx + 6)])
            if "JSON.stringify" in sink_win and "serializeSafeJsonLd" not in sink_win:
                findings.append(
                    Finding(
                        "WARNING",
                        "seam",
                        "DA-TS-UNSAFE-JSONLD-SINK",
                        rel,
                        idx,
                        "Raw `JSON.stringify` inside JSON-LD / HTML script sink risks `</script>` XSS breakout; use `serializeSafeJsonLd()`.",
                    )
                )

        if (TS_CATCH_ANY_RE.search(code_l) or TS_EMPTY_CATCH_RE.search(code_l)) and not is_allowed("DA-TS-CATCH-ANY-OR-EMPTY", ctx):
            findings.append(
                Finding(
                    "WARNING",
                    "private",
                    "DA-TS-CATCH-ANY-OR-EMPTY",
                    rel,
                    idx,
                    "`catch (e: any)` or empty `catch {}` block; narrow `unknown` and handle errors explicitly.",
                )
            )

        pm = TS_PREALLOC_RE.search(code_l)
        if pm and not is_allowed("DA-TS-UNBOUNDED-PREALLOC", ctx):
            arg = (pm.group(1) or pm.group(2) or "").strip()
            win = "\n".join(code_lines[max(0, idx - 4) : idx + 1])
            if (
                not SAFE_CAP_ARG_RE.match(arg)
                and ".length" not in arg
                and ".byteLength" not in arg
                and "Math.min" not in win
                and "MAX_" not in win
                and "<=" not in win
            ):
                findings.append(
                    Finding(
                        "WARNING",
                        "seam",
                        "DA-TS-UNBOUNDED-PREALLOC",
                        rel,
                        idx,
                        f"Unbounded typed-array/buffer allocation `({arg})` without visible byte ceiling.",
                    )
                )

    return findings


def scan_lean_file(rel: str, text: str) -> list[Finding]:
    """Scan a Lean 4 file (comments/strings stripped) for proof holes and unsafe axioms."""
    findings: list[Finding] = []
    raw_lines = text.splitlines()
    clean_lines = strip_lean_comments_and_strings(text)
    for idx, (raw, cl) in enumerate(zip(raw_lines, clean_lines), start=1):
        if is_allowed("DA-LEAN-SORRY-OR-AXIOM", raw):
            continue
        m_tok = re.search(r"\b(sorry|sorryAx|native_decide|ofReduceBool|trustCompiler)\b", cl)
        if m_tok:
            findings.append(
                Finding(
                    "ERROR",
                    "formal",
                    "DA-LEAN-SORRY-OR-AXIOM",
                    rel,
                    idx,
                    f"Forbidden Lean proof hole / compiler-trust axiom `{m_tok.group(1)}`.",
                )
            )
            continue
        if re.search(r"(?<!\bdef\s)(?<!\btheorem\s)(?<!\blemma\s)(?<!\|\s)(?<!\.)\badmit\b", cl):
            findings.append(
                Finding(
                    "ERROR",
                    "formal",
                    "DA-LEAN-SORRY-OR-AXIOM",
                    rel,
                    idx,
                    "Forbidden Lean tactic `admit` proof hole.",
                )
            )
    return findings


def scan_manifests_docs_and_pins(root: Path) -> list[Finding]:
    """Audit Cargo/npm/pyproject licenses, Markdown doc links/paths, and SHA-256 pin digests."""
    findings: list[Finding] = []

    cargo_tomls: list[Path] = []
    for dp, dns, fns in os.walk(root):
        dns[:] = sorted(d for d in dns if not _should_prune_dir(d, SKIP_DIRS))
        if "Cargo.toml" in fns:
            cargo_tomls.append(Path(dp) / "Cargo.toml")
    for ctoml in cargo_tomls:
        rel = ctoml.relative_to(root).as_posix()
        txt = ctoml.read_text(encoding="utf-8", errors="replace")
        if is_allowed("DA-LIC-MISSING", txt):
            continue
        if re.search(r"^\s*\[package\]", txt, flags=re.MULTILINE):
            has_lic = bool(
                re.search(r"^\s*license(?:-file)?(?:\.workspace)?\s*=", txt, flags=re.MULTILINE)
            )
            if not has_lic:
                findings.append(
                    Finding("ERROR", "housekeeping", "DA-LIC-MISSING", rel, 1, "`[package]` lacks `license` or `license-file`.")
                )
        for lm in re.finditer(r'^\s*license-file\s*=\s*"([^"]+)"', txt, flags=re.MULTILINE):
            target = (ctoml.parent / lm.group(1)).resolve()
            if not target.exists():
                line_no = txt.count("\n", 0, lm.start()) + 1
                findings.append(
                    Finding("ERROR", "housekeeping", "DA-LIC-MISSING", rel, line_no, f"`license-file` target `{lm.group(1)}` does not exist.")
                )

    pjson = root / "package.json"
    if pjson.exists():
        try:
            pdata = json.loads(pjson.read_text(encoding="utf-8"))
            if not pdata.get("license") and pdata.get("private") is not True:
                findings.append(
                    Finding("ERROR", "housekeeping", "DA-LIC-MISSING", "package.json", 1, "`package.json` lacks `\"license\"` (and is not `\"private\": true`).")
                )
        except json.JSONDecodeError as exc:
            findings.append(Finding("ERROR", "housekeeping", "DA-LIC-MISSING", "package.json", exc.lineno, f"Invalid JSON: {exc.msg}"))

    pyproj = root / "pyproject.toml"
    if pyproj.exists():
        ptxt = pyproj.read_text(encoding="utf-8", errors="replace")
        if "[project]" in ptxt and not re.search(r"^\s*license(?:-files)?\s*=", ptxt, flags=re.MULTILINE) and not is_allowed("DA-LIC-MISSING", ptxt):
            findings.append(
                Finding("ERROR", "housekeeping", "DA-LIC-MISSING", "pyproject.toml", 1, "`[project]` lacks `license` declaration.")
            )

    doc_files: list[Path] = []
    if (root / "README.md").exists():
        doc_files.append(root / "README.md")
    if (root / "docs").is_dir():
        doc_files.extend(sorted((root / "docs").rglob("*.md")))

    for dfile in doc_files:
        rel = dfile.relative_to(root).as_posix()
        dlines = dfile.read_text(encoding="utf-8", errors="replace").splitlines()
        in_fence = False
        for idx, line in enumerate(dlines, start=1):
            if line.lstrip().startswith(("```", "~~~")):
                in_fence = not in_fence
            if is_allowed("DA-DOC-HYGIENE", line):
                continue
            hm = HOST_PATH_RE.search(line)
            if hm:
                findings.append(
                    Finding("ERROR", "docs", "DA-DOC-HYGIENE", rel, idx, f"Public documentation leaks host path `{hm.group(0)}`.")
                )
            if DOT_AGENTS_TOKEN_RE.search(line):
                findings.append(
                    Finding("ERROR", "docs", "DA-DOC-HYGIENE", rel, idx, "Public human documentation leaks internal `.agents` harness path.")
                )
            if not in_fence:
                for lm in MD_LINK_RE.finditer(line):
                    raw_url = lm.group(1).strip().split()[0]
                    if raw_url.startswith(("http://", "https://", "mailto:", "#", "data:")):
                        continue
                    rel_part = raw_url.split("#", 1)[0].split("?", 1)[0]
                    if not rel_part:
                        continue
                    resolved = (dfile.parent / rel_part).resolve()
                    if not resolved.exists():
                        findings.append(
                            Finding("ERROR", "docs", "DA-DOC-HYGIENE", rel, idx, f"Broken relative Markdown link `{raw_url}`.")
                        )

    pin_manifest = root / ".agents/pinned-paths.json"
    if pin_manifest.exists():
        try:
            mdata = json.loads(pin_manifest.read_text(encoding="utf-8"))
            for p_entry in mdata.get("pinned_paths", []):
                p_str = str(p_entry)
                if "*" in p_str or "?" in p_str:
                    prefix = re.split(r"[*?]", p_str, maxsplit=1)[0].rstrip("/")
                    target = root / prefix if prefix else root
                    exists = target.exists()
                else:
                    exists = (root / p_str).exists()
                if not exists:
                    findings.append(
                        Finding("ERROR", "seam", "DA-PIN-DRIFT", ".agents/pinned-paths.json", 1, f"Pinned path `{p_entry}` is missing on disk.")
                    )
            for rel_pin, expected_hex in mdata.get("sha256_pins", {}).items():
                target = root / rel_pin
                if not target.exists():
                    findings.append(
                        Finding("ERROR", "seam", "DA-PIN-DRIFT", ".agents/pinned-paths.json", 1, f"SHA-256-pinned file `{rel_pin}` is missing on disk.")
                    )
                else:
                    actual_hex = hashlib.sha256(target.read_bytes()).hexdigest()
                    if actual_hex.lower() != str(expected_hex).lower():
                        findings.append(
                            Finding(
                                "ERROR",
                                "seam",
                                "DA-PIN-DRIFT",
                                rel_pin,
                                1,
                                f"SHA-256 pin drift: expected {str(expected_hex)[:16]}..., got {actual_hex[:16]}...",
                            )
                        )
        except json.JSONDecodeError as exc:
            findings.append(Finding("ERROR", "seam", "DA-PIN-DRIFT", ".agents/pinned-paths.json", exc.lineno, f"Invalid JSON: {exc.msg}"))

    return findings


def normalize_ident_tokens(name: str) -> str:
    """Convert `camelCase`, `PascalCase`, `kebab-case`, and `dot.separated` into `_`-delimited lowercase."""
    s = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name)
    s = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1_\2", s)
    s = re.sub(r"[^A-Za-z0-9]+", "_", s)
    return s.strip("_").lower()


def _find_plan_artifact_token(norm: str, *, is_filename: bool, is_binding: bool = False) -> str | None:
    m_core = PLAN_CORE_TOKEN_SEQ_RE.search(norm)
    if m_core:
        tok = m_core.group(0).strip("_")
        if tok.startswith("phase") and ("two_phase" in norm or "phase_commit" in norm or "phase_lock" in norm):
            pass
        elif tok.startswith("part") and re.search(r"(?:^|_)part_?\d+_?of_?\d+(?:_|$)", norm):
            pass
        elif tok.startswith("task") and re.search(r"(?:^|_)task_?\d+_basis(?:_|$)", norm):
            pass
        else:
            return tok

    m_sec = PLAN_SECTION_SEQ_RE.search(norm)
    if m_sec and not EXTERNAL_STD_SECTION_RE.search(norm):
        return m_sec.group(0).strip("_")

    if is_filename:
        m_fn = PLAN_FILENAME_EXTRA_RE.search(norm)
        if m_fn:
            return m_fn.group(0).strip("_")
    elif not is_binding:
        m_step = PLAN_SYMBOL_STEP_PREFIX_RE.search(norm)
        if m_step:
            return m_step.group(0).strip("_")
    return None


def check_ident_plan_or_placeholder(
    rel: str,
    line: int,
    label: str,
    name: str,
    ctx: str,
    *,
    is_filename: bool = False,
    is_binding: bool = False,
) -> list[Finding]:
    """Flag plan-artifact or placeholder tokens in a filename or identifier."""
    findings: list[Finding] = []
    norm = normalize_ident_tokens(name)
    if not norm:
        return findings
    tokens = norm.split("_")

    plan_tok = _find_plan_artifact_token(norm, is_filename=is_filename, is_binding=is_binding)
    if plan_tok and not is_allowed("DA-NAME-PLAN-ARTIFACT", ctx):
        findings.append(
            Finding(
                "ERROR",
                "naming",
                "DA-NAME-PLAN-ARTIFACT",
                rel,
                line,
                f"{label} `{name}` embeds plan/roadmap artifact token `{plan_tok}`; rename after its domain invariant.",
            )
        )

    bad_tok = next((t for t in tokens if t in METASYNTACTIC_TOKENS), None)
    bad_set = STANDALONE_BAD_FILENAMES if is_filename else STANDALONE_BAD_SYMBOLS
    is_standalone_bad = norm in bad_set and not (is_binding and norm == "bar")
    m_seq = PLACEHOLDER_SEQ_RE.search(norm)
    if (bad_tok or is_standalone_bad or m_seq) and not is_allowed("DA-NAME-PLACEHOLDER", ctx):
        reason = bad_tok or (norm if is_standalone_bad else m_seq.group(0).strip("_"))
        findings.append(
            Finding(
                "ERROR",
                "naming",
                "DA-NAME-PLACEHOLDER",
                rel,
                line,
                f"{label} `{name}` uses placeholder/junk-drawer name `{reason}`; use a specific domain identifier.",
            )
        )
    return findings


def load_exempt_naming_paths(root: Path) -> set[str]:
    """Load naming-grandfathered paths from `.agents/pinned-paths.json` when present."""
    exempt: set[str] = set()
    pin_manifest = root / ".agents/pinned-paths.json"
    if pin_manifest.exists():
        try:
            mdata = json.loads(pin_manifest.read_text(encoding="utf-8"))
            for key in ("pinned_paths", "legacy_ledger_paths", "historical_ledger_paths"):
                for p in mdata.get(key, []):
                    exempt.add(str(p).strip())
            for p in mdata.get("sha256_pins", {}).keys():
                exempt.add(str(p).strip())
        except json.JSONDecodeError:
            pass
    return exempt


def is_path_naming_exempt(rel: str, exempt_paths: set[str]) -> bool:
    """Return True if `rel` matches a pinned or grandfathered path prefix/glob."""
    for ex in exempt_paths:
        clean_prefix = re.sub(r"/\*+$", "", ex).rstrip("/")
        if clean_prefix and (rel == clean_prefix or rel.startswith(clean_prefix + "/")):
            return True
        if ("*" in ex or "?" in ex) and fnmatch.fnmatch(rel, ex):
            return True
    return False


def scan_naming_conventions(root: Path) -> list[Finding]:
    """Scan BOTH `src/` AND `tests/`/`scripts/` for file and symbol naming conventions."""
    findings: list[Finding] = []
    exempt_paths = load_exempt_naming_paths(root)

    naming_files: list[Path] = []
    for dp, dns, fns in os.walk(root):
        dns[:] = sorted(d for d in dns if not _should_prune_dir(d, NAMING_SKIP_DIRS))
        for fn in sorted(fns):
            p = Path(dp) / fn
            if p.suffix in {".rs", ".py", ".ts", ".tsx", ".mjs", ".js", ".lean", ".tla"}:
                naming_files.append(p)
            elif p.suffix == ".cfg" and is_tlc_cfg_file(p):
                naming_files.append(p)

    for fpath in naming_files:
        rel_parts = fpath.relative_to(root).parts
        rel = fpath.relative_to(root).as_posix()
        if is_path_naming_exempt(rel, exempt_paths):
            continue

        text = fpath.read_text(encoding="utf-8", errors="replace")
        head_ctx = "\n".join(text.splitlines()[:8])

        stem = fpath.stem
        for suffix_strip in (".test", ".spec", ".config", ".d", ".stories"):
            if stem.endswith(suffix_strip):
                stem = stem[: -len(suffix_strip)]
        for dir_seg in rel_parts[:-1]:
            if normalize_ident_tokens(dir_seg) in {"subtask", "subtasks"} and not is_allowed("DA-NAME-PLAN-ARTIFACT", head_ctx):
                findings.append(
                    Finding(
                        "ERROR",
                        "naming",
                        "DA-NAME-PLAN-ARTIFACT",
                        rel,
                        1,
                        f"Directory `{dir_seg}/` encodes plan subtask structure; organize tests by domain subsystem.",
                    )
                )
        findings.extend(check_ident_plan_or_placeholder(rel, 1, "Filename", stem, head_ctx, is_filename=True))

        if not is_allowed("DA-NAME-FILE-CONVENTION", head_ctx):
            if fpath.suffix == ".rs":
                in_src_bin = len(rel_parts) >= 3 and rel_parts[-3] == "src" and rel_parts[-2] == "bin"
                pat = r"^[a-z][a-z0-9_-]*$" if in_src_bin else r"^[a-z][a-z0-9_]*$"
                if not re.match(pat, fpath.stem):
                    findings.append(
                        Finding("WARNING", "naming", "DA-NAME-FILE-CONVENTION", rel, 1, f"Rust filename `{fpath.name}` must be `snake_case.rs`.")
                    )
            elif fpath.suffix == ".py" and not re.match(r"^_*[a-z][a-z0-9_]*_*$", fpath.stem):
                findings.append(
                    Finding("WARNING", "naming", "DA-NAME-FILE-CONVENTION", rel, 1, f"Python filename `{fpath.name}` must be PEP 8 `snake_case.py`.")
                )
            elif fpath.suffix in {".ts", ".tsx"}:
                clean_route = re.sub(r"^\[+|\]+$", "", stem).lstrip("_+")
                if clean_route and "_" in clean_route:
                    findings.append(
                        Finding(
                            "WARNING",
                            "naming",
                            "DA-NAME-FILE-CONVENTION",
                            rel,
                            1,
                            f"TypeScript filename `{fpath.name}` mixes underscores; use `kebab-case.ts` or `PascalCase.tsx`.",
                        )
                    )
            elif fpath.suffix == ".lean" and fpath.stem != "lakefile" and not re.match(r"^[A-Z][A-Za-z0-9_]*$", fpath.stem):
                findings.append(
                    Finding("WARNING", "naming", "DA-NAME-FILE-CONVENTION", rel, 1, f"Lean 4 filename `{fpath.name}` must be `UpperCamelCase.lean`.")
                )
            elif fpath.suffix == ".tla" and not re.match(r"^[A-Z][A-Za-z0-9]*$", fpath.stem):
                findings.append(
                    Finding("WARNING", "naming", "DA-NAME-FILE-CONVENTION", rel, 1, f"TLA+ specification filename `{fpath.name}` must be `UpperCamelCase.tla` without underscores.")
                )
            elif fpath.suffix == ".cfg" and not re.match(r"^[A-Z][A-Za-z0-9_]*$", fpath.stem):
                findings.append(
                    Finding("WARNING", "naming", "DA-NAME-FILE-CONVENTION", rel, 1, f"TLC configuration filename `{fpath.name}` must begin with `UpperCamelCase` module stem.")
                )

        lines = text.splitlines()
        if fpath.suffix == ".rs":
            rust_clean_lines = strip_rust_comments_and_strings(text)
            extern_block_depth = 0
            for idx, (raw, code_l) in enumerate(zip(lines, rust_clean_lines), start=1):
                if extern_block_depth == 0 and re.search(r'\bextern\s+"[^"]*"\s*\{', code_l):
                    extern_block_depth = code_l.count("{") - code_l.count("}")
                    continue
                if extern_block_depth > 0:
                    extern_block_depth += code_l.count("{") - code_l.count("}")
                    continue
                ctx = "\n".join(lines[max(0, idx - 4) : idx + 1])
                m_decl = RUST_DECL_RE.match(code_l)
                if m_decl:
                    kind, sname = m_decl.group("kind"), m_decl.group("name")
                    findings.extend(check_ident_plan_or_placeholder(rel, idx, f"Rust `{kind}`", sname, ctx))
                    if not is_allowed("DA-NAME-SYMBOL-CONVENTION", ctx) and 'extern "' not in raw:
                        if kind in {"fn", "mod"} and not re.match(r"^_?[a-z][a-z0-9_]*$", sname):
                            findings.append(
                                Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"Rust `{kind} {sname}` must use `snake_case` (RFC 430).")
                            )
                        elif kind in {"struct", "enum", "trait", "type"} and not re.match(r"^[A-Z][A-Za-z0-9]*$", sname):
                            findings.append(
                                Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"Rust `{kind} {sname}` must use `UpperCamelCase` without underscores (RFC 430).")
                            )
                        elif kind in {"const", "static"} and not re.match(r"^(?:_|[A-Z][A-Z0-9_]*)$", sname):
                            findings.append(
                                Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"Rust `{kind} {sname}` must use `SCREAMING_SNAKE_CASE` (RFC 430).")
                            )
                for m_let in RUST_LET_RE.finditer(code_l):
                    vname = m_let.group("name")
                    if vname != "_":
                        findings.extend(check_ident_plan_or_placeholder(rel, idx, "Rust binding", vname, ctx, is_binding=True))

        elif fpath.suffix == ".py":
            try:
                tree = ast.parse(text, filename=rel)
            except SyntaxError:
                continue
            for node in ast.walk(tree):
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    ctx = "\n".join(lines[max(0, node.lineno - 4) : min(len(lines), node.lineno + 1)])
                    kind_lbl = "Python class" if isinstance(node, ast.ClassDef) else "Python function"
                    findings.extend(check_ident_plan_or_placeholder(rel, node.lineno, kind_lbl, node.name, ctx))
                    if not is_allowed("DA-NAME-SYMBOL-CONVENTION", ctx):
                        if isinstance(node, ast.ClassDef) and not re.match(r"^_?[A-Z][A-Za-z0-9]*$", node.name):
                            findings.append(
                                Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, node.lineno, f"Python class `{node.name}` must use PEP 8 `CapWords`.")
                            )
                        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                            if (
                                node.name not in PY_UNITTEST_CAMEL_ALLOW
                                and not node.name.startswith("visit_")
                                and not re.match(r"^_*[a-z][a-z0-9_]*_*$", node.name)
                            ):
                                findings.append(
                                    Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, node.lineno, f"Python function `{node.name}` must use PEP 8 `snake_case`.")
                                )
                elif isinstance(node, ast.Assign):
                    ctx = "\n".join(lines[max(0, node.lineno - 3) : min(len(lines), node.lineno + 1)])
                    for tgt in node.targets:
                        if isinstance(tgt, ast.Name) and tgt.id != "_":
                            findings.extend(check_ident_plan_or_placeholder(rel, node.lineno, "Python variable", tgt.id, ctx, is_binding=True))

        elif fpath.suffix in {".ts", ".tsx", ".mjs", ".js"}:
            for idx, raw in enumerate(lines, start=1):
                code_l = strip_c_like_line_code(raw)
                ctx = "\n".join(lines[max(0, idx - 4) : idx + 1])
                m_td = TS_DECL_RE.match(code_l)
                if not m_td:
                    continue
                kind, sname = m_td.group("kind"), m_td.group("name")
                findings.extend(
                    check_ident_plan_or_placeholder(
                        rel, idx, f"TS/JS `{kind}`", sname, ctx, is_binding=(kind in {"const", "let", "var"})
                    )
                )
                if is_allowed("DA-NAME-SYMBOL-CONVENTION", ctx):
                    continue
                if kind == "interface":
                    if re.match(r"^I[A-Z][a-z]", sname):
                        findings.append(
                            Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"TypeScript `interface {sname}` uses Hungarian `I` prefix; use plain `PascalCase`.")
                        )
                    elif not re.match(r"^[A-Z][A-Za-z0-9]*$", sname):
                        findings.append(
                            Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"TypeScript `interface {sname}` must use `PascalCase`.")
                        )
                elif kind in {"class", "type", "enum"} and not re.match(r"^[A-Z][A-Za-z0-9]*$", sname):
                    findings.append(
                        Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"TS/JS `{kind} {sname}` must use `PascalCase`.")
                    )
                elif kind == "function" and "_" in sname.lstrip("_"):
                    findings.append(
                        Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"TS/JS `function {sname}` uses `snake_case`; use `camelCase` (or `PascalCase` component).")
                    )

        elif fpath.suffix == ".lean":
            clean_lines = strip_lean_comments_and_strings(text)
            for idx, (raw, cl) in enumerate(zip(lines, clean_lines), start=1):
                ctx = "\n".join(lines[max(0, idx - 3) : idx + 1])
                m_ld = LEAN_DECL_RE.match(cl)
                if not m_ld:
                    continue
                kind, sname = m_ld.group("kind"), m_ld.group("name")
                findings.extend(check_ident_plan_or_placeholder(rel, idx, f"Lean `{kind}`", sname, ctx))
                if (
                    kind in {"theorem", "lemma"}
                    and re.match(r"^(?:thm|lemma|aux|helper)_?\d*$", sname, re.IGNORECASE)
                    and not is_allowed("DA-NAME-SYMBOL-CONVENTION", ctx)
                ):
                    findings.append(
                        Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"Lean `{kind} {sname}` is non-descriptive; name after the mathematical conclusion.")
                    )

        elif fpath.suffix == ".tla":
            tla_clean_lines = strip_tla_comments_and_strings(text)
            in_decl_kw: str | None = None
            for idx, (raw, cl) in enumerate(zip(lines, tla_clean_lines), start=1):
                ctx = "\n".join(lines[max(0, idx - 3) : idx + 1])
                stripped = cl.strip()
                if not stripped:
                    in_decl_kw = None
                    continue
                m_mod = TLA_MODULE_HEADER_RE.search(cl)
                if m_mod:
                    in_decl_kw = None
                    mname = m_mod.group("name")
                    findings.extend(check_ident_plan_or_placeholder(rel, idx, "TLA+ `MODULE`", mname, ctx))
                    if not re.match(r"^[A-Z][A-Za-z0-9]*$", mname) and not is_allowed("DA-NAME-SYMBOL-CONVENTION", ctx):
                        findings.append(
                            Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"TLA+ `MODULE {mname}` must use `UpperCamelCase` without underscores.")
                        )
                    continue
                m_thm = TLA_THM_DEF_RE.match(cl)
                if m_thm:
                    in_decl_kw = None
                    tkind, tname = m_thm.group("kind"), m_thm.group("name")
                    findings.extend(check_ident_plan_or_placeholder(rel, idx, f"TLA+ `{tkind}`", tname, ctx))
                    if re.match(r"^(?:thm|lemma|prop|inv)_?\d*$", tname, re.IGNORECASE) and not is_allowed("DA-NAME-SYMBOL-CONVENTION", ctx):
                        findings.append(
                            Finding("WARNING", "naming", "DA-NAME-SYMBOL-CONVENTION", rel, idx, f"TLA+ `{tkind} {tname}` is non-descriptive; name after the temporal/safety property.")
                        )
                    continue
                m_op = TLA_OP_DEF_RE.match(cl)
                if m_op:
                    in_decl_kw = None
                    oname = m_op.group("name")
                    findings.extend(check_ident_plan_or_placeholder(rel, idx, "TLA+ operator", oname, ctx))
                    continue
                m_kw = re.match(r"^\s*(CONSTANTS?|VARIABLES?)\b(.*)$", cl)
                if m_kw:
                    in_decl_kw = "CONSTANT" if m_kw.group(1).startswith("CONSTANT") else "VARIABLE"
                    rest = m_kw.group(2)
                elif in_decl_kw is not None and not re.match(r"^\s*(?:EXTENDS|INSTANCE|LOCAL|ASSUME|THEOREM|LEMMA|-+|===+)\b", cl) and "==" not in cl:
                    rest = cl
                else:
                    in_decl_kw = None
                    rest = ""
                if in_decl_kw and rest.strip():
                    for item in rest.split(","):
                        ident = re.sub(r"\([^)]*\)", "", item).split("<-")[0].split("=")[0].strip()
                        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", ident):
                            findings.extend(
                                check_ident_plan_or_placeholder(
                                    rel,
                                    idx,
                                    f"TLA+ `{in_decl_kw}`",
                                    ident,
                                    ctx,
                                    is_binding=(in_decl_kw == "VARIABLE"),
                                )
                            )
                    if not stripped.endswith(","):
                        in_decl_kw = None

        elif fpath.suffix == ".cfg":
            cfg_clean_lines = strip_tla_comments_and_strings(text)
            active_sec: str | None = None
            for idx, (raw, cl) in enumerate(zip(lines, cfg_clean_lines), start=1):
                ctx = "\n".join(lines[max(0, idx - 3) : idx + 1])
                stripped = cl.strip()
                if not stripped:
                    continue
                m_sec = re.match(
                    r"^(SPECIFICATION|INIT|NEXT|INVARIANTS?|PROPERT(?:Y|IES)|CONSTANTS?|SYMMETRY|CONSTRAINTS?|ACTION_CONSTRAINTS?|VIEW|CHECK_DEADLOCK)\b(.*)$",
                    stripped,
                )
                if m_sec:
                    kw = m_sec.group(1)
                    active_sec = kw if kw not in {"CHECK_DEADLOCK"} else None
                    tail = m_sec.group(2).strip()
                else:
                    tail = stripped if active_sec else ""
                if active_sec and tail:
                    if active_sec.startswith("CONSTANT"):
                        lhs = tail.split("=", 1)[0].split("<-", 1)[0].strip()
                        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", lhs):
                            findings.extend(check_ident_plan_or_placeholder(rel, idx, "TLC `.cfg` constant", lhs, ctx))
                    else:
                        for tok in tail.split():
                            if re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", tok) and tok not in {"TRUE", "FALSE"}:
                                findings.extend(check_ident_plan_or_placeholder(rel, idx, f"TLC `.cfg` `{active_sec}`", tok, ctx))

    return findings


def main() -> int:
    """CLI entrypoint for polyglot API, safety, design, formal, and naming guardrails."""
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", default=".", help="Package root directory")
    ap.add_argument("--json", action="store_true", help="Emit machine-readable JSON report")
    ap.add_argument("--strict", action="store_true", help="Escalate WARNING findings to non-zero exit")
    args = ap.parse_args()

    t0 = time.perf_counter()
    root = Path(args.root).resolve()
    files = iter_source_files(root)
    findings: list[Finding] = []

    exempt_paths = load_exempt_naming_paths(root)
    cfg_test_modules = _collect_cfg_test_modules(root, files)
    for fpath in files:
        rel = fpath.relative_to(root).as_posix()
        text = fpath.read_text(encoding="utf-8", errors="replace")
        if fpath.suffix == ".rs":
            findings.extend(scan_rust_file(rel, text, cfg_test_module=(rel in cfg_test_modules)))
        elif fpath.suffix == ".py":
            findings.extend(scan_python_file(rel, text))
        elif fpath.suffix in {".ts", ".tsx", ".mjs", ".js"}:
            findings.extend(scan_ts_js_file(rel, text))
        elif fpath.suffix == ".lean":
            findings.extend(scan_lean_file(rel, text))
        elif fpath.suffix == ".tla":
            findings.extend(scan_tla_file(rel, fpath, text, exempt_naming=is_path_naming_exempt(rel, exempt_paths)))

    findings.extend(scan_manifests_docs_and_pins(root))
    findings.extend(scan_naming_conventions(root))

    elapsed_ms = round((time.perf_counter() - t0) * 1000.0, 2)
    errors = [f for f in findings if f.severity == "ERROR"]
    warnings = [f for f in findings if f.severity == "WARNING"]
    by_code: dict[str, int] = {}
    by_category: dict[str, int] = {}
    for f in findings:
        by_code[f.code] = by_code.get(f.code, 0) + 1
        by_category[f.category] = by_category.get(f.category, 0) + 1

    ok = len(errors) == 0 and (not args.strict or len(warnings) == 0)
    if args.json:
        print(
            json.dumps(
                {
                    "schema_version": 6,
                    "status": "PASS" if ok else "FAIL",
                    "strict": args.strict,
                    "files_scanned": len(files),
                    "elapsed_ms": elapsed_ms,
                    "counts": {"error": len(errors), "warning": len(warnings)},
                    "by_category": dict(sorted(by_category.items())),
                    "by_code": dict(sorted(by_code.items())),
                    "findings": [asdict(f) for f in findings],
                },
                indent=2,
            )
        )
    else:
        status = "PASS" if ok else "FAIL"
        print(
            f"API_GUARDRAILS {status}: scanned {len(files)} source file(s) in {elapsed_ms} ms | "
            f"errors={len(errors)} warnings={len(warnings)} | codes={dict(sorted(by_code.items()))}"
        )
        for f in (errors + (warnings if args.strict else []))[:30]:
            print(f"  [{f.severity}] {f.code} {f.path}:{f.line}: {f.message}")

    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
