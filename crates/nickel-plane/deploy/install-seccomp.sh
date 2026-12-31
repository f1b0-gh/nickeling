#!/bin/sh
# Run as root on an enrolled node. The exact profile bytes arrive on stdin.
set -eu
PATH=/usr/bin:/bin
export PATH
umask 077
fail() { echo "nickel-plane seccomp: $1" >&2; exit 1; }

[ "$(id -u)" = 0 ] && [ "$(uname -sm)" = "Linux x86_64" ] || fail "requires root on Linux amd64"
[ "$#" = 1 ] && [ "$(cat /proc/sys/kernel/random/boot_id)" = "$1" ] || fail "wrong node boot ID"

trusted_directory() {
    [ ! -L "$1" ] && [ -d "$1" ] && [ "$(stat -c %u "$1")" = 0 ] || fail "unsafe directory $1"
    mode=$(stat -c %a "$1")
    [ $((0$mode & 0022)) = 0 ] || fail "writable directory $1"
}

for dir in / /var /var/lib /var/lib/kubelet; do
    trusted_directory "$dir"
done
base=/var/lib/kubelet/seccomp
for dir in "$base" "$base/nickeling"; do
    if [ ! -e "$dir" ] && [ ! -L "$dir" ]; then
        mkdir -m 0755 "$dir"
    fi
    trusted_directory "$dir"
done

profile=$base/nickeling/nickel-plane-amd64-v1.json
digest=4844229d57812212fa06626cd722bac6fcc55fa301ae4b99b69192cc164668b2
verify() {
    [ ! -L "$1" ] && [ -f "$1" ] && [ "$(stat -c %u:%g:%a:%h:%s "$1")" = "0:0:644:1:7581" ] ||
        fail "unexpected file or permissions"
    [ "$(sha256sum < "$1")" = "$digest  -" ] || fail "profile digest mismatch"
}

# Bound input before hashing and publish a complete file without replacing
# anything that appeared during installation. A second run only verifies it.
tmp=$(mktemp "$base/nickeling/.install-XXXXXXXX")
trap 'rm -f -- "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
head -c 7582 > "$tmp"
chown 0:0 "$tmp"
chmod 0644 "$tmp"
verify "$tmp"
if [ ! -e "$profile" ] && [ ! -L "$profile" ]; then
    ln -T "$tmp" "$profile"
    rm "$tmp"
fi
verify "$profile"
echo "$digest"
