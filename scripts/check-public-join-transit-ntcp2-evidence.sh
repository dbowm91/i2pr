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

# Checks the letter against the recorded rates. Plan 592 section 4.2:
# the letter is derived, so it must match what the enforced rates
# imply rather than what the run would like it to be.
check_letter() {
  local file="$1"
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
}

# Plan 595 section 4.1: recomputes the six store-independent facts
# from the numbers the run recorded, so a hand-written file cannot
# claim a gate that its own counts contradict. A file that names this
# kind must carry every fact, because the kind is the claim.
check_store_gate() {
  local file="$1"
  require_line "${file}" "gate_facts=6" \
    || fail "a store-independent file must record six gate facts"
  require_line "${file}" "gate_identity=stable" \
    || fail "a store-independent file must record a loaded identity"
  # A case pattern rather than a pipe: grep -q closing the pipe would
  # make pipefail report awk's SIGPIPE as a rejection of a valid file.
  local field
  for field in gate_cache gate_tunnels gate_lookups gate_ntcp2_links \
    gate_table_first gate_table_max gate_seconds; do
    case "$(field_value "${file}" "${field}")" in
      ''|*[!0-9]*) fail "a store-independent file must record ${field} as a number" ;;
    esac
  done
  local cache tunnels lookups links first max seconds
  cache="$(field_value "${file}" gate_cache)"
  tunnels="$(field_value "${file}" gate_tunnels)"
  lookups="$(field_value "${file}" gate_lookups)"
  links="$(field_value "${file}" gate_ntcp2_links)"
  first="$(field_value "${file}" gate_table_first)"
  max="$(field_value "${file}" gate_table_max)"
  seconds="$(field_value "${file}" gate_seconds)"
  [ "${cache}" -ge 500 ] || fail "the gate cache must be at least 500"
  [ "${tunnels}" -ge 3 ] || fail "the gate needs three tunnel installs"
  [ "${lookups}" -ge 60 ] || fail "the gate needs sixty exploratory lookups"
  [ "${links}" -ge 5 ] \
    || fail "the gate needs five authenticated remote NTCP2 link promotions"
  [ "${first}" -ge 40 ] \
    || fail "the first post-baseline table length must be at least 40"
  [ "${max}" -ge "$(( first + 5 ))" ] \
    || fail "the table must grow five above its first post-baseline length"
  [ "${seconds}" -ge 0 ] && [ "${seconds}" -le 1800 ] \
    || fail "the gate must hold inside the thirty-minute budget"
}

check_transit_file() {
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
  # Plan 595 section 5.1: the file names its gate policy, and a file
  # that omits the name is Plan 592's growth gate, so every 592-shaped
  # file stays valid and still needs its letter.
  local kind
  kind="$(field_value "${file}" integration_gate_kind)"
  if [ -z "${kind}" ]; then
    kind=floodfill-growth
  fi
  case "${kind}" in
    floodfill-growth) ;;
    store-independent) check_store_gate "${file}" ;;
    *) fail "integration_gate_kind must be floodfill-growth or store-independent" ;;
  esac
  if [ "${kind}" = "floodfill-growth" ] \
    && grep -E -q '^gate_(facts|identity|cache|tunnels|lookups|ntcp2_links|table_first|table_max|seconds)=' "${file}"; then
    fail "a growth-gate file must not carry store-independent gate facts"
  fi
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

  # Plan 596 section 4.6: the observed branch and class letter make the
  # install a claim about the record the run published. A classed branch
  # must record its class letter and match the enforced rates; a classless
  # or absent install cannot be presented as classed, and only a classed
  # install may carry a class letter.
  local branch install_class class_install
  branch="$(field_value "${file}" public_ntcp2_install_branch)"
  install_class="$(field_value "${file}" public_ntcp2_install_class)"
  class_install="$(field_value "${file}" public_ntcp2_class_install)"
  case "${branch}" in
    classed|classless|absent) ;;
    *) fail "public_ntcp2_install_branch must be classed, classless, or absent" ;;
  esac
  case "${class_install}" in
    0|1) ;;
    *) fail "public_ntcp2_class_install must be 0 or 1" ;;
  esac
  if [ "${branch}" = "classed" ]; then
    grep -E -q -x 'public_ntcp2_install_class=[KLMNOPX]' "${file}" \
      || fail "a classed install must record its class letter"
    [ "${class_install}" = "1" ] \
      || fail "a classed branch must set public_ntcp2_class_install=1"
    local bottleneck share computed
    bottleneck="$(field_value "${file}" bandwidth_bottleneck_kib)"
    share="$(field_value "${file}" bandwidth_share_percent)"
    [[ "${bottleneck}" =~ ^[0-9]+$ ]] \
      || fail "a classed install must record the limiting rate in KiB"
    [[ "${share}" =~ ^[0-9]+$ ]] \
      || fail "a classed install must record the share"
    [ "${share}" -ge 1 ] && [ "${share}" -le 100 ] \
      || fail "the share must be 1 through 100"
    computed="$(class_letter "${bottleneck}" "${share}")"
    [ "${install_class}" = "${computed}" ] \
      || fail "the observed class letter must match the recorded rates"
    if [ -n "$(field_value "${file}" bandwidth_letter)" ]; then
      [ "${install_class}" = "$(field_value "${file}" bandwidth_letter)" ] \
        || fail "the bandwidth letter must match the observed class letter"
    fi
  else
    if grep -E -q '^public_ntcp2_install_class=' "${file}"; then
      fail "only a classed install may record a class letter"
    fi
    [ "${class_install}" = "0" ] \
      || fail "a classless install cannot be presented as classed"
  fi

  # The letter is derived from the enforced rates, so the install line
  # is what makes a class a claim about the record the run published.
  # A run whose publication tick never installed the classed record
  # stayed classless, whatever its rates implied. Plan 595 requires no
  # letter at all, and keeps that rule for any letter it does carry.
  if [ "${kind}" = "floodfill-growth" ]; then
    require_line "${file}" "public_ntcp2_class_install=1" \
      || fail "the classed NTCP2 install must be observed before shutdown"
    check_letter "${file}"
  elif [ -n "$(field_value "${file}" bandwidth_letter)" ]; then
    require_line "${file}" "public_ntcp2_class_install=1" \
      || fail "a letter without an observed classed install must be rejected"
    check_letter "${file}"
  fi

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

