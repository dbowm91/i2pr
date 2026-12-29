#!/usr/bin/env bash
# Evidence checker for one sanitized gateway-boundary file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-gateway-boundary-evidence.sh --self-test
#   bash scripts/check-public-join-gateway-boundary-evidence.sh <evidence-file>
set -euo pipefail

if [[ "${BASH_VERSINFO[0]}" -lt 4 ]]; then
  echo "public-join-gateway-boundary evidence: bash 4+ required" >&2
  exit 2
fi

fail() {
  echo "public-join-gateway-boundary evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "${line}" "${file}"
}

numeric_field() {
  local file="$1"
  local key="$2"
  grep -E -m1 "^${key}=[0-9]+$" "${file}" | cut -d= -f2
}

text_field() {
  local file="$1"
  local key="$2"
  grep -E -m1 "^${key}=[a-z_0-9]+$" "${file}" | cut -d= -f2
}

TERMINAL_FIELDS="gateway_router_info_missing gateway_ntcp2_address_unusable gateway_dial_request_refused gateway_dial_deadline_elapsed gateway_termination_received gateway_termination_unobserved gateway_delivery_queue_full gateway_delivery_resource_denied gateway_delivery_no_active_session gateway_delivery_too_large gateway_delivery_deadline_elapsed gateway_delivery_cancelled gateway_inbound_ack_seen gateway_reply_deadline_elapsed gateway_probe_unresolved"

CLASS_FIELDS="gateway_termination_normal gateway_termination_banned gateway_termination_clock_skew gateway_termination_incompatible_options gateway_termination_incompatible_signature_type gateway_termination_router_info_signature_failure gateway_termination_router_info_static_key_failure gateway_termination_other"

