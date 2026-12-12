#!/usr/bin/env bash
# Evidence checker for one sanitized indexer-page file, or its rejections
# under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-indexer-page-evidence.sh --self-test
#   bash scripts/check-public-join-indexer-page-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-indexer-page evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-indexer-page evidence: $*" >&2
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
  require_line "${file}" "tier=ntcp2-indexer" || fail "tier is not ntcp2-indexer"
  require_line "${file}" "integration_gate=1" || fail "the integration gate must hold"
  require_line "${file}" "page_retrieved=1" || fail "a page must be retrieved"
  require_line "${file}" "http_status=200" || fail "the page status must be 200"
  require_line "${file}" "first_hop_transport=ntcp2" || fail "first hop must be NTCP2"
  require_line "${file}" "sam_listener=0" || fail "SAM must not be listening publicly"
  require_line "${file}" "i2cp_listener=0" || fail "I2CP must not be listening publicly"
  require_line "${file}" "floodfill_enabled=0" || fail "local floodfill must stay off"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "second_router=0" || fail "a second local router must not be started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"

  grep -E -q -x 'indexer=(notbob|i2p-projekt)' "${file}" \
    || fail "indexer must be notbob or i2p-projekt"
  grep -E -q -x 'entries=[1-9][0-9]*' "${file}" \
    || fail "the page must contain at least one hosts entry"
  grep -E -q -x 'body_bytes=[1-9][0-9]*' "${file}" \
    || fail "the page body must be non-empty"
  grep -E -q -x 'destination_prefix=[0-9a-f]{8}' "${file}" \
    || fail "destination prefix must be 8 lowercase hex characters"

  if grep -F -q -x 'first_hop_transport=ssu2' "${file}"; then
    fail "SSU2 first hop must be rejected"
  fi
  if grep -F -q -x 'page_retrieved=0' "${file}"; then
    fail "a missed page must be rejected"
  fi
  if grep -F -q 'caps=f' "${file}"; then
    fail "caps=f must be rejected"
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
tier=ntcp2-indexer
integration_gate=1
indexer=notbob
page_retrieved=1
http_status=200
body_bytes=4096
entries=12
destination_prefix=abcdef01
first_hop_transport=ntcp2
sam_listener=0
i2cp_listener=0
floodfill_enabled=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
EOF
  check_file "${dir}/pass.txt"

  awk '$0 == "indexer=notbob" { print "indexer=i2p-projekt"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/projekt.txt"
  check_file "${dir}/projekt.txt"

  awk '$0 == "integration_gate=1" { print "integration_gate=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/no-gate.txt"
  must_reject "${dir}/no-gate.txt" "a closed integration gate must be rejected"

  awk '$0 == "entries=12" { print "entries=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/no-entries.txt"
  must_reject "${dir}/no-entries.txt" "zero entries must be rejected"

  awk '$0 == "first_hop_transport=ntcp2" { print "first_hop_transport=ssu2"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/ssu2.txt"
  must_reject "${dir}/ssu2.txt" "an SSU2 hop must be rejected"

  awk '$0 == "shutdown=1" { print "shutdown=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/no-shutdown.txt"
  must_reject "${dir}/no-shutdown.txt" "missing shutdown must be rejected"

  printf '%s\n' 'http://notbob.i2p/hosts.txt' >>"${dir}/pass.txt"
  must_reject "${dir}/pass.txt" "a URL must be rejected"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

[[ $# -eq 1 ]] || fail "usage: $0 --self-test | $0 <evidence-file>"
check_file "$1"
