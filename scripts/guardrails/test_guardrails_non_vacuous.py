#!/usr/bin/env python3
"""Intentional-breakage (non-vacuity) mutation self-test for `check_api_guardrails.py`.

Verifies all 40 polyglot rules across Rust, Python, TypeScript/JS, Lean 4, TLA+ (`.tla` + `.cfg`),
Cargo/package manifests, Markdown docs, `.agents/pinned-paths.json` SHA-256 pins, and multi-language
file/symbol naming conventions (`src/` + `tests/` + `proof/tla/` + `specs/`):
  1. Every one of the 40 rules fires by exact rule code on a synthetic broken workspace.
  2. A synthetic clean polyglot workspace (including genuine domain terms like `status_bar`,
     `temp_guard`, `OptimizerStep`, `mbarrier_phase_parity`, and a valid TLA+ spec + `.cfg`)
     passes `--strict` with 0 errors and 0 warnings.
  3. Scoped `GUARDRAIL-ALLOW(<CODE>): owner=<ID>` exemptions suppress only the named rule.
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

EXPECTED_40_CODES = {
    # Rust (23)
    "DA-STUB-MACRO",
    "DA-MASK-BLANKET-ALLOW",
    "DA-MASK-IGNORED-TEST",
    "DA-SECRET-DEBUG",
    "DA-LOCK-SWALLOW",
    "API-PUB-SAFETY-DOC",
    "API-PUB-MISSING-DOC",
    "API-PUB-ERRORS-DOC",
    "API-PUB-MUST-USE",
    "API-PRIV-PANIC-CALL",
    "API-PRIV-SILENT-DISCARD",
    "DA-FFI-UNSAFE-EXTERN",
    "DA-API-NON-EXHAUSTIVE",
    "DESIGN-BOOL-STATE-MATRIX",
    "DESIGN-WILDCARD-ENUM",
    "DESIGN-STRINGLY-ERR",
    "DESIGN-PARSE-DONT-VALIDATE",
    "HW-UNMASKED-BITFIELD",
    "ASM-OPTIONS-CONTRACT",
    "API-PERF-MOMO-BLOAT",
    "API-PERF-LARGE-ERROR",
    "DA-RS-UNTRUSTED-PREALLOC",
    "DA-RS-UNBOUNDED-SPIN",
    # Python (4)
    "DA-PY-BLIND-EXCEPT",
    "DA-PY-UNSAFE-DESER",
    "DA-PY-MUTABLE-DEFAULT",
    "API-PY-MISSING-DOC-OR-TYPE",
    # TypeScript / JS (4)
    "DA-TS-ANY-OR-SUPPRESS",
    "DA-TS-UNSAFE-JSONLD-SINK",
    "DA-TS-CATCH-ANY-OR-EMPTY",
    "DA-TS-UNBOUNDED-PREALLOC",
    # Lean 4, TLA+, License, Docs & Pins (5)
    "DA-LEAN-SORRY-OR-AXIOM",
    "DA-TLA-MODULE-MISMATCH",
    "DA-LIC-MISSING",
    "DA-DOC-HYGIENE",
    "DA-PIN-DRIFT",
    # Multi-Language File & Identifier Naming Conventions (4)
    "DA-NAME-PLAN-ARTIFACT",
    "DA-NAME-PLACEHOLDER",
    "DA-NAME-FILE-CONVENTION",
    "DA-NAME-SYMBOL-CONVENTION",
}

BROKEN_RUST = """\
#![allow(dead_code)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Note in doc comment mentioning non_exhaustive must NOT count as #[non_exhaustive]!
#[derive(Debug)]
pub struct ClientConfig {
    pub api_token: String,
    pub connected: bool,
    pub authenticated: bool,
    pub draining: bool,
}

pub enum WireError {
    RawPacket([u8; 128]),
    Detailed { a: u32, b: u32, c: u32, d: u32 },
}

enum Phase { A, B, C }

pub unsafe fn missing_safety_doc(ptr: *const u8) -> u8 {
    unsafe { *ptr }
}

pub extern "C" fn unguarded_ffi_entry(x: i32) -> i32 {
    x + 1
}

