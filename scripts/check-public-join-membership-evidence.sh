#!/usr/bin/env bash
# Evidence checker for one sanitized public-join membership file, or its
# rejections under --self-test. It never contacts the network.
#
# ADR 0046: joining is a netdb at or above the sparsity floor, one live
# session, and one participant I2NP on that session before shutdown.
# A confirmed address, a self-store, a correlated self-lookup, a
# DeliveryStatus, a peer test, and sessions remaining after shutdown
# are recorded as not required. A file that marks any of them required
# is rejected.
#
#   bash scripts/check-public-join-membership-evidence.sh --self-test
#   bash scripts/check-public-join-membership-evidence.sh <evidence-file>
set -euo pipefail

fail() {
  echo "public-join-membership evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

check_file() {
  local file="$1"
  local key
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=join" || fail "tier is not join"
  require_line "${file}" "ignore_gate=1" || fail "evidence was not produced under the ignore gate"
  require_line "${file}" "session_established=1" || fail "session is not established"
  require_line "${file}" "participant_i2np=DatabaseLookup" || fail "participant I2NP is not a DatabaseLookup"
  require_line "${file}" "participant_i2np_before_shutdown=1" \
    || fail "participant I2NP was not handed off before shutdown"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  grep -E -q -x 'netdb_routers=([5-9][0-9]|[1-9][0-9]{2,})' "${file}" \
    || fail "netdb router count must be an integer of at least 50"
  grep -E -q -x 'netdb_floodfills=([5-9]|[1-9][0-9]+)' "${file}" \
    || fail "netdb floodfill count must be an integer of at least 5"
  grep -E -q -x 'lookup_reply=(none|DatabaseStore|DatabaseSearchReply)' "${file}" \
    || fail "lookup reply must be none, DatabaseStore, or DatabaseSearchReply"
  grep -E -q -x 'peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "peer hash prefix must be 8 lowercase hex characters"
  for key in \
    confirmed_address_required \
    self_store_required \
    correlated_self_lookup_required \
    delivery_status_required \
    peer_test_required \
    sessions_after_shutdown_required
  do
    require_line "${file}" "${key}=0" || fail "${key} must be 0"
  done
  if grep -E -q -x '(confirmed_address_required|self_store_required|correlated_self_lookup_required|delivery_status_required|peer_test_required|sessions_after_shutdown_required)=1' "${file}"; then
    fail "an addressability proof is marked required"
  fi
  if grep -E -q 'https?://|routerInfo-|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a raw router identity, a URL, or a full hash"
  fi
  if grep -E -q 'local_caps_f=1|caps=f' "${file}"; then
    fail "local capability advertisement is present"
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

  rewrite() {
    local name="$1"
    local from="$2"
    local to="$3"
    local why="$4"
    awk -v from="${from}" -v to="${to}" '
      $0 == from { print to; next }
      { print }
    ' "${dir}/good.txt" >"${dir}/${name}.txt"
    if cmp -s "${dir}/good.txt" "${dir}/${name}.txt"; then
      echo "inversion ${name} did not change the good file" >&2
      exit 1
    fi
    must_reject "${dir}/${name}.txt" "${why}"
  }

  cat >"${dir}/good.txt" <<'EOF'
tier=join
ignore_gate=1
netdb_routers=50
netdb_floodfills=5
session_established=1
peer_hash_prefix=0123abcd
participant_i2np=DatabaseLookup
participant_i2np_before_shutdown=1
lookup_reply=none
confirmed_address_required=0
self_store_required=0
correlated_self_lookup_required=0
delivery_status_required=0
peer_test_required=0
sessions_after_shutdown_required=0
local_caps_f=0
EOF
  check_file "${dir}/good.txt"
  awk '$0 == "lookup_reply=none" { print "lookup_reply=DatabaseStore"; next } { print }' \
    "${dir}/good.txt" >"${dir}/reply-store.txt"
  check_file "${dir}/reply-store.txt"
  awk '$0 == "lookup_reply=none" { print "lookup_reply=DatabaseSearchReply"; next } { print }' \
    "${dir}/good.txt" >"${dir}/reply-search.txt"
  check_file "${dir}/reply-search.txt"
  awk '
    $0 == "netdb_routers=50" { print "netdb_routers=77"; next }
    $0 == "netdb_floodfills=5" { print "netdb_floodfills=27"; next }
    { print }
  ' "${dir}/good.txt" >"${dir}/above-floor.txt"
  check_file "${dir}/above-floor.txt"

  rewrite tier 'tier=join' 'tier=R1' \
    "a file whose tier is not join must be rejected"
  rewrite ungated 'ignore_gate=1' 'ignore_gate=0' \
    "a file produced without the ignore gate must be rejected"
  rewrite no-session 'session_established=1' 'session_established=0' \
    "a file without an established session must be rejected"
  rewrite late-i2np 'participant_i2np_before_shutdown=1' 'participant_i2np_before_shutdown=0' \
    "a file whose participant I2NP was not sent before shutdown must be rejected"
  rewrite wrong-i2np 'participant_i2np=DatabaseLookup' 'participant_i2np=DatabaseStore' \
    "participant I2NP other than DatabaseLookup must be rejected"
  rewrite routers 'netdb_routers=50' 'netdb_routers=49' \
    "a netdb below the router floor must be rejected"
  rewrite floodfills 'netdb_floodfills=5' 'netdb_floodfills=4' \
    "a netdb below the floodfill floor must be rejected"
  rewrite upper-prefix 'peer_hash_prefix=0123abcd' 'peer_hash_prefix=0123ABCD' \
    "a peer hash prefix that is not 8 lowercase hex characters must be rejected"
  rewrite short-prefix 'peer_hash_prefix=0123abcd' 'peer_hash_prefix=0123abc' \
    "a peer hash prefix shorter than 8 hex characters must be rejected"
  rewrite bad-reply 'lookup_reply=none' 'lookup_reply=DeliveryStatus' \
    "a lookup reply other than none, DatabaseStore, or DatabaseSearchReply must be rejected"
  rewrite confirmed 'confirmed_address_required=0' 'confirmed_address_required=1' \
    "a file that requires a confirmed address must be rejected"
  rewrite self-store 'self_store_required=0' 'self_store_required=1' \
    "a file that requires a self-store must be rejected"
  rewrite self-lookup 'correlated_self_lookup_required=0' 'correlated_self_lookup_required=1' \
    "a file that requires a correlated self-lookup must be rejected"
  rewrite delivery 'delivery_status_required=0' 'delivery_status_required=1' \
    "a file that requires a DeliveryStatus must be rejected"
  rewrite peer-test 'peer_test_required=0' 'peer_test_required=1' \
    "a file that requires a peer test must be rejected"
  rewrite after-shutdown 'sessions_after_shutdown_required=0' 'sessions_after_shutdown_required=1' \
    "a file that requires sessions after shutdown must be rejected"
  rewrite caps-bit 'local_caps_f=0' 'local_caps_f=1' \
    "a file with local_caps_f=1 must be rejected"

  cp "${dir}/good.txt" "${dir}/caps.txt"
  printf '%s\n' 'caps=f' >>"${dir}/caps.txt"
  must_reject "${dir}/caps.txt" "a file claiming caps=f must be rejected"

  cp "${dir}/good.txt" "${dir}/url.txt"
  printf '%s\n' 'source=https://example.invalid/i2pseeds.su3' >>"${dir}/url.txt"
  must_reject "${dir}/url.txt" "a file carrying a URL must be rejected"

  cp "${dir}/good.txt" "${dir}/full-hash.txt"
  printf '%s\n' 'full_hash=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' \
    >>"${dir}/full-hash.txt"
  must_reject "${dir}/full-hash.txt" "a file carrying a 64-hex hash must be rejected"

  echo "public-join-membership evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-membership evidence: ok"
else
  echo "usage: bash scripts/check-public-join-membership-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi
