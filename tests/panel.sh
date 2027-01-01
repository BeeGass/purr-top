#!/bin/bash
set -euo pipefail

if [[ $# != 1 || ! -x "$1" || $(basename -- "$1") != purr-top-widget ]]; then
    printf 'Usage: bash tests/panel.sh /path/to/purr-top-widget\n' >&2
    exit 2
fi

project=$(realpath -- "$(dirname -- "${BASH_SOURCE[0]}")/..")
binary=$(realpath -- "$1")
scratch=$(mktemp -d -t purr-top-panel.XXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
mkdir -m 700 -- "$scratch"/{runtime,home,config,cache,data}

test_path="$(dirname -- "$binary"):$PATH"
shell_options=()
if [[ ${PURR_TOP_PANEL_NO_APP:-0} == 1 ]]; then
    if [[ ${PURR_TOP_PANEL_WITH_APP:-0} == 1 ]]; then
        printf 'Set only one of PURR_TOP_PANEL_NO_APP and PURR_TOP_PANEL_WITH_APP.\n' >&2
        exit 2
    fi
    mkdir -- "$scratch/bin"
    ln -s -- "$binary" "$scratch/bin/purr-top-widget"
    test_path="$scratch/bin:/usr/bin:/bin"
elif [[ ${PURR_TOP_PANEL_WITH_APP:-0} == 1 ]]; then
    if [[ ! -x $(dirname -- "$binary")/purr-top ]]; then
        printf 'The handoff test needs purr-top beside purr-top-widget.\n' >&2
        exit 2
    fi
    shell_options+=(--extra-filter purr-top)
    export WGPU_BACKEND=vulkan
    export VK_DRIVER_FILES="${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/lvp_icd.json}"
fi

gnome-extensions pack --extra-source=preview.js --extra-source=cat.svg \
    --out-dir="$scratch" "$project/gnome"

if [[ -n ${PURR_TOP_PANEL_SCREENSHOT:-} ]]; then
    PURR_TOP_PANEL_SCREENSHOT=$(realpath -m -- "$PURR_TOP_PANEL_SCREENSHOT")
    export PURR_TOP_PANEL_SCREENSHOT
fi

# Some NVIDIA drivers advertise a render node without headless GBM support.
# Hiding the devices lets Mutter pick its surfaceless software renderer.
isolation=()
if [[ ${PURR_TOP_PANEL_SOFTWARE:-0} == 1 ]]; then
    isolation=(bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /run --tmpfs /sys
        --tmpfs /tmp --bind "$scratch" "$scratch" --setenv TMPDIR "$scratch"
        --setenv LIBGL_ALWAYS_SOFTWARE 1
        --setenv __EGL_VENDOR_LIBRARY_FILENAMES /usr/share/glvnd/egl_vendor.d/50_mesa.json)
    if [[ -n ${PURR_TOP_PANEL_SCREENSHOT:-} ]]; then
        folder=$(dirname -- "$PURR_TOP_PANEL_SCREENSHOT")
        isolation+=(--bind "$folder" "$folder")
    fi
    isolation+=(--)
fi

# The harness creates fresh configuration and data directories with the keyfile
# settings backend. A fresh runtime directory and session bus isolate sockets.
# Expand the inner bus address only once dbus-run-session has created it.
# shellcheck disable=SC2016
"${isolation[@]}" /usr/bin/env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u GNOME_SHELL_SESSION_MODE \
    -u SESSION_MANAGER \
    PATH="$test_path" HOME="$scratch/home" XDG_DATA_HOME="$scratch/data" \
    XDG_CACHE_HOME="$scratch/cache" XDG_CONFIG_HOME="$scratch/config" \
    XDG_RUNTIME_DIR="$scratch/runtime" XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland \
    GIO_USE_VFS=local PURR_TOP_PANEL_BACKEND=mock \
    timeout --kill-after=5s 60s dbus-run-session -- \
    bash -c 'export DBUS_SYSTEM_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS; exec "$@"' shell-test \
    gnome-shell-test-tool \
    --headless --disable-animations "${shell_options[@]}" \
    --extension "$scratch/purr-top@beegass.github.io.shell-extension.zip" \
    "$project/tests/panel.mjs"