# Plan 618: a gate-only public window (no transit build claimed) carries
# the six-fact store-independent gate and the fresh stock-confirmed peer
# test plus reachable classed install. It never replaces the transit
# window's separate build/forward evidence.
check_integration_gate_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "integration_gate=1" \
    || fail "the run must have reached the integration gate"
  require_line "${file}" "integration_gate_kind=store-independent" \
    || fail "a gate-only integration file must use the store-independent gate"
  check_store_gate "${file}"
  require_line "${file}" "peer_scope=public" \
    || fail "peer scope is not public"
  require_line "${file}" "peer_test_outcome=direct_reachability_confirmed" \
    || fail "the stock-confirmed peer test outcome is required"
  if grep -E -q '^peer_test_outcome=' "${file}" \
    && grep -E '^peer_test_outcome=' "${file}" | grep -v -F -x -q 'peer_test_outcome=direct_reachability_confirmed'; then
    fail "a contradictory peer-test outcome must be rejected"
  fi
  require_line "${file}" "confirmed_external_installed=1" \
    || fail "the confirmed external endpoint install is required"
  if grep -E -q '^confirmed_external_installed=' "${file}" \
    && grep -E '^confirmed_external_installed=' "${file}" | grep -v -F -x -q 'confirmed_external_installed=1'; then
    fail "a contradictory confirmed-external flag must be rejected"
  fi
  require_line "${file}" "public_ntcp2_install_branch=classed" \
    || fail "a gate-only pass requires a classed NTCP2 install"
  grep -E -q -x 'public_ntcp2_install_class=[KLMNOPX]' "${file}" \
    || fail "a classed install must record its class letter"
  require_line "${file}" "public_ntcp2_class_install=1" \
    || fail "the classed install must set the class-install bit"
  require_line "${file}" "public_ntcp2_reachable=1" \
    || fail "the classed install must carry reachable=true (the R transition)"
  if grep -E -q '^public_ntcp2_reachable=' "${file}" \
    && grep -E '^public_ntcp2_reachable=' "${file}" | grep -v -F -x -q 'public_ntcp2_reachable=1'; then
    fail "a reachable=false install must be rejected"
  fi
  check_letter "${file}"
  local install_class bottleneck share computed
  install_class="$(field_value "${file}" public_ntcp2_install_class)"
  bottleneck="$(field_value "${file}" bandwidth_bottleneck_kib)"
  share="$(field_value "${file}" bandwidth_share_percent)"
  computed="$(class_letter "${bottleneck}" "${share}")"
  [ "${install_class}" = "${computed}" ] \
    || fail "the installed class letter must match the recorded rates"
  grep -E -q -x 'router_prefix=[0-9a-f]{8}' "${file}" \
    || fail "router prefix must be 8 lowercase hex characters"
  require_line "${file}" "participation_default=0" \
    || fail "participation must stay default-off"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "second_router=0" \
    || fail "a second local router must not run"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q 'peer_scope=loopback|peer_scope=private-lan|caps=f' "${file}"; then
    fail "evidence scope contradicts a public integration pass"
  fi
  if grep -E -q 'published_lan_host=1|local_caps_f=1|second_router=1|participation_default=1' "${file}"; then
    fail "evidence contradicts a pass"
  fi
  if grep -E -q '192\.168\.|10\.|127\.' "${file}"; then
    fail "evidence carries a non-routable host token"
  fi
}

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  local tier
  tier="$(field_value "${file}" tier)"
  case "${tier}" in
    ntcp2-transit) check_transit_file "${file}" ;;
    ntcp2-integration) check_integration_gate_file "${file}" ;;
    *) fail "tier must be ntcp2-transit or ntcp2-integration" ;;
  esac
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
public_ntcp2_install_branch=classed
public_ntcp2_install_class=N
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
    }
    $0 == "public_ntcp2_install_branch=classed" {
      print "public_ntcp2_install_branch=classless"; next
    }
    $0 ~ /^public_ntcp2_install_class=/ { next }
    { print }' "${dir}/classless.txt" >"${dir}/classless-bad.txt"
  must_reject "${dir}/classless-bad.txt" \
    "a letter without an observed classed install must be rejected"

  pass_fixture >"${dir}/classless-as-classed.txt"
  awk '$0 == "public_ntcp2_install_branch=classed" {
      print "public_ntcp2_install_branch=classless"; next
    } { print }' "${dir}/classless-as-classed.txt" >"${dir}/classless-as-classed-bad.txt"
  must_reject "${dir}/classless-as-classed-bad.txt" \
    "a classless install presented as classed must be rejected"

  pass_fixture >"${dir}/classed-no-letter.txt"
  grep -v '^public_ntcp2_install_class=' "${dir}/classed-no-letter.txt" \
    >"${dir}/classed-no-letter-bad.txt"
  must_reject "${dir}/classed-no-letter-bad.txt" \
    "a classed install without its class letter must be rejected"

  pass_fixture >"${dir}/observed-class-mismatch.txt"
  awk '$0 == "public_ntcp2_install_class=N" {
      print "public_ntcp2_install_class=K"; next
    } { print }' "${dir}/observed-class-mismatch.txt" \
    >"${dir}/observed-class-mismatch-bad.txt"
  must_reject "${dir}/observed-class-mismatch-bad.txt" \
    "an observed class that contradicts the rates must be rejected"

  pass_fixture >"${dir}/install-letter-without-class.txt"
  awk '$0 == "public_ntcp2_install_branch=classed" {
      print "public_ntcp2_install_branch=classless"; next
    } { print }' "${dir}/install-letter-without-class.txt" \
    >"${dir}/install-letter-without-class-bad.txt"
  must_reject "${dir}/install-letter-without-class-bad.txt" \
    "a class letter on a classless install must be rejected"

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

  store_fixture() {
    cat <<'EOF'
tier=ntcp2-transit
direction=inbound
transport=ntcp2
build_accepted=1
tunnel_data_forwarded=1
creator_prefix=258303d4
integration_gate=1
integration_gate_kind=store-independent
gate_facts=6
gate_identity=stable
gate_cache=1043
gate_tunnels=3
gate_lookups=60
gate_ntcp2_links=5
gate_table_first=41
gate_table_max=47
gate_seconds=1617
window=after-integration
bandwidth_bottleneck_kib=128
bandwidth_share_percent=100
public_ntcp2_install_branch=classless
public_ntcp2_class_install=0
peer_scope=public
participation_default=0
local_caps_f=0
second_router=0
published_lan_host=0
shutdown=1
EOF
  }

  store_fixture >"${dir}/store.txt"
  check_file "${dir}/store.txt"

  # A store window that installed the classed record may carry a
  # letter, and it still has to match the enforced rates.
  store_fixture >"${dir}/store-letter.txt"
  awk '$0 == "public_ntcp2_class_install=0" {
      print "public_ntcp2_class_install=1"; next
    }
    $0 == "public_ntcp2_install_branch=classless" {
      print "public_ntcp2_install_branch=classed"; next
    } { print }' "${dir}/store-letter.txt" >"${dir}/store-letter-1.txt"
  printf '%s\n' 'public_ntcp2_install_class=N' >>"${dir}/store-letter-1.txt"
  printf '%s\n' 'bandwidth_letter=N' >>"${dir}/store-letter-1.txt"
  check_file "${dir}/store-letter-1.txt"

  store_fixture >"${dir}/store-absent.txt"
  awk '$0 == "public_ntcp2_install_branch=classless" {
      print "public_ntcp2_install_branch=absent"; next
    } { print }' "${dir}/store-absent.txt" >"${dir}/store-absent-1.txt"
  check_file "${dir}/store-absent-1.txt"

  store_fixture >"${dir}/store-letter-bad.txt"
  printf '%s\n' 'bandwidth_letter=N' >>"${dir}/store-letter-bad.txt"
  must_reject "${dir}/store-letter-bad.txt" \
    "a store letter without the classed install must be rejected"

  store_fixture >"${dir}/store-facts-bad.txt"
  grep -v '^gate_facts=' "${dir}/store-facts-bad.txt" \
    >"${dir}/store-facts-missing.txt"
  must_reject "${dir}/store-facts-missing.txt" \
    "a store file without its fact count must be rejected"

  store_fixture >"${dir}/store-five.txt"
  awk '$0 == "gate_facts=6" { print "gate_facts=5"; next } { print }' \
    "${dir}/store-five.txt" >"${dir}/store-five-bad.txt"
  must_reject "${dir}/store-five-bad.txt" \
    "a fact count under six must be rejected"

  store_fixture >"${dir}/store-cache-bad.txt"
  awk '$0 ~ /^gate_cache=/ { print "gate_cache=499"; next } { print }' \
    "${dir}/store-cache-bad.txt" >"${dir}/store-cache-499.txt"
  must_reject "${dir}/store-cache-499.txt" \
    "a cache below the floor must be rejected"

  store_fixture >"${dir}/store-table-bad.txt"
  awk '$0 ~ /^gate_table_max=/ { print "gate_table_max=45"; next } { print }' \
    "${dir}/store-table-bad.txt" >"${dir}/store-table-flat.txt"
  must_reject "${dir}/store-table-flat.txt" \
    "a table that grew under five must be rejected"

  store_fixture >"${dir}/store-budget-bad.txt"
  awk '$0 ~ /^gate_seconds=/ { print "gate_seconds=1801"; next } { print }' \
    "${dir}/store-budget-bad.txt" >"${dir}/store-late.txt"
  must_reject "${dir}/store-late.txt" \
    "a gate outside the budget must be rejected"

  store_fixture >"${dir}/store-mint-bad.txt"
  awk '$0 == "gate_identity=stable" { print "gate_identity=minted"; next }' \
    "${dir}/store-mint-bad.txt" >"${dir}/store-minted.txt"
  must_reject "${dir}/store-minted.txt" \
    "a minted identity must be rejected"

  store_fixture >"${dir}/store-links4.txt"
  awk '$0 == "gate_ntcp2_links=5" { print "gate_ntcp2_links=4"; next } { print }' \
    "${dir}/store-links4.txt" >"${dir}/store-links4-bad.txt"
  must_reject "${dir}/store-links4-bad.txt" \
    "four authenticated NTCP2 links must be rejected"

  # Plan 595 section 10: a growth file that carries store gate facts
  # is not this plan's evidence, because its gate is the other one.
  pass_fixture >"${dir}/growth-facts.txt"
  printf '%s\n' 'gate_cache=1043' >>"${dir}/growth-facts.txt"
  must_reject "${dir}/growth-facts.txt" \
    "a growth file must not carry store gate facts"

  # Plan 618: the gate-only integration tier carries the six store facts
  # plus the stock-confirmed peer test and the reachable classed install.
  gate_fixture() {
    cat <<'EOF'
tier=ntcp2-integration
router_prefix=2ec1012d
peer_scope=public
integration_gate=1
integration_gate_kind=store-independent
gate_facts=6
gate_identity=stable
gate_cache=1043
gate_tunnels=3
gate_lookups=60
gate_ntcp2_links=5
gate_table_first=41
gate_table_max=47
gate_seconds=1617
peer_test_outcome=direct_reachability_confirmed
confirmed_external_installed=1
public_ntcp2_install_branch=classed
public_ntcp2_install_class=N
public_ntcp2_class_install=1
public_ntcp2_reachable=1
bandwidth_letter=N
bandwidth_bottleneck_kib=128
bandwidth_share_percent=100
participation_default=0
local_caps_f=0
second_router=0
published_lan_host=0
window_seconds=10800
shutdown=1
EOF
  }

  gate_fixture >"${dir}/integration.txt"
  check_file "${dir}/integration.txt"

  gate_fixture >"${dir}/integration-links4.txt"
  awk '$0 == "gate_ntcp2_links=5" { print "gate_ntcp2_links=4"; next } { print }' \
    "${dir}/integration-links4.txt" >"${dir}/integration-links4-bad.txt"
  must_reject "${dir}/integration-links4-bad.txt" \
    "a gate-only file with four links must be rejected"

  gate_fixture >"${dir}/integration-nolinks.txt"
  grep -v '^gate_ntcp2_links=' "${dir}/integration-nolinks.txt" \
    >"${dir}/integration-nolinks-bad.txt"
  must_reject "${dir}/integration-nolinks-bad.txt" \
    "a gate-only file without its link count must be rejected"

  gate_fixture >"${dir}/integration-outcome.txt"
  grep -v '^peer_test_outcome=' "${dir}/integration-outcome.txt" \
    >"${dir}/integration-outcome-bad.txt"
  must_reject "${dir}/integration-outcome-bad.txt" \
    "a gate-only file without the stock-confirmed outcome must be rejected"

  gate_fixture >"${dir}/integration-outcome-wrong.txt"
  awk '$0 == "peer_test_outcome=direct_reachability_confirmed" {
      print "peer_test_outcome=address_mismatch"; next
    } { print }' "${dir}/integration-outcome-wrong.txt" \
    >"${dir}/integration-outcome-wrong-bad.txt"
  must_reject "${dir}/integration-outcome-wrong-bad.txt" \
    "a gate-only file with a contradictory outcome must be rejected"

  gate_fixture >"${dir}/integration-confirmed.txt"
  grep -v '^confirmed_external_installed=' "${dir}/integration-confirmed.txt" \
    >"${dir}/integration-confirmed-bad.txt"
  must_reject "${dir}/integration-confirmed-bad.txt" \
    "a gate-only file without confirmed_external_installed must be rejected"

  gate_fixture >"${dir}/integration-unreachable.txt"
  awk '$0 == "public_ntcp2_reachable=1" {
      print "public_ntcp2_reachable=0"; next
    } { print }' "${dir}/integration-unreachable.txt" \
    >"${dir}/integration-unreachable-bad.txt"
  must_reject "${dir}/integration-unreachable-bad.txt" \
    "a gate-only file with reachable=false must be rejected"

  gate_fixture >"${dir}/integration-classless.txt"
  awk '$0 == "public_ntcp2_install_branch=classed" {
      print "public_ntcp2_install_branch=classless"; next
    }
    $0 == "public_ntcp2_class_install=1" {
      print "public_ntcp2_class_install=0"; next
    } { print }' "${dir}/integration-classless.txt" \
    >"${dir}/integration-classless-bad.txt"
  must_reject "${dir}/integration-classless-bad.txt" \
    "a gate-only file without a classed install must be rejected"

  gate_fixture >"${dir}/integration-class-mismatch.txt"
  awk '$0 == "public_ntcp2_install_class=N" {
      print "public_ntcp2_install_class=K"; next
    } { print }' "${dir}/integration-class-mismatch.txt" \
    >"${dir}/integration-class-mismatch-bad.txt"
  must_reject "${dir}/integration-class-mismatch-bad.txt" \
    "a gate-only class letter that contradicts the rates must be rejected"

  gate_fixture >"${dir}/integration-loopback.txt"
  awk '$0 == "peer_scope=public" {
      print "peer_scope=loopback"; next
    } { print }' "${dir}/integration-loopback.txt" \
    >"${dir}/integration-loopback-bad.txt"
  must_reject "${dir}/integration-loopback-bad.txt" \
    "a gate-only file with loopback scope must be rejected"

  gate_fixture >"${dir}/integration-growth.txt"
  awk '$0 == "integration_gate_kind=store-independent" {
      print "integration_gate_kind=floodfill-growth"; next
    } { print }' "${dir}/integration-growth.txt" \
    >"${dir}/integration-growth-bad.txt"
  must_reject "${dir}/integration-growth-bad.txt" \
    "a gate-only file with the growth gate must be rejected"

  gate_fixture >"${dir}/integration-url.txt"
  printf '%s\n' 'host=https://example.invalid/' >>"${dir}/integration-url.txt"
  must_reject "${dir}/integration-url.txt" \
    "a gate-only file with a URL must be rejected"

  gate_fixture >"${dir}/integration-shutdown.txt"
  awk '$0 == "shutdown=1" { print "shutdown=0"; next } { print }' \
    "${dir}/integration-shutdown.txt" >"${dir}/integration-shutdown-bad.txt"
  must_reject "${dir}/integration-shutdown-bad.txt" \
    "a gate-only file without clean shutdown must be rejected"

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