check_file() {
  local file="$1"
  [[ -f "${file}" ]] || fail "evidence file is missing"
  require_line "${file}" "tier=ntcp2-gateway-boundary" || fail "tier is not ntcp2-gateway-boundary"
  require_line "${file}" "public_network=1" || fail "the observation must be public"
  require_line "${file}" "second_router=0" || fail "a second local router must not be started"
  require_line "${file}" "shutdown=1" || fail "run did not shut down cleanly"
  require_line "${file}" "identity_stable=1" || fail "identity must stay unchanged"
  require_line "${file}" "port_free=1" || fail "TCP/UDP 17654 were not free afterwards"
  require_line "${file}" "router_version=0.9.62" || fail "router.version must stay 0.9.62"
  require_line "${file}" "advertise=0" || fail "no advertisement is allowed"
  require_line "${file}" "sam_listener=0" || fail "SAM must not be listening publicly"
  require_line "${file}" "i2cp_listener=0" || fail "I2CP must not be listening publicly"
  require_line "${file}" "floodfill_enabled=0" || fail "local floodfill must stay off"
  require_line "${file}" "local_caps_f=0" || fail "local record must not carry caps=f"
  require_line "${file}" "published_lan_host=0" || fail "LAN host must not be published"
  require_line "${file}" "classic_leaseset=0" || fail "classic LeaseSet must not be used"
  require_line "${file}" "local_zero_hop=0" || fail "no LocalZeroHop path is allowed"
  grep -E -q -x 'probe_prefixes=[1-9][0-9]*' "${file}" || fail "no gateway prefix was probed"

  local f key value sum total attempts prefixes
  for key in probe_attempts terminal_total probe_prefixes page_retrieved trial_syn_sent trial_syn_ack_seen trial_request_sent trial_deadline; do
    value="$(numeric_field "${file}" "${key}")"
    [[ -n "${value}" ]] || fail "missing numeric ${key}"
  done
  for key in ${TERMINAL_FIELDS} ${CLASS_FIELDS}; do
    value="$(numeric_field "${file}" "${key}")"
    [[ -n "${value}" ]] || fail "missing numeric ${key}"
  done
  attempts="$(numeric_field "${file}" probe_attempts)"
  total="$(numeric_field "${file}" terminal_total)"
  prefixes="$(numeric_field "${file}" probe_prefixes)"
  [[ "${attempts}" -ge 1 ]] || fail "probe_attempts must be at least one"
  [[ "${total}" -eq "${attempts}" ]] || fail "terminal counters must sum to probe_attempts"
  sum=0
  for key in ${TERMINAL_FIELDS}; do
    sum=$((sum + $(numeric_field "${file}" "${key}")))
  done
  [[ "${sum}" -eq "${total}" ]] || fail "the terminal fields must sum to terminal_total"
  [[ "${prefixes}" -ge 1 ]] || fail "probe_prefixes must be at least one"
  local page syn_sent syn_ack request deadline
  page="$(numeric_field "${file}" page_retrieved)"
  syn_sent="$(numeric_field "${file}" trial_syn_sent)"
  syn_ack="$(numeric_field "${file}" trial_syn_ack_seen)"
  request="$(numeric_field "${file}" trial_request_sent)"
  deadline="$(numeric_field "${file}" trial_deadline)"
  case "${page}" in 0|1) ;; *) fail "page_retrieved must be 0 or 1" ;; esac
  [[ "${syn_sent}" -ge 1 ]] || fail "the trial path must have sent a SYN"
  [[ "${syn_ack}" -le "${syn_sent}" ]] || fail "trial SYN-ACKs cannot exceed sent SYNs"
  [[ "${request}" -le "${syn_ack}" ]] || fail "trial requests need a SYN-ACK first"
  [[ "${deadline}" -le "${syn_sent}" ]] || fail "trial deadlines cannot exceed sent SYNs"

  # Every per-prefix row must balance and the rows must add up to the
  # aggregate, so one prefix cannot mask another.
  local rows
  if ! rows="$(awk '
    BEGIN {
      split("gateway_router_info_missing gateway_ntcp2_address_unusable gateway_dial_request_refused gateway_dial_deadline_elapsed gateway_termination_received gateway_termination_unobserved gateway_delivery_queue_full gateway_delivery_resource_denied gateway_delivery_no_active_session gateway_delivery_too_large gateway_delivery_deadline_elapsed gateway_delivery_cancelled gateway_inbound_ack_seen gateway_reply_deadline_elapsed gateway_probe_unresolved", names, " ")
      for (i in names) terminal[names[i]] = 1
    }
    FNR == NR {
      if ($0 ~ /^[a-z_]+=[0-9]+$/) {
        split($0, kv, "=")
        agg[kv[1]] = kv[2] + 0
      }
      next
    }
    /^gateway_prefix=/ {
      rows++
      if ($0 !~ /^gateway_prefix=[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f] /) {
        print "bad prefix row" > "/dev/stderr"
        bad = 1
        next
      }
      p_attempts = 0
      p_total = 0
      p_sum = 0
      for (i = 2; i <= NF; i++) {
        split($i, kv, "=")
        if (kv[1] == "probe_attempts") p_attempts = kv[2] + 0
        if (kv[1] == "terminal_total") p_total = kv[2] + 0
        if (kv[1] in terminal) {
          prefix_sum[kv[1]] += kv[2] + 0
          p_sum += kv[2] + 0
        }
      }
      if (p_attempts < 1 || p_total != p_attempts || p_sum != p_total) {
        print "per-prefix row does not balance" > "/dev/stderr"
        bad = 1
      }
    }
    END {
      if (bad) exit 1
      for (k in terminal) {
        if (prefix_sum[k] != agg[k]) {
          print "per-prefix " k " does not add up to the aggregate" > "/dev/stderr"
          exit 1
        }
      }
      print rows
    }
  ' "${file}" "${file}")"; then
    exit 1
  fi
  [[ "${rows}" == "${prefixes}" ]] || fail "prefix rows must equal probe_prefixes"

  local cause label
  cause="$(text_field "${file}" oracle_cause)"
  label="$(text_field "${file}" oracle_label)"
  [[ -n "${cause}" ]] || fail "missing oracle_cause"
  [[ -n "${label}" ]] || fail "missing oracle_label"
  local link missing unusable refused dial_deadline accepted ack reply_deadline queue_full resource_denied too_large delivery_deadline termination
  link="$(numeric_field "${file}" gateway_link_established)"
  missing="$(numeric_field "${file}" gateway_router_info_missing)"
  unusable="$(numeric_field "${file}" gateway_ntcp2_address_unusable)"
  refused="$(numeric_field "${file}" gateway_dial_request_refused)"
  dial_deadline="$(numeric_field "${file}" gateway_dial_deadline_elapsed)"
  accepted="$(numeric_field "${file}" gateway_delivery_accepted)"
  ack="$(numeric_field "${file}" gateway_inbound_ack_seen)"
  reply_deadline="$(numeric_field "${file}" gateway_reply_deadline_elapsed)"
  queue_full="$(numeric_field "${file}" gateway_delivery_queue_full)"
  resource_denied="$(numeric_field "${file}" gateway_delivery_resource_denied)"
  too_large="$(numeric_field "${file}" gateway_delivery_too_large)"
  delivery_deadline="$(numeric_field "${file}" gateway_delivery_deadline_elapsed)"
  termination="$(numeric_field "${file}" gateway_termination_received)"
  case "${cause}" in
    no_ntcp2_link)
      [[ "${link}" -eq 0 ]] || fail "no_ntcp2_link requires no established link"
      case "${label}" in
        no_ntcp2_link_router_info_missing) [[ "${missing}" -ge 1 ]] || fail "label needs gateway_router_info_missing" ;;
        no_ntcp2_link_ntcp2_address_unusable) [[ "${unusable}" -ge 1 ]] || fail "label needs gateway_ntcp2_address_unusable" ;;
        no_ntcp2_link_dial_request_refused) [[ "${refused}" -ge 1 ]] || fail "label needs gateway_dial_request_refused" ;;
        no_ntcp2_link_dial_deadline_elapsed) [[ "${dial_deadline}" -ge 1 ]] || fail "label needs gateway_dial_deadline_elapsed" ;;
        *) fail "unknown no_ntcp2_link label" ;;
      esac
      ;;
    gateway_rejected)
      [[ "${link}" -ge 1 ]] || fail "gateway_rejected requires an established link"
      case "${label}" in
        gateway_rejected_queue_full) [[ "${queue_full}" -ge 1 ]] || fail "label needs gateway_delivery_queue_full" ;;
        gateway_rejected_resource_denied) [[ "${resource_denied}" -ge 1 ]] || fail "label needs gateway_delivery_resource_denied" ;;
        gateway_rejected_too_large) [[ "${too_large}" -ge 1 ]] || fail "label needs gateway_delivery_too_large" ;;
        gateway_rejected_deadline_elapsed) [[ "${delivery_deadline}" -ge 1 ]] || fail "label needs gateway_delivery_deadline_elapsed" ;;
        gateway_rejected_termination_*)
          local class
          class="${label#gateway_rejected_termination_}"
          case "${class}" in
            normal|banned|clock_skew|incompatible_options|incompatible_signature_type|router_info_signature_failure|router_info_static_key_failure|other) ;;
            *) fail "unknown termination class label" ;;
          esac
          [[ "${termination}" -ge 1 ]] || fail "termination label needs gateway_termination_received"
          local class_count
          class_count="$(numeric_field "${file}" "gateway_termination_${class}")"
          [[ "${class_count}" -ge 1 ]] || fail "termination label needs its class counter"
          ;;
        *) fail "unknown gateway_rejected label" ;;
      esac
      ;;
    no_inbound_syn_ack)
      [[ "${label}" == "no_inbound_syn_ack" ]] || fail "label must match no_inbound_syn_ack"
      [[ "${accepted}" -ge 1 ]] || fail "no_inbound_syn_ack requires accepted delivery"
      [[ "${ack}" -eq 0 ]] || fail "no_inbound_syn_ack requires no inbound ack"
      [[ "${reply_deadline}" -ge 1 ]] || fail "no_inbound_syn_ack requires the reply deadline"
      ;;
    remote_obep_leg)
      [[ "${label}" == "remote_obep_leg" ]] || fail "label must match remote_obep_leg"
      [[ "${accepted}" -ge 1 ]] || fail "remote_obep_leg requires accepted delivery"
      [[ "${ack}" -ge 1 ]] || fail "remote_obep_leg requires the inbound ack"
      ;;
    unresolved)
      [[ "${label}" == "unresolved" ]] || fail "unresolved label must be unresolved"
      ;;
    *) fail "oracle_cause is not a documented outcome" ;;
  esac

  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "${file}"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q '[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}' "${file}"; then
    fail "evidence carries an IPv4 literal"
  fi
  if grep -F -q 'caps=f' "${file}"; then
    fail "caps=f must be rejected"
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
tier=ntcp2-gateway-boundary
public_network=1
second_router=0
shutdown=1
identity_stable=1
port_free=1
router_version=0.9.62
advertise=0
sam_listener=0
i2cp_listener=0
floodfill_enabled=0
local_caps_f=0
published_lan_host=0
classic_leaseset=0
local_zero_hop=0
probe_attempts=2
probe_prefixes=2
gateway_router_info_missing=1
gateway_ntcp2_address_unusable=0
gateway_dial_requested=1
gateway_dial_request_refused=0
gateway_link_established=1
gateway_dial_deadline_elapsed=0
gateway_termination_received=0
gateway_termination_normal=0
gateway_termination_banned=0
gateway_termination_clock_skew=0
gateway_termination_incompatible_options=0
gateway_termination_incompatible_signature_type=0
gateway_termination_router_info_signature_failure=0
gateway_termination_router_info_static_key_failure=0
gateway_termination_other=0
gateway_termination_unobserved=0
gateway_delivery_accepted=1
gateway_delivery_queue_full=0
gateway_delivery_resource_denied=0
gateway_delivery_no_active_session=0
gateway_delivery_too_large=0
gateway_delivery_deadline_elapsed=0
gateway_delivery_cancelled=0
gateway_inbound_ack_seen=0
gateway_reply_deadline_elapsed=1
gateway_probe_unresolved=0
terminal_total=2
page_retrieved=0
trial_syn_sent=2
trial_syn_ack_seen=1
trial_request_sent=1
trial_deadline=1
oracle_cause=no_inbound_syn_ack
oracle_label=no_inbound_syn_ack
gateway_prefix=0a1b2c3d probe_attempts=1 gateway_router_info_missing=1 gateway_ntcp2_address_unusable=0 gateway_dial_request_refused=0 gateway_dial_deadline_elapsed=0 gateway_termination_received=0 gateway_termination_unobserved=0 gateway_delivery_queue_full=0 gateway_delivery_resource_denied=0 gateway_delivery_no_active_session=0 gateway_delivery_too_large=0 gateway_delivery_deadline_elapsed=0 gateway_delivery_cancelled=0 gateway_inbound_ack_seen=0 gateway_reply_deadline_elapsed=0 gateway_probe_unresolved=0 terminal_total=1
gateway_prefix=1b2c3d4e probe_attempts=1 gateway_router_info_missing=0 gateway_ntcp2_address_unusable=0 gateway_dial_request_refused=0 gateway_dial_deadline_elapsed=0 gateway_termination_received=0 gateway_termination_unobserved=0 gateway_delivery_queue_full=0 gateway_delivery_resource_denied=0 gateway_delivery_no_active_session=0 gateway_delivery_too_large=0 gateway_delivery_deadline_elapsed=0 gateway_delivery_cancelled=0 gateway_inbound_ack_seen=0 gateway_reply_deadline_elapsed=1 gateway_probe_unresolved=0 terminal_total=1
EOF
  check_file "${dir}/pass.txt"

  # A forced (b) without a live link must be rejected.
  sed 's/^gateway_link_established=1$/gateway_link_established=0/; s/^gateway_reply_deadline_elapsed=1$/gateway_reply_deadline_elapsed=0/; s/^gateway_delivery_accepted=1$/gateway_delivery_accepted=0/' "${dir}/pass.txt" >"${dir}/forced-a.txt"
  sed -i 's/^gateway_termination_received=0$/gateway_termination_received=1/; s/^gateway_termination_banned=0$/gateway_termination_banned=1/; s/^oracle_cause=.*$/oracle_cause=gateway_rejected/; s/^oracle_label=.*$/oracle_label=gateway_rejected_termination_banned/' "${dir}/forced-a.txt"
  must_reject "${dir}/forced-a.txt" "a forced gateway rejection without a live link must be rejected"

  # A silent dial must not be labelled (b).
  awk '$0 == "oracle_cause=no_inbound_syn_ack" { print "oracle_cause=gateway_rejected"; next }
       $0 == "oracle_label=no_inbound_syn_ack" { print "oracle_label=gateway_rejected_queue_full"; next }
       { print }' "${dir}/pass.txt" >"${dir}/silent.txt"
  must_reject "${dir}/silent.txt" "a silent dial labelled gateway_rejected must be rejected"

  # The terminal total must equal the attempts.
  awk '$0 == "terminal_total=2" { print "terminal_total=3"; next } { print }' "${dir}/pass.txt" >"${dir}/bad-total.txt"
  must_reject "${dir}/bad-total.txt" "a terminal total that does not sum to attempts must be rejected"

  # Missing probe attempts.
  grep -v '^probe_attempts=' "${dir}/pass.txt" >"${dir}/no-attempts.txt"
  must_reject "${dir}/no-attempts.txt" "a missing probe_attempts must be rejected"

  # A per-prefix row that does not balance.
  awk '$0 ~ /^gateway_prefix=1b2c3d4e/ { sub(/ terminal_total=1$/, " terminal_total=2"); print; next } { print }' "${dir}/pass.txt" >"${dir}/bad-row.txt"
  must_reject "${dir}/bad-row.txt" "an unbalanced prefix row must be rejected"

  # A URL, a full hash, an IPv4 literal, or caps=f must be rejected.
  cp "${dir}/pass.txt" "${dir}/url.txt"
  printf '%s\n' 'http://notbob.i2p/hosts.txt' >>"${dir}/url.txt"
  must_reject "${dir}/url.txt" "a URL must be rejected"
  cp "${dir}/pass.txt" "${dir}/hash.txt"
  printf '%s\n' 'first_hop=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' >>"${dir}/hash.txt"
  must_reject "${dir}/hash.txt" "a full hash must be rejected"
  cp "${dir}/pass.txt" "${dir}/ip.txt"
  printf '%s\n' 'host=203.0.113.7' >>"${dir}/ip.txt"
  must_reject "${dir}/ip.txt" "an IPv4 literal must be rejected"
  cp "${dir}/pass.txt" "${dir}/keyblock.txt"
  printf '%s\n' '-----BEGIN PRIVATE KEY-----' >>"${dir}/keyblock.txt"
  must_reject "${dir}/keyblock.txt" "a PEM key block must be rejected"
  sed 's/^local_caps_f=0$/local_caps_f=1/' "${dir}/pass.txt" >"${dir}/caps.txt"
  must_reject "${dir}/caps.txt" "a local caps=f must be rejected"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

[[ $# -eq 1 ]] || fail "usage: $0 --self-test | $0 <evidence-file>"
check_file "$1"
