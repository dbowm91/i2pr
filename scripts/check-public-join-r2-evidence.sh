#!/usr/bin/env bash
# Evidence checker for one sanitized public-join R2-public file, or its
# rejections under --self-test. An R2-LAN file is not R2-public.
#
#   bash scripts/check-public-join-r2-evidence.sh --self-test
#   bash scripts/check-public-join-r2-evidence.sh <evidence-file>
set -euo pipefail

fail() {
  echo "public-join-r2 evidence: $*" >&2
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
  require_line "${file}" "tier=R2-public" || fail "tier is not R2-public"
  require_line "${file}" "ignore_gate=1" || fail "evidence was not produced under the ignore gate"
  require_line "${file}" "delivery_status_correlated=1" || fail "correlated DeliveryStatus is missing"
  require_line "${file}" "address_class=globally-routable" || fail "published address is not globally routable"
  require_line "${file}" "reachable_after_ttl=1" || fail "Reachable did not hold across one observation TTL"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry f"
  require_line "${file}" "local_caps_R=0" || fail "local record must not carry R"
  require_line "${file}" "local_caps_C=0" || fail "local record must not carry C"
  grep -E -q -x 'address_sha256=[0-9a-f]{64}' "${file}" \
    || fail "address must be stored as a sha256, not a literal"
  if grep -E -q 'tier=R2-lan|address_class=(rfc1918|loopback)|[0-9]{1,3}(\.[0-9]{1,3}){3}' "${file}"; then
    fail "evidence is R2-LAN or contains an address literal"
  fi
  if grep -E -q 'local_caps_f=1|local_caps_R=1|local_caps_C=1|caps=f' "${file}"; then
    fail "a capability letter is present"
  fi
}

self_test() {
  local dir
  dir="$(mktemp -d)"
  trap 'rm -rf "${dir}"' RETURN
  cat >"${dir}/good.txt" <<'EOF'
tier=R2-public
ignore_gate=1
delivery_status_correlated=1
address_class=globally-routable
address_sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
reachable_after_ttl=1
local_caps_f=0
local_caps_R=0
local_caps_C=0
EOF
  check_file "${dir}/good.txt"
  cat >"${dir}/lan.txt" <<'EOF'
tier=R2-lan
ignore_gate=1
delivery_status_correlated=1
address_class=rfc1918
address_sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
reachable_after_ttl=1
local_caps_f=0
local_caps_R=0
local_caps_C=0
EOF
  if (check_file "${dir}/lan.txt") 2>"${dir}/err"; then
    echo "an R2-LAN file must not pass as R2-public" >&2
    exit 1
  fi
  cat >"${dir}/literal.txt" <<'EOF'
tier=R2-public
ignore_gate=1
delivery_status_correlated=1
address_class=globally-routable
address_sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
reachable_after_ttl=1
local_caps_f=0
local_caps_R=0
local_caps_C=0
published_host=203.0.113.10
EOF
  if (check_file "${dir}/literal.txt") 2>"${dir}/err"; then
    echo "an address literal must be rejected" >&2
    exit 1
  fi
  cat >"${dir}/letter.txt" <<'EOF'
tier=R2-public
ignore_gate=1
delivery_status_correlated=1
address_class=globally-routable
address_sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
reachable_after_ttl=1
local_caps_f=0
local_caps_R=1
local_caps_C=0
EOF
  if (check_file "${dir}/letter.txt") 2>"${dir}/err"; then
    echo "a reachability letter must be rejected" >&2
    exit 1
  fi
  cat >"${dir}/uncorrelated.txt" <<'EOF'
tier=R2-public
ignore_gate=1
delivery_status_correlated=0
address_class=globally-routable
address_sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
reachable_after_ttl=1
local_caps_f=0
local_caps_R=0
local_caps_C=0
EOF
  if (check_file "${dir}/uncorrelated.txt") 2>"${dir}/err"; then
    echo "an uncorrelated status must be rejected" >&2
    exit 1
  fi
  echo "public-join-r2 evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-r2 evidence: ok"
else
  echo "usage: bash scripts/check-public-join-r2-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi
