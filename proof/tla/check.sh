#!/usr/bin/env bash
set -euo pipefail

: "${TLA2TOOLS:?Set TLA2TOOLS to the path of tla2tools.jar}"
tla_jar=$TLA2TOOLS
if [[ "$tla_jar" != /* ]]; then
    tla_jar="$PWD/$tla_jar"
fi
trace=${INSPECTOR_TRACE:-}
if [[ -n "$trace" && "$trace" != /* ]]; then
    trace="$PWD/$trace"
fi
scratch=$(mktemp -d "${TMPDIR:-/tmp}/purr-top-tlc.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
spec_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$spec_dir"

java -Xmx768m -Djava.io.tmpdir="$scratch" -cp "$tla_jar" tla2sany.SANY Inspector.tla
java -Xmx768m -XX:+UseParallelGC -Djava.io.tmpdir="$scratch" -cp "$tla_jar" tlc2.TLC \
    -workers 1 -metadir "$scratch/small" -noGenerateSpecTE \
    -config InspectorSmall.cfg Inspector
java -Xmx768m -XX:+UseParallelGC -Djava.io.tmpdir="$scratch" -cp "$tla_jar" tlc2.TLC \
    -workers 1 -metadir "$scratch/full" -noGenerateSpecTE \
    -dump dot,actionlabels "$scratch/Inspector.dot" \
    -config Inspector.cfg Inspector

# Check that the mutation violates the intended invariant and fails for no
# other reason. An invalid configuration must never pass the negative test.
mutant_code=0
java -Xmx768m -XX:+UseParallelGC -Djava.io.tmpdir="$scratch" -cp "$tla_jar" tlc2.TLC \
    -workers 1 -metadir "$scratch/mutant" -noGenerateSpecTE \
    -config InspectorJobIdOnly.cfg Inspector >"$scratch/mutant.log" 2>&1 || mutant_code=$?
cat "$scratch/mutant.log"
if [[ "$mutant_code" != 12 ]] || ! grep -Fq 'Invariant ViewOwnsSelection is violated' "$scratch/mutant.log"; then
    printf '%s\n' 'The job-ID-only mutant did not fail ViewOwnsSelection.' >&2
    exit 1
fi
python3 -B trace.py "$scratch/Inspector.dot" "${trace:-$scratch/inspector.ndjson}"