/// Fallible function missing `# Errors` section and returning stringly error.
pub fn bad_fallible(raw: &str, count: usize, mu: &Mutex<u32>, flag: &AtomicU64) -> Result<Vec<u8>, String> {
    if raw.is_empty() { return Err(String::new()); }
    let _ = raw.trim();
    let forced = Some(1u32).unwrap();
    if let Ok(g) = mu.lock() { let _ = *g + forced; }
    while flag.load(Ordering::Acquire) == 0 {}
    let shift = (count as u32) << 4;
    let mut v = Vec::<u8>::with_capacity(count);
    v.push(shift as u8);
    let p = Phase::A;
    match p {
        Phase::A => {}
        _ => { todo!() }
    }
    unsafe {
        core::arch::asm!("mov eax, [{p}]", p = in(reg) raw.as_ptr(), options(nomem));
    }
    Ok(v)
}

pub fn undoc_pure_no_must_use(s: &str) -> bool { !s.is_empty() }

/// Doc.
#[must_use]
pub fn v3(x: f64) -> bool { x.is_finite() }

/// Bloated generic without `_inner`.
#[must_use]
pub fn bloated_generic(path: impl AsRef<str>) -> usize {
    let s = path.as_ref();
    let mut acc = 0usize;
    acc += s.len();
    acc += 1;
    acc += 2;
    acc += 3;
    acc += 4;
    acc += 5;
    acc += 6;
    acc += 7;
    acc += 8;
    acc += 9;
    acc += 10;
    acc += 11;
    acc += 12;
    acc += 13;
    acc += 14;
    acc += 15;
    acc += 16;
    acc += 17;
    acc += 18;
    acc += 19;
    acc
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn skipped_without_owner() {}
}
"""

BROKEN_PY = """\
import pickle

def bad_api(payload, cache=[]):
    try:
        return pickle.loads(payload)
    except Exception:
        pass
"""

BROKEN_TS = """\
export function renderJsonLd(payload: any, untrustedLen: number): string {
  try {
    const buf = new Uint8Array(untrustedLen);
    const script = `<script type="application/ld+json">${JSON.stringify({ payload, n: buf.length })}</script>`;
    return script;
  } catch {}
  return "";
}
"""

BROKEN_LEAN = """\
/- Nested comment /- mentioning sorry -/ is stripped, and "sorry" in a string is stripped -/
def admitPolicy : Nat := 1
theorem broken_thm : 1 + 1 = 2 := by
  sorry
"""

BROKEN_CARGO_TOML = """\
[package]
name = "broken-demo"
version = "0.1.0"
edition = "2024"
"""

BROKEN_README = """\
# Demo
See [missing](./does-not-exist.md), `/home/alice/secret`, and `.agents/plans/active.jsonl`.
"""

CLEAN_RUST = """\
/// Validated non-exhaustive configuration.
#[non_exhaustive]
#[derive(Debug)]
pub struct ClientConfig {
    /// Endpoint URL (`https://example.com` inside string must not break `//` stripping).
    pub endpoint: String,
}

/// Validated non-exhaustive error pinned to <= 16 bytes.
#[non_exhaustive]
#[derive(Debug, PartialEq, Eq)]
pub enum WireError {
    /// Input was empty.
    Empty,
}

const _: () = assert!(core::mem::size_of::<WireError>() <= 16);

#[inline(never)]
fn parse_len_inner(s: &str) -> Result<usize, WireError> {
    if s.is_empty() {
        return Err(WireError::Empty);
    }
    Ok(s.len())
}

/// Parse non-empty string length via `_inner` momo delegation.
///
/// # Errors
/// Returns [`WireError::Empty`] if `path` is empty.
pub fn parse_len(path: impl AsRef<str>) -> Result<usize, WireError> {
    parse_len_inner(path.as_ref())
}

/// Return protocol schema version.
#[must_use]
pub const fn schema_version() -> u32 {
    1
}
"""

CLEAN_PY = """\
\"\"\"Clean typed Python module.\"\"\"
from __future__ import annotations

__all__ = ["normalize_slug"]


def normalize_slug(raw: str) -> str:
    \"\"\"Normalize identifier slug.\"\"\"
    return raw.strip().lower() or "default"
"""

CLEAN_TS = """\
declare const SafeJsonLdBrand: unique symbol;
export type SafeJsonLd = string & { readonly [SafeJsonLdBrand]: "SafeJsonLd" };

