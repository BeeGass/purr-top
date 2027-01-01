#!/usr/bin/env bash
# Install the per-user GNOME host. The widget and desktop binaries have
# independent lifetimes and can each be upgraded in place.
set -euo pipefail
uuid=purr-top@beegass.github.io
source_dir=$(realpath -- "$(dirname -- "${BASH_SOURCE[0]}")")
destination="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/$uuid"
enable=false
if [[ ${1:-} == --enable ]]; then
    enable=true
    shift
fi
if [[ $# -gt 2 || ${1:-} == -* ]]; then
    printf 'Usage: bash gnome/install.sh [--enable] [path/to/purr-top-widget] [path/to/purr-top]\n' >&2
    exit 2
fi

widget=${1:-$(command -v purr-top-widget || true)}
if [[ ! -f "$widget" || ! -x "$widget" ]]; then
    printf 'Install purr-top-widget first or pass its executable path.\n' >&2
    exit 1
fi
if [[ -n ${2:-} && (! -f "$2" || ! -x "$2") ]]; then
    printf 'Cannot run the supplied desktop executable.\n' >&2
    exit 1
fi
if [[ -L "$destination" ]]; then
    printf 'Extension directory is managed by a symlink. Update it through its owner.\n' >&2
    exit 1
fi

install -d "$destination"
for file in extension.js preview.js stylesheet.css metadata.json cat.svg; do
    install -m 644 "$source_dir/$file" "$destination/$file"
done
ln -sfnT "$(realpath -- "$widget")" "$destination/purr-top-widget"
if [[ -n ${2:-} ]]; then
    ln -sfnT "$(realpath -- "$2")" "$destination/purr-top"
fi
printf 'Installed %s\n' "$destination"

if "$enable"; then
    # A running Wayland Shell may not know a new UUID until next login.
    # Keep every other extension's enabled and disabled entries intact.
    gjs -c '
        const Gio = imports.gi.Gio;
        const settings = new Gio.Settings({schema_id: "org.gnome.shell"});
        const [uuid] = ARGV;
        const enabled = settings.get_strv("enabled-extensions");
        const disabled = settings.get_strv("disabled-extensions");
        settings.delay();
        if (!enabled.includes(uuid) && !settings.set_strv("enabled-extensions", [...enabled, uuid]))
            throw new Error("GNOME will not allow enabling the widget");
        if (disabled.includes(uuid) && !settings.set_strv("disabled-extensions", disabled.filter(id => id !== uuid)))
            throw new Error("GNOME will not allow updating the disabled list");
        if (!settings.set_boolean("disable-user-extensions", false))
            throw new Error("GNOME user extensions are disabled by policy");
        settings.apply();
        Gio.Settings.sync();
    ' "$uuid"
    printf 'Enabled for your next GNOME session. Sign out and back in when convenient.\n'
else
    printf 'After your next sign-in, enable purr-top in Extensions.\n'
fi
