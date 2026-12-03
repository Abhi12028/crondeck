#!/usr/bin/env bash
# Adds .deb files to the apt repository in docs/apt and re-signs it.
#   scripts/apt-repo.sh KEY_ID [file.deb ...]
# KEY_ID is the GPG key that signs the repository.
set -euo pipefail
key="$1"; shift
repo="$(cd "$(dirname "$0")/.." && pwd)/docs/apt"
pool="$repo/pool/main/c/crondeck"
dist="$repo/dists/stable"
bin="$dist/main/binary-amd64"
mkdir -p "$pool" "$bin"
for deb in "$@"; do
  ver="$(dpkg-deb -f "$deb" Version)"
  cp "$deb" "$pool/crondeck_${ver}_amd64.deb"
done

cd "$repo"
dpkg-scanpackages --multiversion --arch amd64 pool /dev/null 2>/dev/null > "$bin/Packages"
gzip -9nkf "$bin/Packages"

cd "$dist"
files="main/binary-amd64/Packages main/binary-amd64/Packages.gz"
{
  echo "Origin: CronDeck"
  echo "Label: CronDeck"
  echo "Suite: stable"
  echo "Codename: stable"
  echo "Architectures: amd64"
  echo "Components: main"
  echo "Description: CronDeck, see every cron job and systemd timer"
  echo "Date: $(LC_ALL=C date -Ru)"
  echo "MD5Sum:";  for f in $files; do printf ' %s %s %s\n' "$(md5sum < "$f" | cut -d' ' -f1)" "$(stat -c%s "$f")" "$f"; done
  echo "SHA256:";  for f in $files; do printf ' %s %s %s\n' "$(sha256sum < "$f" | cut -d' ' -f1)" "$(stat -c%s "$f")" "$f"; done
} > Release
rm -f InRelease Release.gpg
gpg --batch --yes --local-user "$key" --clearsign -o InRelease Release
gpg --batch --yes --local-user "$key" -abs -o Release.gpg Release
gpg --batch --yes --export "$key" > "$repo/crondeck.gpg"
echo "apt repository updated: $(grep -c '^Package:' "$bin/Packages") package version(s)"
