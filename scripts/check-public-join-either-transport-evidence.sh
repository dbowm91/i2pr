#!/usr/bin/env bash
# Evidence checker for one sanitized either-transport public-join file, or its
# rejections under --self-test. It never contacts the network.
#
# ADR 0048: on one run a public peer answers the participant lookup on NTCP2
# and on SSU2. Handshake-only, single-family, and LAN-published fixtures fail.
#
#   bash scripts/check-public-join-either-transport-evidence.sh --self-test
#   bash scripts/check-public-join-either-transport-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-either-transport evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-either-transport evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

family_has_outcome() {
  local file="$1"
  local family="$2"
  if grep -E -q -x "${family}_lookup_reply=(DatabaseStore|DatabaseSearchReply)" "${file}"; then
    return 0
  fi
  require_line "${file}" "${family}_lookup_acked=1"
}

check_file() {
  local file="$1"
  local ssu2_id ntcp2_id
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=either-transport-peer-answer" \
    || fail "tier is not either-transport-peer-answer"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "ntcp2_published=0" \
    || fail "NTCP2 address must not be published on this run"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"
  require_line "${file}" "hardcoded_peer=0" || fail "peer must come from the netdb"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"

  require_line "${file}" "ssu2_peer_scope=public" || fail "SSU2 peer scope is not public"
  require_line "${file}" "ntcp2_peer_scope=public" || fail "NTCP2 peer scope is not public"
  require_line "${file}" "ssu2_peer_accepted=1" \
    || fail "SSU2 peer did not accept the session"
  require_line "${file}" "ntcp2_peer_accepted=1" \
    || fail "NTCP2 peer did not accept the session"

  grep -E -q -x 'ssu2_peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "SSU2 peer hash prefix must be 8 lowercase hex characters"
  grep -E -q -x 'ntcp2_peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "NTCP2 peer hash prefix must be 8 lowercase hex characters"

  grep -E -q -x 'ssu2_lookup_message_id=[1-9][0-9]*' "${file}" \
    || fail "SSU2 lookup message id must be a non-zero decimal"
  grep -E -q -x 'ntcp2_lookup_message_id=[1-9][0-9]*' "${file}" \
    || fail "NTCP2 lookup message id must be a non-zero decimal"

  ssu2_id="$(grep -E -x 'ssu2_lookup_message_id=[0-9]+' "${file}" | head -n1 | cut -d= -f2)"
  ntcp2_id="$(grep -E -x 'ntcp2_lookup_message_id=[0-9]+' "${file}" | head -n1 | cut -d= -f2)"
  [[ -n "${ssu2_id}" && -n "${ntcp2_id}" && "${ssu2_id}" != "${ntcp2_id}" ]] \
    || fail "lookup message ids must be distinct"

  family_has_outcome "${file}" "ssu2" \
    || fail "SSU2 requires DatabaseStore, DatabaseSearchReply, or lookup_acked=1"
  family_has_outcome "${file}" "ntcp2" \
    || fail "NTCP2 requires DatabaseStore, DatabaseSearchReply, or lookup_acked=1"

  if grep -F -q 'NTCP2 authenticated outbound link promoted' "${file}" \
    && ! require_line "${file}" "ntcp2_peer_accepted=1"; then
    fail "NTCP2 handshake alone is not peer acceptance"
  fi
  if grep -F -q 'ssu2_outbound_dial_established' "${file}" \
    && ! require_line "${file}" "ssu2_peer_accepted=1"; then
    fail "SSU2 SessionConfirmed alone is not peer acceptance"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q 'peer_scope=loopback|peer_scope=private-lan|ssu2_peer_scope=loopback|ssu2_peer_scope=private-lan|ntcp2_peer_scope=loopback|ntcp2_peer_scope=private-lan' "${file}"; then
    fail "evidence scope is not public"
  fi
  if grep -E -q 'published_lan_host=1|ntcp2_published=1|hardcoded_peer=1|local_caps_f=1|caps=f' "${file}"; then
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
tier=either-transport-peer-answer
published_lan_host=0
ntcp2_published=0
shutdown=1
hardcoded_peer=0
local_caps_f=0
ssu2_peer_scope=public
ntcp2_peer_scope=public
ssu2_peer_accepted=1
ntcp2_peer_accepted=1
ssu2_peer_hash_prefix=0123abcd
ntcp2_peer_hash_prefix=89abcdef
ssu2_lookup_message_id=1244270
ntcp2_lookup_message_id=87654321
ssu2_lookup_reply=DatabaseStore
ssu2_lookup_acked=0
ntcp2_lookup_reply=none
ntcp2_lookup_acked=1
EOF
  }

  pass_fixture >"${dir}/pass.txt"
  check_file "${dir}/pass.txt"

  pass_fixture >"${dir}/ssu2-only.txt"
  awk '$0 == "ntcp2_peer_accepted=1" { print "ntcp2_peer_accepted=0"; next } { print }' \
    "${dir}/ssu2-only.txt" >"${dir}/ssu2-only-bad.txt"
  must_reject "${dir}/ssu2-only-bad.txt" "NTCP2-only acceptance must be rejected"

  pass_fixture >"${dir}/ntcp2-only.txt"
  awk '$0 == "ssu2_peer_accepted=1" { print "ssu2_peer_accepted=0"; next } { print }' \
    "${dir}/ntcp2-only.txt" >"${dir}/ntcp2-only-bad.txt"
  must_reject "${dir}/ntcp2-only-bad.txt" "SSU2-only acceptance must be rejected"

  pass_fixture >"${dir}/handshake-only.txt"
  cat <<'EOF' >"${dir}/handshake-only-bad.txt"
