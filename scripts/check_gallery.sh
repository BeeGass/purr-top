#!/usr/bin/env bash
# Both PRs and nightly builds exercise the actual desktop renderer.
set -euo pipefail
output=${1:?Pass a new directory for the mock gallery}
mkdir -- "$output"
export PURR_TOP_SCREENSHOTS="$output" WGPU_BACKEND=vulkan
unset WAYLAND_DISPLAY
if [[ -z ${VK_DRIVER_FILES:-} ]]; then
    VK_DRIVER_FILES=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' -print -quit)
fi
test -s "$VK_DRIVER_FILES"
export VK_DRIVER_FILES
xvfb-run -a -s '-screen 0 1440x900x24' cargo test --locked --bin purr-top \
    app::gallery::render_native_gallery -- --exact --ignored --nocapture
# Cargo also exits successfully when a renamed test matches nothing.
test -s "$output/spacious.png"
test -s "$output/mark.png"
