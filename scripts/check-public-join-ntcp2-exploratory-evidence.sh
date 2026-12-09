#!/usr/bin/env bash
# Evidence checker for one sanitized NTCP2 exploratory tunnel file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-ntcp2-exploratory-evidence.sh --self-test
#   bash scripts/check-public-join-ntcp2-exploratory-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-ntcp2-exploratory evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-ntcp2-exploratory evidence: $*" >&2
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
  require_line "${file}" "tier=ntcp2-exploratory" || fail "tier is not ntcp2-exploratory"
  require_line "${file}" "transport=ntcp2" || fail "first hop must be NTCP2"
  require_line "${file}" "tunnel_installed=1" || fail "tunnel must be installed"
  require_line "${file}" "peer_scope=public" || fail "peer scope is not public"
  require_line "${file}" "exploration_default=0" || fail "exploration must stay default-off in compiled builds"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "second_router=0" || fail "a second local router must not be started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"

  grep -E -q -x 'peer_hash_prefix=[0-9a-f]{8}' "${file}" \
    || fail "peer hash prefix must be 8 lowercase hex characters"
  grep -E -q -x 'message_id=[1-9][0-9]*' "${file}" \
    || fail "message id must be a non-zero decimal"

  if grep -F -q -x 'transport=ssu2' "${file}"; then
    fail "SSU2 first hop must be rejected"
  fi
  if grep -F -q -x 'tunnel_installed=0' "${file}"; then
    fail "refused build must not pass"
  fi
  if grep -F -q -x 'build_rejected=1' "${file}" && require_line "${file}" "tunnel_installed=1"; then
    fail "build rejection cannot count as install"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q '192\.168\.|10\.|127\.' "${file}"; then
    fail "evidence carries a non-routable host token"
  fi
  if grep -E -q 'published_lan_host=1|local_caps_f=1|second_router=1|caps=f' "${file}"; then
    fail "evidence contradicts a pass"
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
tier=ntcp2-exploratory
transport=ntcp2
tunnel_installed=1
peer_hash_prefix=0123abcd
peer_scope=public
message_id=4195516143
exploration_default=0
published_lan_host=0
local_caps_f=0
second_router=0
shutdown=1
EOF
  check_file "${dir}/pass.txt"

  awk '$0 == "transport=ntcp2" { print "transport=ssu2"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/ssu2-bad.txt"
  must_reject "${dir}/ssu2-bad.txt" "SSU2 transport must be rejected"

  awk '$0 == "tunnel_installed=1" { print "tunnel_installed=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/no-install-bad.txt"
  must_reject "${dir}/no-install-bad.txt" "missing install must be rejected"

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