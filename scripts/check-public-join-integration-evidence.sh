#!/usr/bin/env bash
# Evidence checker for one sanitized NTCP2 integration file, or its rejections
# under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-integration-evidence.sh --self-test
#   bash scripts/check-public-join-integration-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-integration evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-integration evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

count_matching_lines() {
  local file="$1"
  local pattern="$2"
  grep -E -c -x "${pattern}" "${file}" || true
}

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=ntcp2-integration" || fail "tier is not ntcp2-integration"
  require_line "${file}" "baseline_excluded=1" || fail "baseline must be excluded from growth"
  require_line "${file}" "cache_reloaded=1" || fail "cache must be reloaded on the second start"
  require_line "${file}" "exploratory_tunnel=1" || fail "exploratory tunnel must be installed"
  require_line "${file}" "exploration_default=0" || fail "exploration must stay default-off in compiled builds"
  require_line "${file}" "floodfill_enabled=0" || fail "floodfill participation must stay off"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "second_router=0" || fail "a second local router must not be started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"

  require_line "${file}" "starts=2" || fail "integration requires two process starts"

  local prefix_count
  prefix_count="$(count_matching_lines "${file}" 'router_prefix=[0-9a-f]{8}')"
  [[ "${prefix_count}" -eq 1 ]] \
    || fail "evidence must carry exactly one router_prefix line"

  local new_floodfills
  new_floodfills="$(grep -E -x 'new_floodfills=[0-9]+' "${file}" | head -n1 | cut -d= -f2)"
  [[ -n "${new_floodfills}" ]] || fail "new_floodfills must be present"
  [[ "${new_floodfills}" -ge 3 ]] || fail "new_floodfills must be at least 3"

  local floodfill_lines
  floodfill_lines="$(count_matching_lines "${file}" 'floodfill_prefix=[0-9a-f]{8}')"
  [[ "${floodfill_lines}" -ge 3 ]] || fail "at least three floodfill_prefix lines required"

  local distinct_floodfills
  distinct_floodfills="$(
    grep -E -x 'floodfill_prefix=[0-9a-f]{8}' "${file}" | sort -u | wc -l | tr -d ' '
  )"
  [[ "${distinct_floodfills}" -ge 3 ]] || fail "floodfill prefixes must be distinct"

  if grep -F -q -x 'starts=1' "${file}"; then
    fail "a single start must be rejected"
  fi
  if grep -F -q -x 'baseline_excluded=0' "${file}"; then
    fail "baseline must not be counted as growth"
  fi
  if grep -F -q -x 'new_floodfills=0' "${file}"; then
    fail "zero growth must be rejected"
  fi
  if grep -F -q -x 'exploration_default=1' "${file}"; then
    fail "exploration default-on must be rejected"
  fi
  if grep -F -q -x 'floodfill_enabled=1' "${file}"; then
    fail "floodfill enabled must be rejected"
  fi
  if grep -F -q -x 'local_caps_f=1' "${file}"; then
    fail "local caps=f must be rejected"
  fi
  if grep -F -q -x 'published_lan_host=1' "${file}"; then
    fail "published LAN host must be rejected"
  fi
  if grep -F -q -x 'second_router=1' "${file}"; then
    fail "second router must be rejected"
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
tier=ntcp2-integration
starts=2
router_prefix=0123abcd
cache_reloaded=1
new_floodfills=3
exploratory_tunnel=1
exploration_default=0
floodfill_enabled=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
baseline_excluded=1
floodfill_prefix=11111111
floodfill_prefix=22222222
floodfill_prefix=33333333
EOF
  check_file "${dir}/pass.txt"

  awk '$0 == "starts=2" { print "starts=1"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/single-start-bad.txt"
  must_reject "${dir}/single-start-bad.txt" "single start must be rejected"

  awk '$0 == "router_prefix=0123abcd" { print "router_prefix=abcd0123"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/two-prefix-bad.txt"
  echo "router_prefix=0123abcd" >>"${dir}/two-prefix-bad.txt"
  must_reject "${dir}/two-prefix-bad.txt" "two router prefixes must be rejected"

  awk '$0 == "new_floodfills=3" { print "new_floodfills=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/zero-growth-bad.txt"
  must_reject "${dir}/zero-growth-bad.txt" "zero growth must be rejected"

  awk '$0 == "baseline_excluded=1" { print "baseline_excluded=0"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/baseline-bad.txt"
  must_reject "${dir}/baseline-bad.txt" "baseline included must be rejected"

  awk '$0 == "published_lan_host=0" { print "published_lan_host=1"; next } { print }' \
    "${dir}/pass.txt" >"${dir}/lan-bad.txt"
  must_reject "${dir}/lan-bad.txt" "published LAN must be rejected"

  echo "tier=ntcp2-integration
starts=2
router_prefix=0123abcd
cache_reloaded=1
new_floodfills=3
exploratory_tunnel=1
exploration_default=0
floodfill_enabled=0
local_caps_f=0
published_lan_host=0
second_router=0
shutdown=1
baseline_excluded=1
floodfill_prefix=11111111
published_host=192.168.1.1
floodfill_prefix=22222222
floodfill_prefix=33333333" >"${dir}/lan-token-bad.txt"
  must_reject "${dir}/lan-token-bad.txt" "LAN token must be rejected"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

[[ $# -eq 1 ]] || fail "usage: $0 --self-test | $0 <evidence-file>"
check_file "$1"