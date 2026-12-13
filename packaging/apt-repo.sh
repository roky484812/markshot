#!/usr/bin/env bash
# Build a signed APT repository from MarkShot .deb files.
#
#   packaging/apt-repo.sh OUT_DIR FILE.deb…
#
# Signing key, one of:
#   GPG_KEY_ID        a secret key already in the GnuPG keyring
#   APT_SIGNING_KEY   an ASCII-armoured secret key (CI secret); it is
#                     imported into a throwaway keyring and never written
#                     anywhere else
#
# Result (serve OUT_DIR over HTTPS, e.g. GitHub Pages):
#   pool/main/m/markshot/*.deb
#   dists/stable/{Release,InRelease,Release.gpg}
#   dists/stable/main/binary-<arch>/Packages{,.gz}
#   markshot.gpg   the public key, for apt's signed-by
#   index.html     how to add the repository
#
# Needs dpkg-scanpackages (dpkg-dev) and gpg.
set -euo pipefail

if [[ $# -lt 2 ]]; then
    sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
fi
out=$1
shift

cleanup=()
trap 'rm -rf "${cleanup[@]}"' EXIT
if [[ -n "${APT_SIGNING_KEY:-}" ]]; then
    GNUPGHOME=$(mktemp -d)
    export GNUPGHOME
    cleanup+=("$GNUPGHOME")
    printf '%s\n' "$APT_SIGNING_KEY" | gpg --batch --quiet --import
    GPG_KEY_ID=$(gpg --batch --list-secret-keys --with-colons | awk -F: '/^fpr:/ {print $10; exit}')
fi
: "${GPG_KEY_ID:?set GPG_KEY_ID or APT_SIGNING_KEY}"

rm -rf "$out"
pool=pool/main/m/markshot
mkdir -p "$out/$pool"
cp -- "$@" "$out/$pool/"
cd "$out"

archs=$(for deb in "$pool"/*.deb; do dpkg-deb -f "$deb" Architecture; done | sort -u | xargs)
for arch in $archs; do
    dir=dists/stable/main/binary-$arch
    mkdir -p "$dir"
    dpkg-scanpackages --multiversion --arch "$arch" pool /dev/null 2>/dev/null >"$dir/Packages"
    gzip -9nkf "$dir/Packages"
    printf 'Archive: stable\nComponent: main\nArchitecture: %s\n' "$arch" >"$dir/Release"
done

# The top Release file lists every index with its size and checksums.
cd dists/stable
files=$(find main -type f | sort)
{
    echo "Origin: MarkShot"
    echo "Label: MarkShot"
    echo "Suite: stable"
    echo "Codename: stable"
    echo "Date: $(LC_ALL=C date -Ru)"
    echo "Architectures: $archs"
    echo "Components: main"
    echo "Description: MarkShot screenshot tool"
    for sum in MD5Sum:md5sum SHA256:sha256sum; do
        echo "${sum%%:*}:"
        for f in $files; do
            printf ' %s %16d %s\n' "$(${sum#*:} "$f" | cut -d' ' -f1)" "$(stat -c %s "$f")" "$f"
        done
    done
} >Release
gpg --batch --yes --local-user "$GPG_KEY_ID" --clearsign -o InRelease Release
gpg --batch --yes --local-user "$GPG_KEY_ID" --armor --detach-sign -o Release.gpg Release
cd ../..

gpg --batch --export "$GPG_KEY_ID" >markshot.gpg

cat >index.html <<'HTML'
<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>MarkShot APT repository</title></head>
<body style="font-family: sans-serif; max-width: 46em; margin: 2em auto; line-height: 1.5">
<h1>MarkShot APT repository</h1>
<p>Install MarkShot and get updates with <code>apt upgrade</code>
(Ubuntu 24.04+, Debian 13+, Linux Mint 22+, Pop!_OS 24.04+):</p>
<pre>
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL REPO_URL/markshot.gpg | sudo tee /etc/apt/keyrings/markshot.gpg &gt;/dev/null
echo "deb [signed-by=/etc/apt/keyrings/markshot.gpg] REPO_URL stable main" \
  | sudo tee /etc/apt/sources.list.d/markshot.list
sudo apt update
sudo apt install markshot
</pre>
</body></html>
HTML
sed -i "s|REPO_URL|${REPO_URL:-https://roky484812.github.io/markshot}|g" index.html
echo "APT repository in $out: $(find pool -name '*.deb' | wc -l) package(s), architectures: $archs"
