#!/usr/bin/env bash
# Evidence checker for one sanitized public-join publish file, or its
# rejections under --self-test. It never contacts the network.
#
# A confirming peer test publishes ssu2.external_ipv4 in a DatabaseStore to a
# public floodfill. A SessionConfirmed log alone, a LAN host, and a
# lookup-reply fixture without that confirmation are not this pass.
#
#   bash scripts/check-public-join-publish-evidence.sh --self-test
#   bash scripts/check-public-join-publish-evidence.sh <evidence-file>
set -euo pipefail

fail() {
  echo "public-join-publish evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "peer_scope=public" || fail "peer scope is not public"
  require_line "${file}" "peer_test_confirmed=1" \
    || fail "peer test did not confirm the external host"
  require_line "${file}" "published_host_is_external=1" \
    || fail "published host is not the external address"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "store_attempted=1" || fail "no DatabaseStore was attempted"

  grep -E -q -x 'floodfill_prefix=[0-9a-f]{8}' "${file}" \
    || fail "floodfill prefix must be 8 lowercase hex characters"

  if grep -E -q 'ssu2_outbound_dial_established|session_confirmed' "${file}"; then
    fail "SessionConfirmed alone is not a store attempt"
  fi
  if grep -F -q 'lookup_reply=DatabaseStore' "${file}" \
    && ! require_line "${file}" "store_attempted=1"; then
    fail "lookup reply without store_attempted is Plan 576, not Plan 577"
  fi
  if grep -F -q 'lookup_reply=DatabaseStore' "${file}" \
    && ! require_line "${file}" "peer_test_confirmed=1"; then
    fail "lookup reply without peer_test_confirmed is Plan 576, not Plan 577"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q 'peer_scope=loopback|peer_scope=private-lan' "${file}"; then
    fail "evidence scope is not public"
  fi
  if grep -E -q 'published_lan_host=1|host=192\.168\.182\.143' "${file}"; then
    fail "evidence marks a forbidden LAN host"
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

  pass_fixture() {
    cat <<'EOF'
peer_scope=public
peer_test_confirmed=1
published_host_is_external=1
published_lan_host=0
store_attempted=1
floodfill_prefix=0123abcd
EOF
  }

  pass_fixture >"${dir}/pass.txt"
  check_file "${dir}/pass.txt"

  pass_fixture >"${dir}/loopback.txt"
  printf '%s\n' 'peer_scope=loopback' >>"${dir}/loopback.txt"
  must_reject "${dir}/loopback.txt" "loopback scope must be rejected"

  pass_fixture >"${dir}/private-lan.txt"
  printf '%s\n' 'peer_scope=private-lan' >>"${dir}/private-lan.txt"
  must_reject "${dir}/private-lan.txt" "private-lan scope must be rejected"

  pass_fixture >"${dir}/lan-flag.txt"
  awk '$0 == "published_lan_host=0" { print "published_lan_host=1"; next } { print }' \
    "${dir}/lan-flag.txt" >"${dir}/lan-flag-bad.txt"
  must_reject "${dir}/lan-flag-bad.txt" "published_lan_host=1 must be rejected"

  pass_fixture >"${dir}/lan-host.txt"
  printf '%s\n' 'ssu2_host=192.168.182.143' >>"${dir}/lan-host.txt"
  must_reject "${dir}/lan-host.txt" "LAN SSU2 host must be rejected"

  pass_fixture >"${dir}/session-only.txt"
  printf '%s\n' 'ssu2_outbound_dial_established=1' 'store_attempted=0' \
    >"${dir}/session-only-bad.txt"
  cat <<'EOF' >>"${dir}/session-only-bad.txt"
peer_scope=public
peer_test_confirmed=0
published_host_is_external=0
published_lan_host=0
session_confirmed=1
floodfill_prefix=0123abcd
EOF
  must_reject "${dir}/session-only-bad.txt" \
    "SessionConfirmed without store must be rejected"

  cat <<'EOF' >"${dir}/plan576.txt"
peer_scope=public
published_host_is_external=1
published_lan_host=0
lookup_reply=DatabaseStore
lookup_acked=0
floodfill_prefix=7b5e95d6
EOF
  must_reject "${dir}/plan576.txt" "Plan 576 lookup-reply fixture must be rejected"

  pass_fixture >"${dir}/leaks.txt"
  printf '%s\n' \
    'source=https://example.invalid/evidence' \
    'full_hash=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' \
    >>"${dir}/leaks.txt"
  must_reject "${dir}/leaks.txt" "URL and 64-hex hash must be rejected"

  echo "public-join-publish evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-publish evidence: ok"
else
  echo "usage: bash scripts/check-public-join-publish-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi