#!/bin/sh
# Builds the release here and installs it into the phone user's ~/.local with its install.sh (no
# root). A CordCtrl that is running keeps the old binary until it's closed (nothing is killed).
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
T=$(sh scripts/make-release.sh | tail -1)
cat "$T" | ssh $SSH_OPTS "$PHONE" 'set -e; d=$(mktemp -d); tar -xzf - -C "$d"; sh "$d"/CordCtrl-Linux-*/install.sh; rm -rf "$d"'
