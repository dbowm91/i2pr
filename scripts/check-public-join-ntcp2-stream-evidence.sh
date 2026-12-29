#!/usr/bin/env bash
# Evidence checker for one sanitized NTCP2 streaming probe file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-ntcp2-stream-evidence.sh --self-test
#   bash scripts/check-public-join-ntcp2-stream-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-ntcp2-stream evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-ntcp2-stream evidence: $*" >&2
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
  require_line "${file}" "tier=ntcp2-stream" || fail "tier is not ntcp2-stream"
  require_line "${file}" "first_hop_transport=ntcp2" || fail "first hop must be NTCP2"
  require_line "${file}" "stream_lookup=1" || fail "stream lookup must succeed"
  require_line "${file}" "stream_syn=1" || fail "SYN must be sent"
  require_line "${file}" "stream_syn_ack=1" || fail "SYN-ACK must be received"
  require_line "${file}" "stream_data_acked=1" || fail "one data packet must be ACKed"
  require_line "${file}" "local_destination=0" || fail "remote destination must not be local"
  require_line "${file}" "hardcoded_destination=0" || fail "destination must come from config"
  require_line "${file}" "sam_listener=0" || fail "SAM must not be listening publicly"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "second_router=0" || fail "a second local router must not be started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"

  grep -E -q -x 'remote_destination_prefix=[0-9a-f]{8}' "${file}" \
    || fail "remote destination prefix must be 8 lowercase hex characters"

  if require_line "${file}" "stream_lookup=1" \
    && ! require_line "${file}" "stream_syn=1"; then
    fail "lookup alone is not a stream pass"
  fi
  if require_line "${file}" "stream_data_acked=1" \
    && ! require_line "${file}" "stream_syn_ack=1"; then
    fail "data ack without syn-ack must be rejected"
  fi
  if require_line "${file}" "stream_syn_ack=1" \
    && ! require_line "${file}" "stream_syn=1"; then
    fail "syn-ack without syn must be rejected"
  fi
  if grep -F -q -x 'first_hop_transport=ssu2' "${file}"; then
    fail "SSU2 first hop must be rejected"
  fi
  if grep -F -q -x 'local_destination=1' "${file}"; then
    fail "local destination stream must be rejected"
  fi
  if grep -F -q -x 'hardcoded_destination=1' "${file}"; then
    fail "hardcoded destination must be rejected"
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
tier=ntcp2-stream
first_hop_transport=ntcp2
stream_lookup=1
stream_syn=1
stream_syn_ack=1
stream_data_acked=1
remote_destination_prefix=44556677
local_destination=0
hardcoded_destination=0
sam_listener=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
EOF
  check_file "${dir}/pass.txt"

  cat <<'EOF' >"${dir}/lookup-only-bad.txt"
tier=ntcp2-stream
first_hop_transport=ntcp2
stream_lookup=1
stream_syn=0
local_destination=0
hardcoded_destination=0
sam_listener=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
remote_destination_prefix=44556677
EOF
  must_reject "${dir}/lookup-only-bad.txt" "lookup-only must be rejected"

  cat <<'EOF' >"${dir}/data-without-syn-ack-bad.txt"
tier=ntcp2-stream
first_hop_transport=ntcp2
stream_lookup=1
stream_syn=1
stream_syn_ack=0
stream_data_acked=1
local_destination=0
hardcoded_destination=0
sam_listener=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
remote_destination_prefix=44556677
EOF
  must_reject "${dir}/data-without-syn-ack-bad.txt" "data ack without syn-ack must be rejected"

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