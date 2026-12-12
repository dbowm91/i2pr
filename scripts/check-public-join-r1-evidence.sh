#!/usr/bin/env bash
# Evidence checker for one sanitized public-join R1 file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-r1-evidence.sh --self-test
#   bash scripts/check-public-join-r1-evidence.sh <evidence-file>
set -euo pipefail

fail() {
  echo "public-join-r1 evidence: $*" >&2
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
  require_line "${file}" "tier=R1" || fail "tier is not R1"
  require_line "${file}" "ignore_gate=1" || fail "evidence was not produced under the ignore gate"
  require_line "${file}" "session_established=1" || fail "session count is missing"
  require_line "${file}" "lookup_correlated=1" || fail "correlated lookup count is missing"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  grep -E -q -x 'reseed_source_count=([2-9]|[1-9][0-9]+)' "${file}" \
    || fail "reseed source count must be at least two"
  grep -E -q -x 'lookup_reply=(DatabaseStore|DatabaseSearchReply)' "${file}" \
    || fail "lookup reply is not a DatabaseStore or DatabaseSearchReply"
  grep -E -q -x 'peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "peer hash prefix must be 8 lowercase hex characters"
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
  cat >"${dir}/good.txt" <<'EOF'
tier=R1
ignore_gate=1
session_established=1
lookup_correlated=1
lookup_reply=DatabaseStore
peer_hash_prefix=0123abcd
reseed_source_count=2
local_caps_f=0
EOF
  check_file "${dir}/good.txt"
  cat >"${dir}/no-session.txt" <<'EOF'
tier=R1
ignore_gate=1
session_established=0
lookup_correlated=1
lookup_reply=DatabaseStore
peer_hash_prefix=0123abcd
reseed_source_count=2
local_caps_f=0
EOF
  if (check_file "${dir}/no-session.txt") 2>"${dir}/err"; then
    echo "a file without a session must be rejected" >&2
    exit 1
  fi
  cat >"${dir}/no-lookup.txt" <<'EOF'
tier=R1
ignore_gate=1
session_established=1
lookup_correlated=0
lookup_reply=DatabaseStore
peer_hash_prefix=0123abcd
reseed_source_count=2
local_caps_f=0
EOF
  if (check_file "${dir}/no-lookup.txt") 2>"${dir}/err"; then
    echo "a file without a correlated lookup must be rejected" >&2
    exit 1
  fi
  printf '%s\n' 'tier=R1' 'ignore_gate=1' 'session_established=1' 'lookup_correlated=1' \
    'lookup_reply=DatabaseStore' 'peer_hash_prefix=0123abcd' 'reseed_source_count=2' \
    'local_caps_f=0' 'source=https://example.invalid/i2pseeds.su3?netid=2' \
    >"${dir}/url.txt"
  if (check_file "${dir}/url.txt") 2>"${dir}/err"; then
    echo "a file carrying a URL must be rejected" >&2
    exit 1
  fi
  cat >"${dir}/caps.txt" <<'EOF'
tier=R1
ignore_gate=1
session_established=1
lookup_correlated=1
lookup_reply=DatabaseSearchReply
peer_hash_prefix=0123abcd
reseed_source_count=2
local_caps_f=1
EOF
  if (check_file "${dir}/caps.txt") 2>"${dir}/err"; then
    echo "a file claiming caps=f must be rejected" >&2
    exit 1
  fi
  cat >"${dir}/ungated.txt" <<'EOF'
tier=R1
ignore_gate=0
session_established=1
lookup_correlated=1
lookup_reply=DatabaseStore
peer_hash_prefix=0123abcd
reseed_source_count=2
local_caps_f=0
EOF
  if (check_file "${dir}/ungated.txt") 2>"${dir}/err"; then
    echo "a file produced without the ignore gate must be rejected" >&2
    exit 1
  fi
  echo "public-join-r1 evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-r1 evidence: ok"
else
  echo "usage: bash scripts/check-public-join-r1-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi
