#!/bin/sh
set -eu

binary=$1
shift
# Cargo uses this runner for tests and CLI tools too.
case "${binary##*/}" in
    crabhosts-desktop)
        app_name="CrabHosts Dev.app"
        bundle_id="dev.crabhosts.desktop.dev"
        display_name="CrabHosts Dev"
        ;;
    crabhosts-desktop-gpui)
        app_name="CrabHosts GPUI Dev.app"
        bundle_id="dev.crabhosts.desktop.gpui-dev"
        display_name="CrabHosts GPUI Dev"
        ;;
    *)
        exec "$binary" "$@"
        ;;
esac

# Run inside a real bundle so Launch Services can give the Dock its icon.
# Keep the dev identity separate from the signed app that installs the helper.
root=$(cd "$(dirname "$0")/.." && pwd)
contents="$(dirname "$binary")/$app_name/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
stage=$(mktemp -d "$contents/.stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
plutil -replace CFBundleIdentifier -string "$bundle_id" \
    -o "$stage/Info.plist" "$root/apps/desktop/macos/Info.plist"
plutil -replace CFBundleDisplayName -string "$display_name" "$stage/Info.plist"
cp "$root/apps/desktop/macos/CrabHosts.icns" "$stage/CrabHosts.icns"
ln "$binary" "$stage/CrabHosts"
mv -f "$stage/Info.plist" "$contents/Info.plist"
mv -f "$stage/CrabHosts.icns" "$contents/Resources/CrabHosts.icns"
# Repeated launches may already refer to this same executable inode.
if ! [ "$stage/CrabHosts" -ef "$contents/MacOS/CrabHosts" ]; then
    mv -f "$stage/CrabHosts" "$contents/MacOS/CrabHosts"
fi
rm -rf "$stage"
trap - EXIT
exec "$contents/MacOS/CrabHosts" "$@"
