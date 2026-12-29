# Independent controlled stock fixture image; not a production image.
FROM docker.io/library/debian@sha256:110eb7328fd5fe79e6ffe98b9049db1d444f645f6978f5b3575aefdf998d4dea
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG REFERENCE
RUN set -eu; \
    test -r /usr/share/keyrings/debian-archive-keyring.gpg; \
    rm -f /etc/apt/sources.list /etc/apt/sources.list.d/debian.sources; \
    printf '%s\n' \
      'deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no] http://snapshot.debian.org/archive/debian/20261221T000000Z/ trixie main' \
      'deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no] http://snapshot.debian.org/archive/debian/20261221T000000Z/ trixie-updates main' \
      'deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no] http://snapshot.debian.org/archive/debian-security/20261221T000000Z/ trixie-security main' \
      > /etc/apt/sources.list; \
    apt-get -o Dir::Etc::sourceparts=- -o Dir::Etc::sourcelist=/etc/apt/sources.list update; \
    apt-get -o Dir::Etc::sourceparts=- -o Dir::Etc::sourcelist=/etc/apt/sources.list install -y --no-install-recommends \
      ca-certificates curl git python3 iproute2 util-linux xz-utils perl \
      build-essential zlib1g-dev libboost1.83-dev=1.83.0-4.2 \
      libboost-program-options1.83-dev=1.83.0-4.2 \
      libssl-dev=3.5.10-1~deb13u1 libssl3t64=3.5.10-1~deb13u1 \
      openssl=3.5.10-1~deb13u1 openjdk-21-jdk-headless=21.0.13.1+2-1~deb13u1 \
      ant=1.10.15-1 gettext=0.23.1-2; \
    dpkg-query -W build-essential libboost1.83-dev libboost-program-options1.83-dev \
      libssl-dev libssl3t64 openssl openjdk-21-jdk-headless ant gettext iproute2; \
    rm -rf /var/lib/apt/lists/*; \
    groupadd --gid 10001 stock; useradd --uid 10001 --gid 10001 --create-home stock; \
    mkdir -p /work; chown 10001:10001 /work
COPY --chown=10001:10001 source /work/i2pr
USER 10001:10001
ENV HOME=/home/stock CARGO_HOME=/work/cargo CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 \
    PATH=/work/rust/bin:${PATH} RUSTC=/work/rust/bin/rustc
WORKDIR /work/i2pr
RUN bash tests/integration/ntcp2/containers/prepare-stock-pq-image.sh "$REFERENCE"
