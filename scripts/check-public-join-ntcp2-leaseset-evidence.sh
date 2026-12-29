#!/usr/bin/env bash
# Evidence checker for one sanitized NTCP2 leaseset public-join file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-ntcp2-leaseset-evidence.sh --self-test
#   bash scripts/check-public-join-ntcp2-leaseset-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-ntcp2-leaseset evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-ntcp2-leaseset evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

check_file() {
  local file="$1"
  local store fetch
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=ntcp2-leaseset" || fail "tier is not ntcp2-leaseset"
  require_line "${file}" "first_hop_transport=ntcp2" || fail "store first hop must be NTCP2"
  require_line "${file}" "leaseset_store=1" || fail "leaseset store must be recorded"
  require_line "${file}" "leaseset_fetch=1" || fail "leaseset fetch must be recorded"
  require_line "${file}" "sam_listener=0" || fail "SAM must not be listening publicly"
  require_line "${file}" "i2cp_listener=0" || fail "I2CP must not be listening publicly"
  require_line "${file}" "floodfill_enabled=0" || fail "local floodfill must stay off"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "second_router=0" || fail "a second local router must not be started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"

  grep -E -q -x 'store_floodfill_prefix=[0-9a-f]{8}' "${file}" \
    || fail "store floodfill prefix must be 8 lowercase hex characters"
  grep -E -q -x 'fetch_floodfill_prefix=[0-9a-f]{8}' "${file}" \
    || fail "fetch floodfill prefix must be 8 lowercase hex characters"
  grep -E -q -x 'leaseset_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "leaseset hash prefix must be 8 lowercase hex characters"

  store="$(grep -E -x 'store_floodfill_prefix=[0-9a-f]{8}' "${file}" | head -n1 | cut -d= -f2)"
  fetch="$(grep -E -x 'fetch_floodfill_prefix=[0-9a-f]{8}' "${file}" | head -n1 | cut -d= -f2)"
  [[ -n "${store}" && -n "${fetch}" && "${store}" != "${fetch}" ]] \
    || fail "store and fetch floodfill prefixes must differ"

  if grep -F -q -x 'first_hop_transport=ssu2' "${file}"; then
    fail "SSU2 store transport must be rejected"
  fi
  if grep -F -q -x 'direct_store=1' "${file}"; then
    fail "direct store bypass must be rejected"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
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

  cat <<'EOF' >"${dir}/pass.txt"
tier=ntcp2-leaseset
first_hop_transport=ntcp2
leaseset_store=1
leaseset_fetch=1
store_floodfill_prefix=11111111
fetch_floodfill_prefix=22222222
leaseset_hash_prefix=33333333
sam_listener=0
i2cp_listener=0
floodfill_enabled=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
EOF
  check_file "${dir}/pass.txt"

  awk '$0 == "fetch_floodfill_prefix=22222222" { print "fetch_floodfill_prefix=11111111"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/same-ff-bad.txt"
  must_reject "${dir}/same-ff-bad.txt" "equal floodfill prefixes must be rejected"

  awk '$0 == "shutdown=1" { print "shutdown=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/no-shutdown-bad.txt"
  must_reject "${dir}/no-shutdown-bad.txt" "missing shutdown must be rejected"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

[[ $# -eq 1 ]] || fail "usage: $0 --self-test | $0 <evidence-file>"
check_file "$1"