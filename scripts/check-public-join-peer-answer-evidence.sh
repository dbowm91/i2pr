#!/usr/bin/env bash
# Evidence checker for one sanitized public-join peer-answer file, or its
# rejections under --self-test. It never contacts the network.
#
# ADR 0047: the SSU2 host in the published record is the observed public
# address, not the LAN bind. A pass is peer acceptance of the session
# together with a DatabaseLookup reply or ACK, not a local SessionConfirmed
# log line alone.
#
#   bash scripts/check-public-join-peer-answer-evidence.sh --self-test
#   bash scripts/check-public-join-peer-answer-evidence.sh <evidence-file>
set -euo pipefail

fail() {
  echo "public-join-peer-answer evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

check_file() {
  local file="$1"
  local reply_count ack_count
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=peer-answer" || fail "tier is not peer-answer"
  require_line "${file}" "external_ipv4_set=1" || fail "external IPv4 was not set on the run"
  require_line "${file}" "handshake_host_is_external=1" \
    || fail "handshake host is not the external address"
  require_line "${file}" "handshake_host_is_lan_bind=0" \
    || fail "handshake host must not be the LAN bind"
  require_line "${file}" "peer_accepted=1" || fail "peer did not accept the session"
  require_line "${file}" "local_established_counted_as_acceptance=0" \
    || fail "local established must not stand in for peer acceptance"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "hardcoded_peer=0" || fail "peer must come from the netdb"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "r1_measured=0" || fail "R1 must not be measured in this file"
  require_line "${file}" "r2_public_measured=0" \
    || fail "R2-public must not be measured in this file"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"
  require_line "${file}" "retransmit_schedule_exhausted=0" \
    || fail "lookup retransmit schedule was exhausted"

  reply_count="$(grep -c -E -x 'lookup_reply=(none|DatabaseStore|DatabaseSearchReply)' "${file}" || true)"
  [[ "${reply_count}" -eq 1 ]] \
    || fail "lookup reply must be exactly one of none, DatabaseStore, or DatabaseSearchReply"

  ack_count="$(grep -c -E -x 'lookup_acked=[01]' "${file}" || true)"
  [[ "${ack_count}" -eq 1 ]] || fail "lookup_acked must be exactly 0 or 1"

  grep -E -q -x 'peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "peer hash prefix must be 8 lowercase hex characters"

  if require_line "${file}" "lookup_reply=none" \
    && require_line "${file}" "lookup_acked=0"; then
    fail "peer acceptance requires a lookup reply or an ACK"
  fi

  if grep -F -q 'ssu2_outbound_dial_established' "${file}"; then
    fail "local SessionConfirmed log is not peer acceptance"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q 'local_caps_f=1|caps=f' "${file}"; then
    fail "local capability advertisement is present"
  fi
  if grep -E -q 'published_lan_host=1|hardcoded_peer=1|handshake_host_is_lan_bind=1' "${file}"; then
    fail "evidence marks a forbidden LAN host, hardcoded peer, or LAN bind"
  fi
  if grep -E -q 'local_established_counted_as_acceptance=1' "${file}"; then
    fail "local established is counted as acceptance"
  fi
  if grep -E -q -x 'r1_measured=1|r2_public_measured=1|retransmit_schedule_exhausted=1|peer_accepted=0' "${file}"; then
    fail "evidence contradicts a peer-answer pass"
  fi
  if grep -E -q '192\.168\.|10\.' "${file}"; then
    fail "evidence carries a published LAN host token"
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

  base_fixture() {
    cat <<'EOF'
tier=peer-answer
external_ipv4_set=1
handshake_host_is_external=1
handshake_host_is_lan_bind=0
peer_accepted=1
local_established_counted_as_acceptance=0
published_lan_host=0
hardcoded_peer=0
local_caps_f=0
r1_measured=0
r2_public_measured=0
shutdown=1
retransmit_schedule_exhausted=0
peer_hash_prefix=0123abcd
EOF
  }

  base_fixture >"${dir}/store.txt"
  printf '%s\n' 'lookup_reply=DatabaseStore' 'lookup_acked=0' >>"${dir}/store.txt"
  check_file "${dir}/store.txt"

  base_fixture >"${dir}/acked.txt"
  printf '%s\n' 'lookup_reply=none' 'lookup_acked=1' >>"${dir}/acked.txt"
  check_file "${dir}/acked.txt"

  base_fixture >"${dir}/search.txt"
  printf '%s\n' 'lookup_reply=DatabaseSearchReply' 'lookup_acked=0' >>"${dir}/search.txt"
  check_file "${dir}/search.txt"

  base_fixture >"${dir}/local-established.txt"
  printf '%s\n' \
    'lookup_reply=none' \
    'lookup_acked=0' \
    'ssu2_outbound_dial_established=1' \
    >>"${dir}/local-established.txt"
  must_reject "${dir}/local-established.txt" \
    "local SessionConfirmed must not pass as peer acceptance"

  base_fixture >"${dir}/lan-host.txt"
  awk '$0 == "published_lan_host=0" { print "published_lan_host=1"; next } { print }' \
    "${dir}/lan-host.txt" >"${dir}/lan-host-bad.txt"
  printf '%s\n' 'lookup_reply=DatabaseStore' 'lookup_acked=0' >>"${dir}/lan-host-bad.txt"
  must_reject "${dir}/lan-host-bad.txt" "published LAN host must be rejected"

  base_fixture >"${dir}/caps.txt"
  awk '$0 == "local_caps_f=0" { print "local_caps_f=1"; next } { print }' \
    "${dir}/caps.txt" >"${dir}/caps-bad.txt"
  printf '%s\n' 'lookup_reply=DatabaseStore' 'lookup_acked=0' >>"${dir}/caps-bad.txt"
  must_reject "${dir}/caps-bad.txt" "local_caps_f=1 must be rejected"

  base_fixture >"${dir}/hardcoded.txt"
  awk '$0 == "hardcoded_peer=0" { print "hardcoded_peer=1"; next } { print }' \
    "${dir}/hardcoded.txt" >"${dir}/hardcoded-bad.txt"
  printf '%s\n' 'lookup_reply=DatabaseStore' 'lookup_acked=0' >>"${dir}/hardcoded-bad.txt"
  must_reject "${dir}/hardcoded-bad.txt" "hardcoded peer must be rejected"

  base_fixture >"${dir}/no-reply-no-ack.txt"
  printf '%s\n' 'lookup_reply=none' 'lookup_acked=0' >>"${dir}/no-reply-no-ack.txt"
  must_reject "${dir}/no-reply-no-ack.txt" \
    "peer_accepted without reply or ACK must be rejected"

  base_fixture >"${dir}/retransmit.txt"
  awk '$0 == "retransmit_schedule_exhausted=0" { print "retransmit_schedule_exhausted=1"; next } { print }' \
    "${dir}/retransmit.txt" >"${dir}/retransmit-bad.txt"
  printf '%s\n' 'lookup_reply=DatabaseStore' 'lookup_acked=0' >>"${dir}/retransmit-bad.txt"
  must_reject "${dir}/retransmit-bad.txt" "retransmit schedule exhausted must be rejected"

  base_fixture >"${dir}/leaks.txt"
  printf '%s\n' \
    'lookup_reply=DatabaseStore' \
    'lookup_acked=0' \
    'source=https://example.invalid/i2pseeds.su3' \
    'full_hash=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' \
    >>"${dir}/leaks.txt"
  must_reject "${dir}/leaks.txt" "URL and 64-hex hash must be rejected"

  echo "public-join-peer-answer evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-peer-answer evidence: ok"
else
  echo "usage: bash scripts/check-public-join-peer-answer-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi