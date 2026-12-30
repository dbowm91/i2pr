#!/usr/bin/env bash
# Plan 637 offline LS2 oracle: stock serializers/parsers, not router sessions.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
SELF="$ROOT/tests/integration/m6-interop/run-pinned-stock-ls2.sh"
I2PD_TAG=2.61.0
I2PD_TAG_OBJECT=4fef5596f366be4b174a4d090d118e7679707a38
I2PD_PIN=635b013a612ff47278ef02acf8580a28e10e26c5
JAVA_TAG=i2p-2.13.0
JAVA_TAG_OBJECT=3dce17b4ff55f8d7674d25eb3c742b9c84e2581e
JAVA_PIN=9134f808337b401e8e53c73734c81fab04280c9d

verify_tag() {
    local tree="$1" origin="$2" tag="$3" object="$4" pin="$5"
    test "$(git -C "$tree" remote get-url origin)" = "$origin"
    test "$(git -C "$tree" cat-file -t "refs/tags/$tag")" = tag
    test "$(git -C "$tree" rev-parse "refs/tags/$tag")" = "$object"
    test "$(git -C "$tree" rev-parse "refs/tags/$tag^{}")" = "$pin"
    test "$(git -C "$tree" rev-parse HEAD)" = "$pin"
    local dirty
    dirty="$(git -C "$tree" status --porcelain --untracked-files=no)"
    test -z "$dirty"
}

