#!/usr/bin/env bash
# Evidence checker for one sanitized inbound NTCP2 transit file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test
#   bash scripts/check-public-join-transit-ntcp2-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-transit-ntcp2 evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-transit-ntcp2 evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

# Prints the value of an exact name=value line, or nothing.
field_value() {
  awk -v name="$2" '
    index($0, name "=") == 1 { print substr($0, length(name) + 2); exit }
  ' "$1"
}

# Matches BandwidthClass::from_configured_rates: integer KiB per second,
# integer share, first-match thresholds. Plan 592 forbids a new production
# field for the letter, so the evidence carries the two rates the run
# enforced and the checker recomputes the class instead of trusting a
# hand-written letter.
class_letter() {
  local shared=$(( $1 * $2 / 100 ))
  if [ "$shared" -le 11 ]; then echo K
  elif [ "$shared" -le 48 ]; then echo L
  elif [ "$shared" -le 64 ]; then echo M
  elif [ "$shared" -le 128 ]; then echo N
  elif [ "$shared" -le 256 ]; then echo O
  elif [ "$shared" -le 2000 ]; then echo P
  else echo X
  fi
}

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=ntcp2-transit" || fail "tier is not ntcp2-transit"
  require_line "${file}" "direction=inbound" || fail "direction must be inbound"
  require_line "${file}" "transport=ntcp2" || fail "transport must be ntcp2"
  require_line "${file}" "build_accepted=1" || fail "build was not accepted"
  require_line "${file}" "tunnel_data_forwarded=1" \
    || fail "accepted build forwarded no tunnel data"
  require_line "${file}" "integration_gate=1" \
    || fail "the run must have reached the integration gate"
  if grep -F -q -x 'window=plan-588-window' "${file}"; then
    fail "the Plan 588 window must not be counted as this run"
  fi
  require_line "${file}" "window=after-integration" \
    || fail "the window must start after integration"
  # The letter is derived from the enforced rates, so the install line
  # is what makes a class a claim about the record the run published.
  # A run whose publication tick never installed the classed record
  # stayed classless, whatever its rates implied.
  require_line "${file}" "public_ntcp2_class_install=1" \
    || fail "the classed NTCP2 install must be observed before shutdown"
  require_line "${file}" "peer_scope=public" || fail "peer scope is not public"
  require_line "${file}" "participation_default=0" \
    || fail "participation must stay default-off"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "second_router=0" \
    || fail "a second local router must not send the build"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"

  grep -E -q -x 'creator_prefix=[0-9a-f]{8}' "${file}" \
    || fail "creator prefix must be 8 lowercase hex characters"

  local bottleneck share letter
  bottleneck="$(field_value "${file}" bandwidth_bottleneck_kib)"
  share="$(field_value "${file}" bandwidth_share_percent)"
  letter="$(field_value "${file}" bandwidth_letter)"
  [[ "${bottleneck}" =~ ^[0-9]+$ ]] \
    || fail "the limiting rate must be recorded in KiB"
  [[ "${share}" =~ ^[0-9]+$ ]] || fail "the share must be recorded"
  [ "${share}" -ge 1 ] && [ "${share}" -le 100 ] \
    || fail "the share must be 1 through 100"
  grep -E -q -x 'bandwidth_letter=[KLMNOPX]' "${file}" \
    || fail "the bandwidth letter must be one of KLMNOPX"
  [ "$(class_letter "${bottleneck}" "${share}")" = "${letter}" ] \
    || fail "the bandwidth letter must match the recorded rates"

  if grep -F -q -x 'direction=outbound' "${file}"; then
    fail "a build this router created must not be counted"
  fi
  if grep -F -q -x 'transport=ssu2' "${file}"; then
    fail "an SSU2 build must not be counted"
  fi
  if grep -F -q -x 'build_accepted=0' "${file}"; then
    fail "a refused build must not be counted"
  fi
  if grep -F -q -x 'tunnel_data_forwarded=0' "${file}"; then
    fail "an accept without forwarded tunnel data must not be counted"
  fi
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q 'peer_scope=loopback|peer_scope=private-lan|caps=f' "${file}"; then
    fail "evidence scope contradicts an inbound public pass"
  fi
  if grep -E -q 'published_lan_host=1|local_caps_f=1|second_router=1|participation_default=1' "${file}"; then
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
tier=ntcp2-transit
direction=inbound
transport=ntcp2
build_accepted=1
tunnel_data_forwarded=1
creator_prefix=258303d4
integration_gate=1
window=after-integration
bandwidth_letter=N
bandwidth_bottleneck_kib=128
bandwidth_share_percent=100
public_ntcp2_class_install=1
peer_scope=public
participation_default=0
local_caps_f=0
second_router=0
published_lan_host=0
shutdown=1
EOF
  }

  pass_fixture >"${dir}/pass.txt"
  check_file "${dir}/pass.txt"

  pass_fixture >"${dir}/outbound.txt"
  awk '$0 == "direction=inbound" { print "direction=outbound"; next } { print }' \
    "${dir}/outbound.txt" >"${dir}/outbound-bad.txt"
  must_reject "${dir}/outbound-bad.txt" "creator-side direction must be rejected"

  pass_fixture >"${dir}/ssu2.txt"
  awk '$0 == "transport=ntcp2" { print "transport=ssu2"; next } { print }' \
    "${dir}/ssu2.txt" >"${dir}/ssu2-bad.txt"
  must_reject "${dir}/ssu2-bad.txt" "ssu2 transport must be rejected"

  pass_fixture >"${dir}/refused.txt"
  awk '$0 == "build_accepted=1" { print "build_accepted=0"; next } { print }' \
    "${dir}/refused.txt" >"${dir}/refused-bad.txt"
  must_reject "${dir}/refused-bad.txt" "build_accepted=0 must be rejected"

  pass_fixture >"${dir}/nodata.txt"
  awk '$0 == "tunnel_data_forwarded=1" { print "tunnel_data_forwarded=0"; next } { print }' \
    "${dir}/nodata.txt" >"${dir}/nodata-bad.txt"
  must_reject "${dir}/nodata-bad.txt" "tunnel_data_forwarded=0 must be rejected"

  pass_fixture >"${dir}/caps-f-bad.txt"
  printf '%s\n' 'caps=f' >>"${dir}/caps-f-bad.txt"
  must_reject "${dir}/caps-f-bad.txt" "caps=f must be rejected"

  pass_fixture >"${dir}/lan-host-bad.txt"
  printf '%s\n' 'host=192.168.182.8' >>"${dir}/lan-host-bad.txt"
  must_reject "${dir}/lan-host-bad.txt" "LAN host tokens must be rejected"

  pass_fixture >"${dir}/loopback.txt"
  awk '$0 == "peer_scope=public" { print "peer_scope=loopback"; next } { print }' \
    "${dir}/loopback.txt" >"${dir}/loopback-bad.txt"
  must_reject "${dir}/loopback-bad.txt" "loopback scope must be rejected"

  pass_fixture >"${dir}/gate.txt"
  awk '$0 == "integration_gate=1" { print "integration_gate=0"; next } { print }' \
    "${dir}/gate.txt" >"${dir}/gate-bad.txt"
  must_reject "${dir}/gate-bad.txt" \
    "a window that never reached the gate must be rejected"

  pass_fixture >"${dir}/letterless.txt"
  grep -v '^bandwidth_letter=' "${dir}/letterless.txt" \
    >"${dir}/letterless-bad.txt"
  must_reject "${dir}/letterless-bad.txt" \
    "a record without a bandwidth letter must be rejected"

  pass_fixture >"${dir}/letter-f.txt"
  awk '$0 ~ /^bandwidth_letter=/ { print "bandwidth_letter=f"; next } { print }' \
    "${dir}/letter-f.txt" >"${dir}/letter-f-bad.txt"
  must_reject "${dir}/letter-f-bad.txt" \
    "a record without a class must be rejected"

  pass_fixture >"${dir}/letter-mismatch.txt"
  awk '$0 ~ /^bandwidth_bottleneck_kib=/ { print "bandwidth_bottleneck_kib=1024"; next }
    { print }' "${dir}/letter-mismatch.txt" \
    >"${dir}/letter-mismatch-bad.txt"
  must_reject "${dir}/letter-mismatch-bad.txt" \
    "a letter that contradicts the rates must be rejected"

  pass_fixture >"${dir}/classless.txt"
  awk '$0 == "public_ntcp2_class_install=1" {
      print "public_ntcp2_class_install=0"; next
    } { print }' "${dir}/classless.txt" >"${dir}/classless-bad.txt"
  must_reject "${dir}/classless-bad.txt" \
    "a letter without an observed classed install must be rejected"

  pass_fixture >"${dir}/window-588-fixture.txt"
  pass_fixture >"${dir}/window-588.txt"
  awk '$0 ~ /^window=/ { print "window=plan-588-window"; next } { print }' \
    "${dir}/window-588.txt" >"${dir}/window-588-bad.txt"
  must_reject "${dir}/window-588-bad.txt" \
    "the Plan 588 window must be rejected"

  # A Plan 588-shaped file predates the gate and the letter, so it cannot
  # be evidence for this window even when every older field is present.
  grep -v -e '^integration_gate=' -e '^window=' -e '^bandwidth_' \
    "${dir}/window-588-fixture.txt" >"${dir}/older-shape-bad.txt"
  must_reject "${dir}/older-shape-bad.txt" \
    "a Plan 588-shaped file must be rejected"

  echo "public-join-transit-ntcp2 evidence: self-test ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
elif [[ $# -eq 1 ]]; then
  check_file "$1"
  echo "public-join-transit-ntcp2 evidence: ok"
else
  echo "usage: bash scripts/check-public-join-transit-ntcp2-evidence.sh --self-test|<evidence-file>" >&2
  exit 2
fi
