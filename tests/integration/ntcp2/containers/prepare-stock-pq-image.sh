#!/usr/bin/env bash
# Network-enabled image construction: code acquisition and build only.
# Do not invoke stock router binaries, even for a version probe, here.
set -euo pipefail
[[ $# -eq 1 && ( "$1" == i2pd || "$1" == java || "$1" == java-current ) ]] || exit 64
reference="$1"
root="$PWD"

# Official Rust components and independently retrieved checksums.
mkdir -p /work/rust /work/rust-download
cd /work/rust-download
for component in rustc rust-std cargo; do
    file="$component-1.95.0-x86_64-unknown-linux-gnu.tar.xz"
    curl --fail --retry 2 --location --silent --show-error \
        "https://static.rust-lang.org/dist/$file" -o "$file"
    curl --fail --retry 2 --location --silent --show-error \
        "https://static.rust-lang.org/dist/$file.sha256" -o "$file.sha256"
    sha256sum --check "$file.sha256"
    tar -xJf "$file"
    bash "${file%.tar.xz}/install.sh" --prefix=/work/rust --disable-ldconfig
    rm -rf "${file%.tar.xz}" "$file" "$file.sha256"
done
cd "$root"
rustc --version
cargo build --locked -p i2pr-daemon -p i2pr-interop

fetch_tag() {
    local repo="$1" tag="$2" tag_object="$3" pin="$4" target="$5"
    mkdir -p "$target"
    git -C "$target" init -q
    git -C "$target" remote add origin "$repo"
    git -C "$target" fetch --depth 1 --no-tags origin "refs/tags/$tag:refs/tags/$tag"
    test "$(git -C "$target" cat-file -t "refs/tags/$tag")" = tag
    test "$(git -C "$target" rev-parse "refs/tags/$tag")" = "$tag_object"
    test "$(git -C "$target" rev-parse "refs/tags/$tag^{}")" = "$pin"
    git -C "$target" checkout --detach "$pin"
    test "$(git -C "$target" rev-parse HEAD)" = "$pin"
    local dirty
    dirty="$(git -C "$target" status --porcelain --untracked-files=no)"
    test -z "$dirty"
    echo "official-tag=$repo $tag object=$tag_object commit=$pin"
}

case "$reference" in
    i2pd)
        pin=635b013a612ff47278ef02acf8580a28e10e26c5
        source="$root/target/interop/cache/ssu2/i2pd-source"
        cache="$root/target/interop/cache/ssu2/i2pd/$pin"
        fetch_tag https://github.com/PurpleI2P/i2pd.git 2.61.0 \
            4fef5596f366be4b174a4d090d118e7679707a38 "$pin" "$source"
        openssl version | grep -F 'OpenSSL 3.5.10 '
        mkdir -p "$cache/bin"
        if ! (cd "$source" && make -j2 USE_UPNP=no DEBUG=0) > /work/i2pd-build.log 2>&1; then
            tail -50 /work/i2pd-build.log >&2
            exit 1
        fi
        dirty="$(git -C "$source" status --porcelain --untracked-files=no)"
        test -z "$dirty"
        install -m 0755 "$source/i2pd" "$cache/bin/i2pd"
        # Read-only ELF inspection; no stock binary execution in build stage.
        readelf -Ws "$cache/bin/i2pd" | grep 'EVP_PKEY_encapsulate@'
        readelf -Ws "$cache/bin/i2pd" | grep 'EVP_PKEY_decapsulate@'
        printf '%s\n' "$pin" > "$cache/source-revision.txt"
        printf '%s\n' https://github.com/PurpleI2P/i2pd.git > "$cache/source-repository.txt"
        printf '%s\n' 2.61.0 > "$cache/source-version.txt"
        printf '%s\n' 'make -j2 USE_UPNP=no DEBUG=0' > "$cache/build-command.txt"
        sha256sum "$cache/bin/i2pd" | tee "$cache/build-sha256.txt"
        ;;
    java|java-current)
        if [[ "$reference" == java-current ]]; then
            pin=a1c317c73c9cbd0b25c210dd5bd7b6baa71197c7
            tag_object=1e85daffd1d5ab4add91a0fc7af30525dcca2808
            version=2.14.1
        else
            pin=9134f808337b401e8e53c73734c81fab04280c9d
            tag_object=3dce17b4ff55f8d7674d25eb3c742b9c84e2581e
            version=2.13.0
        fi
        source="$root/target/interop/m6-java-sources/i2p.i2p-$pin"
        cache="$root/target/interop/cache/m6-java/$pin"
        fetch_tag https://github.com/i2p/i2p.i2p.git "i2p-$version" \
            "$tag_object" "$pin" "$source"
        if ! (cd "$source" && ant -DnoExe=true -Dwith-gettext-base=false \
                -Dwith-libgetopt-java=false updater preppkg) > /work/java-build.log 2>&1; then
            tail -50 /work/java-build.log >&2
            exit 1
        fi
        dirty="$(git -C "$source" status --porcelain --untracked-files=no)"
        test -z "$dirty"
        mkdir -p "$cache"
        cp -a "$source/pkg-temp/." "$cache/"
        test -f "$cache/lib/router.jar"
        python3 -B -c 'import sys, zipfile; m=zipfile.ZipFile(sys.argv[1]).read("META-INF/MANIFEST.MF"); sys.exit(0 if ("Implementation-Version: "+sys.argv[2]+"-0").encode() in m else 2)' "$cache/lib/router.jar" "$version"
        sha256sum "$cache/lib/router.jar" "$cache/lib/i2p.jar" | tee "$cache/build-sha256.txt"
        ;;
esac
echo "exact reference build artifacts staged; no router executed"
