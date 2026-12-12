#!/usr/bin/env bash
# Evidence checker for one sanitized NTCP2 inbound public-join file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-ntcp2-inbound-evidence.sh --self-test
#   bash scripts/check-public-join-ntcp2-inbound-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-ntcp2-inbound evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-ntcp2-inbound evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

counted_i2np_type() {
  local file="$1"
  grep -E -q -x \
    'i2np_type=(DatabaseLookup|DatabaseStore|DatabaseSearchReply|DeliveryStatus|TunnelData|VariableTunnelBuild|VariableTunnelBuildReply|ShortTunnelBuild|OutboundTunnelBuildReply|TunnelBuild|TunnelBuildReply)' \
    "${file}"
}

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=ntcp2-inbound" || fail "tier is not ntcp2-inbound"
  require_line "${file}" "direction=inbound" || fail "direction must be inbound"
  require_line "${file}" "noise_authenticated=1" \
    || fail "inbound NTCP2 session must reach noise_authenticated"
  require_line "${file}" "peer_scope=public" || fail "peer scope is not public"
  require_line "${file}" "accepting=1" || fail "message was not accepted before shutdown"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "second_router=0" \
    || fail "a second local router must not open the session"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"
  require_line "${file}" "before_shutdown=1" \
    || fail "message must be logged before shutdown was requested"

  counted_i2np_type "${file}" \
    || fail "i2np_type must name a counted participant message"

  grep -E -q -x 'peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "peer hash prefix must be 8 lowercase hex characters"

  if require_line "${file}" "noise_authenticated=1" && ! counted_i2np_type "${file}"; then
    fail "handshake without a counted I2NP type is not a pass"
  fi
  if grep -F -q -x 'direction=outbound' "${file}"; then
    fail "outbound direction must not appear in inbound evidence"
  fi
  if grep -F -q -x 'accepting=0' "${file}"; then
    fail "drain-only messages must not be counted"
  fi
  if grep -F -q -x 'before_shutdown=0' "${file}"; then
    fail "post-shutdown messages must not be counted"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q 'direction=outbound|peer_scope=loopback|peer_scope=private-lan|caps=f' "${file}"; then
    fail "evidence scope or direction contradicts an inbound pass"
  fi
  if grep -E -q 'published_lan_host=1|local_caps_f=1|second_router=1|accepting=0|before_shutdown=0' "${file}"; then
    fail "evidence contradicts a pass"
  fi
  if grep -E -q '192\.168\.|10\.|127\.' "${file}"; then
    fail "evidence carries a non-routable host token"
  fi
}

self_test() {
  local dir
  dir="$(mktemp -d)"
  trap 'rm -rf "${dir}"' RETURN

  must_reject() {
    local file="$1"
    local why="$2"
    if (check_file "${file}") 2>"${dir}/err"; then
      echo "${why}" >&2
      exit 1
    fi
  }

  pass_fixture() {
    cat <<'EOF'
tier=ntcp2-inbound
direction=inbound
noise_authenticated=1
i2np_type=DatabaseStore
peer_hash_prefix=20ba3fe7
peer_scope=public
accepting=1
published_lan_host=0
local_caps_f=0
second_router=0
shutdown=1
before_shutdown=1
EOF
  }

  pass_fixture >"${dir}/pass.txt"
  check_file "${dir}/pass.txt"

  pass_fixture >"${dir}/outbound.txt"
  awk '$0 == "direction=inbound" { print "direction=outbound"; next } { print }' \
    "${dir}/outbound.txt" >"${dir}/outbound-bad.txt"
  must_reject "${dir}/outbound-bad.txt" "outbound direction must be rejected"

  pass_fixture >"${dir}/not-accepting.txt"
  awk '$0 == "accepting=1" { print "accepting=0"; next } { print }' \
    "${dir}/not-accepting.txt" >"${dir}/not-accepting-bad.txt"
  must_reject "${dir}/not-accepting-bad.txt" "accepting=0 must be rejected"

  pass_fixture >"${dir}/after-shutdown.txt"
  awk '$0 == "before_shutdown=1" { print "before_shutdown=0"; next } { print }' \
    "${dir}/after-shutdown.txt" >"${dir}/after-shutdown-bad.txt"
  must_reject "${dir}/after-shutdown-bad.txt" "before_shutdown=0 must be rejected"

  cat <<'EOF' >"${dir}/handshake-only-bad.txt"
tier=ntcp2-inbound
direction=inbound
noise_authenticated=1
peer_hash_prefix=20ba3fe7
peer_scope=public
accepting=1
published_lan_host=0
local_caps_f=0
second_router=0
shutdown=1
before_shutdown=1
EOF
  must_reject "${dir}/handshake-only-bad.txt" "handshake-only must be rejected"

  cat <<'EOF' >"${dir}/full-hash-bad.txt"
tier=ntcp2-inbound
direction=inbound
noise_authenticated=1
i2np_type=DatabaseStore
peer_hash_prefix=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
peer_scope=public
accepting=1
published_lan_host=0
local_caps_f=0
second_router=0
shutdown=1
before_shutdown=1
EOF
  must_reject "${dir}/full-hash-bad.txt" "64-hex hash must be rejected"

  pass_fixture >"${dir}/caps-f-bad.txt"
  printf '%s\n' 'caps=f' >>"${dir}/caps-f-bad.txt"
  must_reject "${dir}/caps-f-bad.txt" "caps=f must be rejected"

  pass_fixture >"${dir}/lan-host-bad.txt"
  printf '%s\n' 'host=192.168.182.8' >>"${dir}/lan-host-bad.txt"
  must_reject "${dir}/lan-host-bad.txt" "LAN host tokens must be rejected"

  pass_fixture >"${dir}/loopback-bad.txt"
  awk '$0 == "peer_scope=public" { print "peer_scope=loopback"; next } { print }' \
    "${dir}/loopback-bad.txt" >"${dir}/loopback-bad2.txt"
  mv "${dir}/loopback-bad2.txt" "${dir}/loopback-bad.txt"
  must_reject "${dir}/loopback-bad.txt" "loopback scope must be rejected"

  echo "public-join-ntcp2-inbound evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-ntcp2-inbound evidence: ok"
else
  echo "usage: bash scripts/check-public-join-ntcp2-inbound-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi