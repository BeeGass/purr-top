#!/bin/sh
# Exercise both packages in a fresh distribution container as root.
set -eu
if [ "$#" -ne 3 ]; then
    echo 'Usage: sh packaging/linux/try.sh VERSION APP_PACKAGE WIDGET_PACKAGE' >&2
    exit 2
fi
version=$1 app=$2 widget=$3
app_license=/usr/share/licenses/purr-top/LICENSE
widget_license=/usr/share/licenses/purr-top-widget/LICENSE
case "$app:$widget" in
    *.deb:*.deb)
        app_license=/usr/share/doc/purr-top/copyright
        widget_license=/usr/share/doc/purr-top-widget/copyright
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        install_package() { apt-get install -y --no-install-recommends "$1"; }
        remove_package() { apt-get purge -y "$1"; }
        ;;
    *.rpm:*.rpm)
        install_package() { dnf -y --setopt=install_weak_deps=False install "$1"; }
        remove_package() { rpm -e "$1"; }
        ;;
    *.pkg.tar.zst:*.pkg.tar.zst)
        pacman -Syu --noconfirm
        install_package() { pacman -U --noconfirm "$1"; }
        remove_package() { pacman -R --noconfirm "$1"; }
        ;;
    *) echo 'Pass app and widget packages of the same supported format.' >&2; exit 2 ;;
esac

extension=/usr/share/gnome-shell/extensions/purr-top@beegass.github.io
examples=/usr/share/purr-top/examples
launcher=/usr/share/applications/purr-top.desktop
icon=/usr/share/icons/hicolor/scalable/apps/purr-top.svg
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
export XDG_CONFIG_HOME="$scratch/config"

check_widget() {
    test "$(purr-top-widget --version)" = "purr-top-widget $version"
    queue=$(purr-top-widget --backend mock --format json --once)
    printf '%s\n' "$queue" | grep -Fq '"backend":"Mock cluster"'
    printf '%s\n' "$queue" | grep -Fq '"offline":false'
    printf '%s\n' "$queue" | grep -Fq '"jobs":[{'
}

install_package "$widget"
test ! -e /usr/bin/purr-top
test ! -e "$launcher"
check_widget
test -s "$widget_license"
test "$(readlink "$extension/purr-top-widget")" = /usr/bin/purr-top-widget
test "$("$extension/purr-top-widget" --version)" = "purr-top-widget $version"
for file in cat.svg extension.js metadata.json preview.js stylesheet.css; do
    test -s "$extension/$file"
done
for file in polybar/config.ini waybar/cat.svg waybar/config.jsonc waybar/style.css; do
    test -s "$examples/$file"
done

install_package "$app"
check_widget
remove_package purr-top-widget
test ! -e /usr/bin/purr-top-widget
test ! -e "$extension/metadata.json"
test ! -e "$examples/waybar/config.jsonc"
test "$(purr-top --version)" = "purr-top $version"
help=$(purr-top --help)
printf '%s\n' "$help" | grep -F 'purr-top [--backend'
grep -Fx 'Exec=purr-top' "$launcher"
grep -Fx 'Icon=purr-top' "$launcher"
test -s "$icon"
test -s "$app_license"
for file in OFL.txt FALLBACK-NOTICES.txt Apache-2.0.txt; do
    test -s "/usr/share/licenses/purr-top/$file"
done
test ! -e "$XDG_CONFIG_HOME/purr-top/settings.json"

remove_package purr-top
test ! -e /usr/bin/purr-top
test ! -e "$launcher"
test ! -e "$icon"
printf 'Installed, exercised and removed both purr-top %s packages\n' "$version"
