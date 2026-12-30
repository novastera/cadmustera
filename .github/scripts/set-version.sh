#!/usr/bin/env bash
# Sets the version of all crates, in Cargo.toml and Cargo.lock. Used by publish.yml.
#   set-version.sh 1.2.3
set -euo pipefail

export VERSION="$1"
cd "$(dirname "$0")/../.."
perl -pi -e '
  s/^version = "[^"]*"/version = "$ENV{VERSION}"/;
  s/^(cadmustera = .*version = )"[^"]*"/$1"$ENV{VERSION}"/;
' Cargo.toml
cargo update --workspace # only our own crates, in Cargo.lock
grep -qxF "version = \"$VERSION\"" Cargo.toml
