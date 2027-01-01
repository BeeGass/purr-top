#!/usr/bin/env bash
# Inspect each normal dependency graph separately. Workspace builds unify features.
set -euo pipefail

graph=$(cargo tree --locked -p purr-top --edges normal --prefix none --format '{p} {f}')
renderer=$(awk '$1 == "wgpu" {print $2, $3}' <<< "$graph" | sort -u)
if [[ -z "$renderer" || "$renderer" == *$'\n'* ]]; then
    printf 'Expected one desktop wgpu renderer, found:\n%s\n' "$renderer" >&2
    exit 1
fi
for feature in dx12 gles metal vulkan wgsl; do
    if [[ ",${renderer#* }," != *",$feature,"* ]]; then
        printf 'Missing wgpu feature %s in %s\n' "$feature" "$renderer" >&2
        exit 1
    fi
done
printf 'Desktop renderer: wgpu %s\n' "$renderer"

widget=$(cargo tree --locked -p purr-top-widget --edges normal --prefix none)
if grep -E '^(eframe|egui|egui-wgpu|wgpu|winit) v' <<< "$widget"; then
    printf 'The standalone widget gained a desktop dependency.\n' >&2
    exit 1
fi