if [[ $# -eq 0 ]]; then
    : "${I2PR_PLAN637_I2PD_SRC:?point to the exact official stock i2pd checkout with release tag}"
    : "${I2PR_PLAN637_JAVA_SRC:?point to the exact official stock Java checkout with release tag}"
    export I2PR_PLAN637_I2PD_SRC="$(realpath "$I2PR_PLAN637_I2PD_SRC")"
    export I2PR_PLAN637_JAVA_SRC="$(realpath "$I2PR_PLAN637_JAVA_SRC")"
    verify_tag "$I2PR_PLAN637_I2PD_SRC" https://github.com/PurpleI2P/i2pd.git \
        "$I2PD_TAG" "$I2PD_TAG_OBJECT" "$I2PD_PIN"
    verify_tag "$I2PR_PLAN637_JAVA_SRC" https://github.com/i2p/i2p.i2p.git \
        "$JAVA_TAG" "$JAVA_TAG_OBJECT" "$JAVA_PIN"
    # No stock command here: Cargo dependency acquisition/test build only.
    cd "$ROOT"
    cargo test --locked -p i2pr-proto --test plan637_java_stock_ls2 --no-run
    export I2PR_PLAN637_OUTSIDE_NS="$(readlink /proc/self/ns/net)"
    exec timeout --kill-after=10s 1800s unshare --user --map-root-user --net \
        --fork --kill-child=SIGKILL \
        setpriv --no-new-privs --bounding-set=-all --inh-caps=-all --ambient-caps=-all \
        bash "$SELF" --offline-child
fi
[[ $# -eq 1 && "$1" == --offline-child ]] || { echo "usage: $SELF" >&2; exit 64; }

# No router process or socket is needed. Unlike Plan636, loopback does not
# have to be active. Verify containment and capabilities without netlink.
test -n "${I2PR_PLAN637_OUTSIDE_NS:-}"
test "$I2PR_PLAN637_OUTSIDE_NS" != "$(readlink /proc/self/ns/net)"
test "$(awk -F: 'NR>2 {gsub(/ /, "", $1); print $1}' /proc/net/dev)" = lo
awk '$1 != "Iface" && ($1 != "lo" || $2 == "00000000" || $3 != "00000000") {exit 1}' /proc/net/route
awk '$10 != "lo" || $5 != "00000000000000000000000000000000" {exit 1}' /proc/net/ipv6_route
for cap in CapInh CapPrm CapEff CapBnd CapAmb; do
    grep -Eq "^$cap:[[:space:]]+0+$" /proc/self/status
done
grep -Eq '^NoNewPrivs:[[:space:]]+1$' /proc/self/status
echo "offline stock LS2 containment verified"

# Fresh copies of exact local Git objects prevent stale untracked build output
# or an unexpected source download. No destructive cleanup of caller trees.
umask 077
scratch="$(mktemp -d "$ROOT/target/plan637-offline-XXXXXXXX")"
trap 'rm -rf "$scratch"' EXIT
git clone --quiet --no-local --depth 1 --branch "$I2PD_TAG" \
    "$I2PR_PLAN637_I2PD_SRC" "$scratch/i2pd"
git clone --quiet --no-local --depth 1 --branch "$JAVA_TAG" \
    "$I2PR_PLAN637_JAVA_SRC" "$scratch/java"
verify_tag "$scratch/i2pd" "$I2PR_PLAN637_I2PD_SRC" "$I2PD_TAG" "$I2PD_TAG_OBJECT" "$I2PD_PIN"
verify_tag "$scratch/java" "$I2PR_PLAN637_JAVA_SRC" "$JAVA_TAG" "$JAVA_TAG_OBJECT" "$JAVA_PIN"
mkdir "$scratch/classes" "$scratch/out"

# Both reference sources compile inside the no-external-route namespace.
# Requires local JDK/Ant/gettext, Boost/OpenSSL >=3.5 or LibreSSL >=4.3 headers.
if ! (cd "$scratch/i2pd" && make -j2 USE_UPNP=no DEBUG=0) >"$scratch/i2pd-build.log" 2>&1; then
    echo "exact stock i2pd build failed" >&2; exit 2
fi
if ! (cd "$scratch/java" && ant -DnoExe=true -Dwith-gettext-base=false \
        -Dwith-libgetopt-java=false updater preppkg) >"$scratch/java-build.log" 2>&1; then
    echo "exact stock Java build failed" >&2; exit 2
fi
i2pd_dirty="$(git -C "$scratch/i2pd" status --porcelain --untracked-files=no)"
java_dirty="$(git -C "$scratch/java" status --porcelain --untracked-files=no)"
test -z "$i2pd_dirty"
test -z "$java_dirty"
I2PD="$scratch/i2pd"
JAR="$scratch/java/pkg-temp/lib/i2p.jar"
test -f "$I2PD/libi2pd.a"
test -f "$JAR"
python3 -B -c 'import sys, zipfile; m=zipfile.ZipFile(sys.argv[1]).read("META-INF/MANIFEST.MF"); sys.exit(0 if b"Implementation-Version: 2.13.0-0" in m else 2)' "$scratch/java/pkg-temp/lib/router.jar"
sha256sum "$I2PD/libi2pd.a" "$JAR" "$scratch/java/pkg-temp/lib/router.jar"

# Stock Java signs three LS2 wire fixtures. The stock i2pd pure library and
# the product Rust codec then verify exactly those bytes and key selections.
javac -cp "$JAR" -d "$scratch/classes" \
    "$ROOT/tests/integration/m6-interop/java/Plan637StockLeaseSet2.java"
java -cp "$scratch/classes:$JAR" Plan637StockLeaseSet2 "$scratch/out"
g++ -std=c++20 -I"$I2PD/libi2pd" -I"$I2PD/libi2pd_client" -I"$I2PD/i18n" \
    "$ROOT/tests/integration/m6-interop/cpp/plan637-stock-i2pd-ls2.cpp" \
    -Wl,--start-group "$I2PD/libi2pd.a" "$I2PD/libi2pdclient.a" \
    "$I2PD/libi2pdlang.a" -Wl,--end-group \
    -lssl -lcrypto -lz -lboost_program_options -lpthread -latomic \
    -o "$scratch/stock-ls2-parser"
if ! "$scratch/stock-ls2-parser" "$scratch/out" >"$scratch/private.log" 2>&1; then
    echo "stock i2pd offline LS2 signature or selection gate failed" >&2; exit 1
fi
grep -Fx 'stock-i2pd-ls2-selected=hybrid-only type=6' "$scratch/private.log"
grep -Fx 'stock-i2pd-ls2-selected=dual type=6' "$scratch/private.log"
grep -Fx 'stock-i2pd-ls2-selected=classical type=4' "$scratch/private.log"

export I2PR_PLAN637_JAVA_LS2_DIRECTORY="$scratch/out" CARGO_NET_OFFLINE=true
cd "$ROOT"
cargo test --locked --offline -p i2pr-proto --test plan637_java_stock_ls2 -- \
    --ignored --exact pinned_java_stock_signed_ls2_key_selection --nocapture \
    --test-threads=1 | tee "$scratch/rust-oracle.log"
grep -Fx 'test pinned_java_stock_signed_ls2_key_selection ... ok' "$scratch/rust-oracle.log" >/dev/null \
    || grep -Fx 'test pinned_java_stock_signed_ls2_key_selection ... stock-ls2-selected=hybrid-only type=6' "$scratch/rust-oracle.log" >/dev/null
grep -Fx 'stock-ls2-selected=dual type=6' "$scratch/rust-oracle.log"
grep -Fx 'stock-ls2-selected=classical type=4' "$scratch/rust-oracle.log"
grep -F 'test result: ok. 1 passed; 0 failed;' "$scratch/rust-oracle.log"
echo "offline signed LS2 codec/selection matrix passed (not ECIES session interoperability)"