export function serializeSafeJsonLd(value: unknown): SafeJsonLd {
  const raw = JSON.stringify(value) ?? "null";
  return raw
    .replace(/</g, "\\\\u003c")
    .replace(/>/g, "\\\\u003e")
    .replace(/&/g, "\\\\u0026")
    .replace(/\\u2028/g, "\\\\u2028")
    .replace(/\\u2029/g, "\\\\u2029") as SafeJsonLd;
}

export function buildTag(value: unknown): string {
  const safe = serializeSafeJsonLd(value);
  return `<script type="application/ld+json">${safe}</script>`;
}
"""

CLEAN_LEAN = """\
/-! Clean Lean 4 file with nested /- sorry -/ comment, "native_decide" string literal, `def admitValue`, and `| admit`. -/
inductive Decision where
  | refuse
  | admit
def admitValue : String := "sorry native_decide"
theorem two_eq_two : 2 = 2 := rfl
"""

CLEAN_CARGO_TOML = """\
[package]
name = "clean-demo"
version = "0.1.0"
edition = "2024"
license = "Apache-2.0"
"""

CLEAN_README = """\
# Clean Demo

See [API_AND_VERIFICATION.md](docs/API_AND_VERIFICATION.md) for verification details.
"""


def run_checker(checker: Path, root: Path, strict: bool = False) -> tuple[int, dict]:
    cmd = [sys.executable, "-B", str(checker), "--root", str(root), "--json"]
    if strict:
        cmd.append("--strict")
    res = subprocess.run(cmd, capture_output=True, text=True)
    if not res.stdout.strip():
        raise RuntimeError(f"checker produced empty stdout; stderr={res.stderr}")
    return res.returncode, json.loads(res.stdout)


def main() -> int:
    checker = (
        Path(sys.argv[1]).resolve()
        if len(sys.argv) > 1
        else Path(__file__).with_name("check_api_guardrails.py").resolve()
    )

    # 1. Broken workspace must fire all 40 rules!
    with tempfile.TemporaryDirectory() as tmp_broken:
        bdir = Path(tmp_broken)
        (bdir / "src").mkdir()
        (bdir / ".agents").mkdir()
        (bdir / "src/lib.rs").write_text(BROKEN_RUST, encoding="utf-8")
        (bdir / "src/Bad-Name.rs").write_text(
            "/// Bad casing & placeholder.\npub struct bad_struct { pub x: u32 }\npub fn do_stuff() { let foo = 1u32; let _ = core::hint::black_box(foo); }\n",
            encoding="utf-8",
        )
        (bdir / "tests").mkdir()
        (bdir / "tests/phase4_guards.rs").write_text(
            "#[test]\nfn task2_pillar_a_step1() {}\n",
            encoding="utf-8",
        )
        (bdir / "src/mod_bad.py").write_text(BROKEN_PY, encoding="utf-8")
        (bdir / "src/view.ts").write_text(BROKEN_TS, encoding="utf-8")
        (bdir / "src/Spec.lean").write_text(BROKEN_LEAN, encoding="utf-8")
        (bdir / "proof/tla").mkdir(parents=True)
        (bdir / "proof/tla/Phase4_WrongModule.tla").write_text(
            "---- MODULE MismatchedName ----\nVARIABLE phase4State\nTask2Action == phase4State' = phase4State\n====\n",
            encoding="utf-8",
        )
        (bdir / "proof/tla/Phase4_WrongModule.cfg").write_text(
            "NEXT Task2Action\n",
            encoding="utf-8",
        )
        (bdir / "Cargo.toml").write_text(BROKEN_CARGO_TOML, encoding="utf-8")
        (bdir / "README.md").write_text(BROKEN_README, encoding="utf-8")
        (bdir / "SEALED.txt").write_text("tampered", encoding="utf-8")
        (bdir / ".agents/pinned-paths.json").write_text(
            json.dumps({"pinned_paths": ["SEALED.txt"], "sha256_pins": {"SEALED.txt": "0" * 64}}),
            encoding="utf-8",
        )

        rc, data = run_checker(checker, bdir, strict=False)
        seen = set(data["by_code"].keys())
        missing = sorted(EXPECTED_40_CODES - seen)
        unexpected = sorted(seen - EXPECTED_40_CODES)
        if rc == 0 or missing or unexpected:
            print(
                f"NON_VACUITY_FAIL: rc={rc} missing={missing} unexpected={unexpected} seen={sorted(seen)}",
                file=sys.stderr,
            )
            return 1

    # 2. Clean workspace must pass `--strict` with 0 errors and 0 warnings!
    with tempfile.TemporaryDirectory() as tmp_clean:
        cdir = Path(tmp_clean)
        (cdir / "src").mkdir()
        (cdir / "docs").mkdir()
        (cdir / ".agents").mkdir()
        (cdir / "src/lib.rs").write_text(
            CLEAN_RUST
            + "\n/// Domain terms like `OptimizerStep`, `status_bar`, `temp_guard`, and `mbarrier_phase_parity` are valid.\n"
            "#[must_use]\npub const fn mbarrier_phase_parity(status_bar: u32, temp_guard: u32) -> u32 {\n"
            "    status_bar ^ temp_guard\n}\n",
            encoding="utf-8",
        )
        (cdir / "src/clean_mod.py").write_text(CLEAN_PY, encoding="utf-8")
        (cdir / "src/clean-view.ts").write_text(CLEAN_TS, encoding="utf-8")
        (cdir / "src/CleanSpec.lean").write_text(CLEAN_LEAN, encoding="utf-8")
        (cdir / "proof/tla").mkdir(parents=True)
        (cdir / "proof/tla/LeaseFencing.tla").write_text(
            "---- MODULE LeaseFencing ----\n"
            "\\* Comment mentioning phase4 and foo must be ignored!\n"
            "(* Nested (* phase5 bar *) block comment *)\n"
            "CONSTANT MaxEpoch\n"
            "VARIABLE currentEpoch\n"
            "Init == currentEpoch = 0\n"
            "AdvanceEpoch == currentEpoch' = currentEpoch\n"
            "TypeOK == currentEpoch = currentEpoch\n"
            "====\n",
            encoding="utf-8",
        )
        (cdir / "proof/tla/LeaseFencing.cfg").write_text(
            "INIT Init\nNEXT AdvanceEpoch\nINVARIANT TypeOK\nCONSTANT MaxEpoch = 3\n",
            encoding="utf-8",
        )
        (cdir / "Cargo.toml").write_text(CLEAN_CARGO_TOML, encoding="utf-8")
        (cdir / "docs/API_AND_VERIFICATION.md").write_text("# API & Verification\n", encoding="utf-8")
        (cdir / "README.md").write_text(CLEAN_README, encoding="utf-8")
        sealed_bytes = b"immutable-ceremony-bytes\n"
        (cdir / "SEALED.txt").write_bytes(sealed_bytes)
        (cdir / ".agents/pinned-paths.json").write_text(
            json.dumps(
                {
                    "pinned_paths": ["SEALED.txt"],
                    "sha256_pins": {"SEALED.txt": hashlib.sha256(sealed_bytes).hexdigest()},
                }
            ),
            encoding="utf-8",
        )

        rc_clean, data_clean = run_checker(checker, cdir, strict=True)
        if rc_clean != 0 or data_clean["counts"]["error"] != 0 or data_clean["counts"]["warning"] != 0:
            print(f"CLEAN_STRICT_FAIL: rc={rc_clean} findings={data_clean['findings']}", file=sys.stderr)
            return 1

        # 3. Scoped `GUARDRAIL-ALLOW(CODE): owner=...` must suppress only that finding
        (cdir / "src/exempt.rs").write_text(
            "// GUARDRAIL-ALLOW(DA-STUB-MACRO): owner=T-99 reason=scaffold\n"
            "/// Exempted scaffold.\n"
            "pub fn scaffold() {\n"
            "    todo!()\n"
            "}\n",
            encoding="utf-8",
        )
        rc_ex, data_ex = run_checker(checker, cdir, strict=True)
        if rc_ex != 0 or data_ex["counts"]["error"] != 0 or data_ex["counts"]["warning"] != 0:
            print(f"EXEMPTION_FAIL: rc={rc_ex} findings={data_ex['findings']}", file=sys.stderr)
            return 1

    print(
        f"NON_VACUITY_OK: verified all {len(EXPECTED_40_CODES)}/40 polyglot guardrail rules fire, "
        "clean --strict passes (0 errors, 0 warnings), and owned exemptions + SHA-256 pin checks work!"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
