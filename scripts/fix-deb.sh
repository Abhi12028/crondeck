#!/usr/bin/env bash
# Renames the package inside a Tauri-built .deb from "cron-deck" to "crondeck",
# so users can run `apt install crondeck`. Rewrites the file in place.
set -euo pipefail
deb="$1"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
dpkg-deb -R "$deb" "$work/pkg"
ctl="$work/pkg/DEBIAN/control"
sed -i 's/^Package: .*/Package: crondeck/' "$ctl"
grep -q '^Section:' "$ctl" || sed -i '/^Priority:/i Section: utils' "$ctl"
dpkg-deb --root-owner-group -Zxz -b "$work/pkg" "$work/out.deb" >/dev/null
mv "$work/out.deb" "$deb"