tier=either-transport-peer-answer
published_lan_host=0
ntcp2_published=0
shutdown=1
hardcoded_peer=0
local_caps_f=0
ssu2_peer_scope=public
ntcp2_peer_scope=public
ssu2_peer_accepted=0
ntcp2_peer_accepted=0
NTCP2 authenticated outbound link promoted=1
ssu2_outbound_dial_established=1
ssu2_peer_hash_prefix=0123abcd
ntcp2_peer_hash_prefix=89abcdef
ssu2_lookup_message_id=1244270
ntcp2_lookup_message_id=87654321
ssu2_lookup_reply=none
ssu2_lookup_acked=0
ntcp2_lookup_reply=none
ntcp2_lookup_acked=0
EOF
  must_reject "${dir}/handshake-only-bad.txt" "handshake-only must be rejected"

  pass_fixture >"${dir}/loopback.txt"
  awk '$0 == "ssu2_peer_scope=public" { print "ssu2_peer_scope=loopback"; next } { print }' \
    "${dir}/loopback.txt" >"${dir}/loopback-bad.txt"
  must_reject "${dir}/loopback-bad.txt" "loopback scope must be rejected"

  pass_fixture >"${dir}/private-lan.txt"
  awk '$0 == "ntcp2_peer_scope=public" { print "ntcp2_peer_scope=private-lan"; next } { print }' \
    "${dir}/private-lan.txt" >"${dir}/private-lan-bad.txt"
  must_reject "${dir}/private-lan-bad.txt" "private-lan scope must be rejected"

  pass_fixture >"${dir}/lan-published.txt"
  awk '$0 == "ntcp2_published=0" { print "ntcp2_published=1"; next } { print }' \
    "${dir}/lan-published.txt" >"${dir}/lan-published-bad.txt"
  must_reject "${dir}/lan-published-bad.txt" "LAN-published NTCP2 must be rejected"

  pass_fixture >"${dir}/same-id.txt"
  awk '$0 == "ntcp2_lookup_message_id=87654321" { print "ntcp2_lookup_message_id=1244270"; next } { print }' \
    "${dir}/same-id.txt" >"${dir}/same-id-bad.txt"
  must_reject "${dir}/same-id-bad.txt" "identical lookup ids must be rejected"

  pass_fixture >"${dir}/lan-host-bad.txt"
  printf '%s\n' 'ssu2_host=192.168.182.143' >>"${dir}/lan-host-bad.txt"
  must_reject "${dir}/lan-host-bad.txt" "LAN host tokens must be rejected"

  echo "public-join-either-transport evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-either-transport evidence: ok"
else
  echo "usage: bash scripts/check-public-join-either-transport-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi