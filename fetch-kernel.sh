#!/bin/sh
# Print the source dir of the latest stable kernel, downloading it if needed.
# Uses kernel.org's releases.json; only fetches the ~145 MB tarball with consent.
set -eu
cd "$(dirname "$0")"

latest=$(curl -fsSL https://www.kernel.org/releases.json |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["latest_stable"]["version"])')

dir=linux-$latest
if [ -d "$dir" ]; then
    echo "$PWD/$dir"
    exit 0
fi

major=${latest%%.*}
url="https://cdn.kernel.org/pub/linux/kernel/v${major}.x/$dir.tar.xz"
echo "latest stable kernel: $latest (not downloaded, ~145 MB)" >&2

if [ ! -t 0 ]; then
    echo "refusing to download without a terminal; rerun interactively or set KSRC" >&2
    exit 1
fi
printf 'download %s ? [y/N] ' "$url" >&2
read -r answer
[ "$answer" = y ] || { echo "aborted" >&2; exit 1; }

curl -fL --retry 3 -o "$dir.tar.xz.part" "$url"
mv "$dir.tar.xz.part" "$dir.tar.xz"
tar -xf "$dir.tar.xz"
rm -f "$dir.tar.xz"

echo "$PWD/$dir"
