#!/usr/bin/env bash
# Evidence checker for one sanitized NTCP2-first public-join file, or its
# rejections under --self-test. It never contacts the network.
#
# ADR 0049: a qualified public NTCP2 peer receives the participant lookup on
# NTCP2 first. Handshake-only, SSU2-first lookup while NTCP2 is up, and
# LAN-published fixtures fail.
#
#   bash scripts/check-public-join-ntcp2-first-evidence.sh --self-test
#   bash scripts/check-public-join-ntcp2-first-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-ntcp2-first evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-ntcp2-first evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

lookup_has_outcome() {
  local file="$1"
  if grep -E -q -x 'lookup_reply=(DatabaseStore|DatabaseSearchReply)' "${file}"; then
    return 0
  fi
  require_line "${file}" "lookup_acked=1"
}

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=ntcp2-first" || fail "tier is not ntcp2-first"
  require_line "${file}" "lookup_transport=ntcp2" || fail "lookup must name transport=ntcp2"
  require_line "${file}" "peer_scope=public" || fail "peer scope is not public"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "hardcoded_peer=0" || fail "peer must come from the netdb"
  require_line "${file}" "second_router=0" || fail "a second router was started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"
  require_line "${file}" "skipped_no_ssu2_unchanged=1" \
    || fail "skipped_no_ssu2 counter contract must hold"

  grep -E -q -x 'peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "peer hash prefix must be 8 lowercase hex characters"
  grep -E -q -x 'lookup_message_id=[1-9][0-9]*' "${file}" \
    || fail "lookup message id must be a non-zero decimal"
  # A positive NTCP2-only count is sufficient. Zero is sufficient only when
  # the answering peer publishes SSU2 as well and the lookup was still NTCP2:
  # that is the dual-address case. An omitted count still fails.
  if grep -E -q -x 'ntcp2_only_routers=[1-9][0-9]*' "${file}"; then
    :
  elif require_line "${file}" "ntcp2_only_routers=0" \
    && require_line "${file}" "dual_address_lookup=1" \
    && require_line "${file}" "answering_peer_publishes_ssu2=1"; then
    :
  else
    fail "ntcp2_only_routers must be at least 1, or 0 with a dual-address NTCP2 lookup"
  fi

  lookup_has_outcome "${file}" \
    || fail "lookup requires DatabaseStore, DatabaseSearchReply, or lookup_acked=1"

  if grep -E -q -x 'lookup_transport=ssu2' "${file}" \
    && grep -E -q -x 'ntcp2_session_present=1' "${file}"; then
    fail "SSU2 lookup is forbidden while NTCP2 session is present"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q '192\.168\.|10\.|127\.' "${file}"; then
    fail "evidence carries a non-routable host token"
  fi
  if grep -F -q 'caps=f' "${file}"; then
    fail "caps=f must not appear"
  fi
  if grep -F -q 'ssu2_outbound_dial_established' "${file}" \
    && ! lookup_has_outcome "${file}"; then
    fail "SSU2 handshake alone is not lookup acceptance"
  fi
  if grep -F -q 'NTCP2 authenticated outbound link promoted' "${file}" \
    && ! lookup_has_outcome "${file}"; then
    fail "NTCP2 handshake alone is not lookup acceptance"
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
tier=ntcp2-first
lookup_transport=ntcp2
peer_scope=public
peer_hash_prefix=0123abcd
lookup_message_id=1244270
lookup_reply=DatabaseStore
lookup_acked=0
published_lan_host=0
local_caps_f=0
hardcoded_peer=0
second_router=0
shutdown=1
ntcp2_only_routers=3
skipped_no_ssu2_unchanged=1
ntcp2_session_present=1
EOF
  }

  pass_fixture >"${dir}/pass.txt"
  check_file "${dir}/pass.txt"

  pass_fixture >"${dir}/dual-address.txt"
  awk '$0 == "ntcp2_only_routers=3" { print "ntcp2_only_routers=0"; next } { print }' \
    "${dir}/dual-address.txt" >"${dir}/dual-address-pass.txt"
  printf '%s\n' 'dual_address_lookup=1' 'answering_peer_publishes_ssu2=1' \
    >>"${dir}/dual-address-pass.txt"
  check_file "${dir}/dual-address-pass.txt"

  pass_fixture >"${dir}/zero-only.txt"
  awk '$0 == "ntcp2_only_routers=3" { print "ntcp2_only_routers=0"; next } { print }' \
    "${dir}/zero-only.txt" >"${dir}/zero-only-bad.txt"
  must_reject "${dir}/zero-only-bad.txt" \
    "ntcp2_only_routers=0 without a dual-address lookup must be rejected"

  pass_fixture >"${dir}/ssu2-while-ntcp2.txt"
  awk '$0 == "lookup_transport=ntcp2" { print "lookup_transport=ssu2"; next } { print }' \
    "${dir}/ssu2-while-ntcp2.txt" >"${dir}/ssu2-while-ntcp2-bad.txt"
  must_reject "${dir}/ssu2-while-ntcp2-bad.txt" \
    "SSU2 lookup with NTCP2 session present must be rejected"

  pass_fixture >"${dir}/handshake-only.txt"
  cat <<'EOF' >"${dir}/handshake-only-bad.txt"
tier=ntcp2-first
lookup_transport=ntcp2
peer_scope=public
peer_hash_prefix=0123abcd
lookup_message_id=1244270
published_lan_host=0
local_caps_f=0
hardcoded_peer=0
second_router=0
shutdown=1
ntcp2_only_routers=1
skipped_no_ssu2_unchanged=1
ntcp2_session_present=1
NTCP2 authenticated outbound link promoted=1
ssu2_outbound_dial_established=1
EOF
  must_reject "${dir}/handshake-only-bad.txt" "handshake-only must be rejected"

  pass_fixture >"${dir}/lan-host.txt"
  printf '%s\n' 'host=192.168.182.143' >>"${dir}/lan-host.txt"
  must_reject "${dir}/lan-host.txt" "LAN host tokens must be rejected"

  pass_fixture >"${dir}/full-hash.txt"
  printf '%s\n' 'note=deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef' \
    >>"${dir}/full-hash.txt"
  must_reject "${dir}/full-hash.txt" "full hash must be rejected"

  echo "public-join-ntcp2-first evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-ntcp2-first evidence: ok"
else
  echo "usage: bash scripts/check-public-join-ntcp2-first-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi