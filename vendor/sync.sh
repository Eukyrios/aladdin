#!/usr/bin/env sh
# Replaces a vendored project's source with a release from crates.io.
#
# Usage: vendor/sync.sh <rapier|parry|bevy_rapier> <version>
#
# Only `src/` (and, for Rapier and Parry, each crate's `tests/`) is replaced. The crate manifests
# are left alone: compare them with the printed release manifest and update versions by hand.
set -eu

project="${1:?usage: sync.sh <rapier|parry|bevy_rapier> <version>}"
version="${2:?usage: sync.sh <rapier|parry|bevy_rapier> <version>}"
here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fetch() { # crate -> extracted directory
    curl -fsSL "https://crates.io/api/v1/crates/$1/${version}/download" -o "$tmp/$1.tgz"
    tar xzf "$tmp/$1.tgz" -C "$tmp"
    echo "$tmp/$1-${version}"
}

case "$project" in
    rapier | parry)
        d3="$(fetch "${project}3d")"
        d2="$(fetch "${project}2d")"
        if ! diff -rq "$d2/src" "$d3/src" >/dev/null; then
            echo "error: ${project}2d and ${project}3d ${version} no longer share their src/" >&2
            exit 1
        fi
        rm -rf "$here/$project/src"
        cp -R "$d3/src" "$here/$project/src"
        for dim in 2d 3d; do
            rm -rf "$here/$project/$project$dim/tests"
            if [ -d "$tmp/$project$dim-${version}/tests" ]; then
                cp -R "$tmp/$project$dim-${version}/tests" "$here/$project/$project$dim/tests"
            fi
        done
        manifest="$d3/Cargo.toml"
        ;;
    bevy_rapier)
        d3="$(fetch bevy_rapier3d)"
        rm -rf "$here/bevy_rapier/src"
        cp -R "$d3/src" "$here/bevy_rapier/src"
        manifest="$d3/Cargo.toml"
        ;;
    *)
        echo "error: unknown project '$project' (expected rapier, parry or bevy_rapier)" >&2
        exit 1
        ;;
esac

echo "Vendored $project $version. Its dependencies:"
sed -n '/^\[dependencies\./,/^$/p' "$manifest" | grep -E '^\[dependencies\.|^version'
echo "New or removed test files must be added to or removed from the [[test]] lists by hand."
