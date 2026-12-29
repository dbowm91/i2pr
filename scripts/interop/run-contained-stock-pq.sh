#!/usr/bin/env bash
# The namespace is a safety confinement for independent stock reference runs,
# not routine I2PR acceptance evidence. Fail before executing the child.
set -euo pipefail
[[ $# -ge 1 ]] || { echo "usage: $0 command [args...]" >&2; exit 64; }
preflight="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/controlled-stock-pq-loopback.py"
export I2PR_OUTSIDE_NETNS
I2PR_OUTSIDE_NETNS="$(readlink /proc/self/ns/net)"
exec unshare --user --map-root-user --net --fork --kill-child=SIGKILL bash -euc '
    ip link set dev lo up
    exec setpriv --no-new-privs --bounding-set=-all --inh-caps=-all --ambient-caps=-all \
        python3 "$@"
' _ "${preflight}" -- "$@"
