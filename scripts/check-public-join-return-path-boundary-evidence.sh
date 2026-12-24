#!/usr/bin/env bash
# Evidence checker for one sanitized return-path-boundary file, or its
# rejections under --self-test. It never contacts the network.
#
#   bash scripts/check-public-join-return-path-boundary-evidence.sh --self-test
#   bash scripts/check-public-join-return-path-boundary-evidence.sh <evidence-file>
set -euo pipefail

if (( BASH_VERSINFO[0] < 4 )); then
  echo 'public-join-return-path-boundary evidence: bash 4+ required' >&2
  exit 2
fi

fail() {
  echo "public-join-return-path-boundary evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1" line="$2"
  grep -F -x -q -- "$line" "$file"
}

require_numeric_keys() {
  local file="$1"
  shift
  local key count any
  for key in "$@"; do
    count="$(grep -c -E "^$key=[0-9]+$" "$file" || true)"
    [[ "$count" -eq 1 ]] || fail "missing or duplicate numeric $key"
    any="$(grep -c -E "^$key=" "$file" || true)"
    [[ "$any" -eq 1 ]] || fail "malformed or duplicate $key"
  done
}

require_text_keys() {
  local file="$1"
  shift
  local key count any
  for key in "$@"; do
    count="$(grep -c -E "^$key=[a-z0-9_-]+$" "$file" || true)"
    [[ "$count" -eq 1 ]] || fail "missing or duplicate text $key"
    any="$(grep -c -E "^$key=" "$file" || true)"
    [[ "$any" -eq 1 ]] || fail "malformed or duplicate $key"
  done
}

numeric_field() {
  local file="$1" key="$2"
  grep -E -m1 "^$key=[0-9]+$" "$file" | cut -d= -f2
}

text_field() {
  local file="$1" key="$2"
  grep -E -m1 "^$key=[a-z0-9_-]+$" "$file" | cut -d= -f2
}

class_count() {
  local file="$1" prefix="$2" label="$3"
  local value
  value="$(grep -E -m1 "^$prefix=$label count=[0-9]+$" "$file" | sed 's/^.* count=//')"
  [[ -n "$value" ]] || fail "missing $prefix row $label"
  echo "$value"
}

validate_class_rows() {
  local file="$1" prefix="$2" expected="$3"
  local expected_count=0 label count
  for label in $expected; do
    expected_count=$((expected_count + 1))
  done
  count="$(grep -c -E "^$prefix=" "$file" || true)"
  [[ "$count" -eq "$expected_count" ]] || fail "$prefix rows must equal $expected_count"
  for label in $expected; do
    count="$(grep -c -E "^$prefix=$label count=[0-9]+$" "$file" || true)"
    [[ "$count" -eq 1 ]] || fail "missing or duplicate $prefix row $label"
  done
}

sum_fields() {
  local file="$1"
  shift
  local total=0 key value
  for key in "$@"; do
    value="$(numeric_field "$file" "$key")"
    total=$((total + value))
  done
  echo "$total"
}

HEADER_NUMERIC_FIELDS="page_retrieved probe_prefixes trial_streaming_sends_admitted trial_streaming_sends_ssu2 trial_streaming_sends_refused"
GATEWAY_EXTRA_FIELDS="probe_attempts gateway_dial_requested gateway_link_established gateway_delivery_accepted terminal_total trial_syn_sent trial_syn_ack_seen trial_request_sent trial_deadline"
GATEWAY_TERMINAL_FIELDS="gateway_router_info_missing gateway_ntcp2_address_unusable gateway_dial_request_refused gateway_dial_deadline_elapsed gateway_termination_received gateway_termination_unobserved gateway_delivery_queue_full gateway_delivery_resource_denied gateway_delivery_no_active_session gateway_delivery_too_large gateway_delivery_deadline_elapsed gateway_delivery_cancelled gateway_inbound_ack_seen gateway_reply_deadline_elapsed gateway_probe_unresolved"
GATEWAY_TERMINATION_CLASS_FIELDS="gateway_termination_normal gateway_termination_banned gateway_termination_clock_skew gateway_termination_incompatible_options gateway_termination_incompatible_signature_type gateway_termination_router_info_signature_failure gateway_termination_router_info_static_key_failure gateway_termination_other"
GATEWAY_PREFIX_FIELDS="probe_attempts gateway_router_info_missing gateway_ntcp2_address_unusable gateway_dial_requested gateway_dial_request_refused gateway_link_established gateway_dial_deadline_elapsed gateway_termination_received gateway_termination_normal gateway_termination_banned gateway_termination_clock_skew gateway_termination_incompatible_options gateway_termination_incompatible_signature_type gateway_termination_router_info_signature_failure gateway_termination_router_info_static_key_failure gateway_termination_other gateway_termination_unobserved gateway_delivery_accepted gateway_delivery_queue_full gateway_delivery_resource_denied gateway_delivery_no_active_session gateway_delivery_too_large gateway_delivery_deadline_elapsed gateway_delivery_cancelled gateway_inbound_ack_seen gateway_reply_deadline_elapsed gateway_probe_unresolved terminal_total"
INBOUND_OUTCOME_FIELDS="inbound_outcome_cell_accepted inbound_outcome_database_store_complete inbound_outcome_database_search_reply_complete inbound_outcome_delivery_status_complete inbound_outcome_garlic_complete"
INBOUND_ERROR_FIELDS="inbound_error_unknown_tunnel inbound_error_invalid_tunnel inbound_error_endpoint_role inbound_error_codec inbound_error_unsupported_body inbound_error_expired inbound_error_no_active_inbound"
INBOUND_TOTAL_FIELDS="inbound_considered inbound_phase_gated inbound_non_tunnel_body inbound_outcome_total inbound_error_total inbound_partition_total"
GARLIC_FIELDS="garlic_recovered garlic_dispatch_unavailable garlic_queue_full garlic_discarded_before_dispatch garlic_dispatch_reports garlic_dispatch_refused garlic_authenticated garlic_rejected_total payloads_dequeued streaming_packets_accepted streaming_rejected synack_observed synack_accepted datagrams_accepted"
PROBE_REPLY_FIELDS="probe_reply_accepted_deliveries probe_reply_accepted_valid_lease probe_reply_lease_expired_at_delivery probe_reply_wait_starts probe_reply_wait_refused probe_reply_proven probe_reply_unproven_deadline probe_reply_cancelled probe_reply_same_destination_synack_seen probe_reply_other_destination_synack_ignored probe_reply_pre_delivery_synack_ignored probe_reply_same_destination_inbound_arrivals probe_reply_same_destination_inbound_rejected probe_reply_terminal_total"
ECHO_FIELDS="echo_attempts echo_dial_requested echo_link_established echo_delivery_accepted echo_router_info_missing echo_ntcp2_address_unusable echo_dial_refused echo_dial_deadline_elapsed echo_delivery_queue_full echo_delivery_resource_denied echo_delivery_no_active_session echo_delivery_too_large echo_delivery_deadline_elapsed echo_delivery_cancelled echo_inbound_received echo_late_dropped echo_inbound_mismatch echo_reply_deadline_elapsed echo_cancelled echo_unresolved echo_terminal_total"
ECHO_TERMINAL_FIELDS="echo_router_info_missing echo_ntcp2_address_unusable echo_dial_refused echo_dial_deadline_elapsed echo_delivery_queue_full echo_delivery_resource_denied echo_delivery_no_active_session echo_delivery_too_large echo_delivery_deadline_elapsed echo_delivery_cancelled echo_inbound_received echo_reply_deadline_elapsed echo_cancelled echo_unresolved"
OUTCOME_LABELS="cell_accepted database_store_complete database_search_reply_complete delivery_status_complete garlic_complete"
ERROR_LABELS="unknown_tunnel invalid_tunnel endpoint_role codec unsupported_body expired no_active_inbound"
ECHO_LABELS="router_info_missing ntcp2_address_unusable dial_refused dial_deadline_elapsed delivery_queue_full delivery_resource_denied delivery_no_active_session delivery_too_large delivery_deadline_elapsed delivery_cancelled inbound_received reply_deadline_elapsed cancelled unresolved"
GARLIC_LABELS="structural session_tag ecies_authentication ecies_other payload missing_sender_leaseset2 leaseset2_signature leaseset2_freshness leaseset2_destination leaseset2_key_policy leaseset2_blinded_policy leaseset2_crypto leaseset2_crypto_protocol leaseset2_unsupported_signature_type leaseset2_crypto_key leaseset2_size sender_key_mismatch unknown_destination other"
NUMERIC_FIELDS="$HEADER_NUMERIC_FIELDS $GATEWAY_EXTRA_FIELDS $GATEWAY_TERMINAL_FIELDS $GATEWAY_TERMINATION_CLASS_FIELDS $INBOUND_TOTAL_FIELDS $INBOUND_OUTCOME_FIELDS $INBOUND_ERROR_FIELDS $GARLIC_FIELDS $PROBE_REPLY_FIELDS $ECHO_FIELDS oracle_positive"

check_gateway_prefixes() {
  local file="$1" expected="$2"
  local rows
  if ! rows="$(awk -v all_fields="$GATEWAY_PREFIX_FIELDS" -v terminal_fields="$GATEWAY_TERMINAL_FIELDS" '
    BEGIN {
      n = split(all_fields, fnames, " ")
      for (i = 1; i <= n; i++) {
        allowed[fnames[i]] = 1
      }
      m = split(terminal_fields, tnames, " ")
      for (i = 1; i <= m; i++) {
        terminal[tnames[i]] = 1
      }
    }
    FNR == NR {
      if ($0 ~ /^[a-z0-9_]+=[0-9]+$/) {
        split($0, kv, "=")
        agg[kv[1]] = kv[2] + 0
      }
      next
    }
    /^gateway_prefix=/ {
      rows++
      if (NF != n + 1) {
        print "gateway prefix row must carry every field" > "/dev/stderr"
        bad = 1
        next
      }
      split($1, pv, "=")
      if (pv[1] != "gateway_prefix" || pv[2] !~ /^[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]$/) {
        print "malformed gateway prefix" > "/dev/stderr"
        bad = 1
        next
      }
      if (seen_prefix[pv[2]]++) {
        print "duplicate gateway prefix" > "/dev/stderr"
        bad = 1
        next
      }
      delete row
      delete seen
      badrow = 0
      for (i = 2; i <= NF; i++) {
        split($i, kv, "=")
        if (kv[1] !~ /^[a-z0-9_]+$/ || kv[2] !~ /^[0-9]+$/ || !(kv[1] in allowed) || (kv[1] in seen)) {
          badrow = 1
          continue
        }
        seen[kv[1]] = 1
        row[kv[1]] = kv[2] + 0
      }
      for (i = 1; i <= n; i++) {
        f = fnames[i]
        if (!(f in seen)) {
          badrow = 1
        }
        sums[f] += row[f] + 0
      }
      tsum = 0
      for (f in terminal) {
        tsum += row[f] + 0
      }
      if (row["probe_attempts"] < 1 || row["terminal_total"] != row["probe_attempts"] || tsum != row["terminal_total"]) {
        badrow = 1
      }
      if (badrow) {
        print "malformed or unbalanced gateway prefix row" > "/dev/stderr"
        bad = 1
      }
    }
    END {
      if (bad) {
        exit 1
      }
      for (i = 1; i <= n; i++) {
        f = fnames[i]
        if (sums[f] != agg[f]) {
          print "gateway prefix sums do not match " f > "/dev/stderr"
          exit 1
        }
      }
      print rows
    }
  ' "$file" "$file")"; then
    fail 'gateway prefix rows are malformed or do not balance'
  fi
  [[ "$rows" -eq "$expected" ]] || fail 'gateway prefix rows must equal probe_prefixes'
}

check_destination_rows() {
  local file="$1"
  local rows
  if ! rows="$(awk -v max=8 '
    BEGIN {
      n = split("syn_sent syn_ack_seen request_sent deadline inbound_arrivals rejected_total", fnames, " ")
      for (i = 1; i <= n; i++) {
        allowed[fnames[i]] = 1
      }
    }
    FNR == NR {
      if ($0 ~ /^[a-z0-9_]+=[0-9]+$/) {
        split($0, kv, "=")
        agg[kv[1]] = kv[2] + 0
      }
      next
    }
    /^destination_prefix=/ {
      rows++
      if (rows > max) {
        print "too many destination rows" > "/dev/stderr"
        bad = 1
        next
      }
      if (NF != n + 1) {
        print "destination row must carry every field" > "/dev/stderr"
        bad = 1
        next
      }
      split($1, pv, "=")
      if (pv[1] != "destination_prefix" || pv[2] !~ /^[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]$/) {
        print "malformed destination prefix" > "/dev/stderr"
        bad = 1
        next
      }
      if (seen_prefix[pv[2]]++) {
        print "duplicate destination prefix" > "/dev/stderr"
        bad = 1
        next
      }
      delete row
      delete seen
      badrow = 0
      for (i = 2; i <= NF; i++) {
        split($i, kv, "=")
        if (kv[1] !~ /^[a-z0-9_]+$/ || kv[2] !~ /^[0-9]+$/ || !(kv[1] in allowed) || (kv[1] in seen)) {
          badrow = 1
          continue
        }
        seen[kv[1]] = 1
        row[kv[1]] = kv[2] + 0
      }
      for (i = 1; i <= n; i++) {
        f = fnames[i]
        if (!(f in seen)) {
          badrow = 1
        }
        sums[f] += row[f] + 0
      }
      if (row["syn_ack_seen"] > row["syn_sent"] || row["request_sent"] > row["syn_ack_seen"] || row["deadline"] > row["syn_sent"] || row["rejected_total"] > row["inbound_arrivals"]) {
        badrow = 1
      }
      if (badrow) {
        print "malformed or unbalanced destination row" > "/dev/stderr"
        bad = 1
      }
    }
    END {
      if (bad) {
        exit 1
      }
      if (sums["syn_sent"] > agg["trial_syn_sent"] || sums["syn_ack_seen"] > agg["trial_syn_ack_seen"] || sums["request_sent"] > agg["trial_request_sent"] || sums["deadline"] > agg["trial_deadline"] || sums["inbound_arrivals"] > agg["garlic_dispatch_reports"] || sums["rejected_total"] > agg["garlic_rejected_total"]) {
        print "destination sums exceed the aggregate" > "/dev/stderr"
        exit 1
      }
      if (agg["trial_syn_sent"] >= 1 && rows < 1) {
        print "missing destination row for a trial SYN" > "/dev/stderr"
        exit 1
      }
      print rows
    }
  ' "$file" "$file")"; then
    fail 'destination rows are malformed or do not balance'
  fi
}

check_gateway_oracle() {
  local file="$1"
  local attempts link missing unusable dial_refused dial_deadline
  local term_received queue_full resource_denied too_large delivery_deadline
  local accepted ack reply_deadline cause label candidate class
  attempts="$(numeric_field "$file" probe_attempts)"
  link="$(numeric_field "$file" gateway_link_established)"
  missing="$(numeric_field "$file" gateway_router_info_missing)"
  unusable="$(numeric_field "$file" gateway_ntcp2_address_unusable)"
  dial_refused="$(numeric_field "$file" gateway_dial_request_refused)"
  dial_deadline="$(numeric_field "$file" gateway_dial_deadline_elapsed)"
  term_received="$(numeric_field "$file" gateway_termination_received)"
  queue_full="$(numeric_field "$file" gateway_delivery_queue_full)"
  resource_denied="$(numeric_field "$file" gateway_delivery_resource_denied)"
  too_large="$(numeric_field "$file" gateway_delivery_too_large)"
  delivery_deadline="$(numeric_field "$file" gateway_delivery_deadline_elapsed)"
  accepted="$(numeric_field "$file" gateway_delivery_accepted)"
  ack="$(numeric_field "$file" gateway_inbound_ack_seen)"
  reply_deadline="$(numeric_field "$file" gateway_reply_deadline_elapsed)"
  if [[ "$attempts" -eq 0 ]]; then
    cause=unresolved
    label=unresolved
  elif [[ "$link" -eq 0 ]]; then
    if [[ "$missing" -gt 0 ]]; then
      cause=no_ntcp2_link
      label=no_ntcp2_link_router_info_missing
    elif [[ "$unusable" -gt 0 ]]; then
      cause=no_ntcp2_link
      label=no_ntcp2_link_ntcp2_address_unusable
    elif [[ "$dial_refused" -gt 0 ]]; then
      cause=no_ntcp2_link
      label=no_ntcp2_link_dial_request_refused
    elif [[ "$dial_deadline" -gt 0 ]]; then
      cause=no_ntcp2_link
      label=no_ntcp2_link_dial_deadline_elapsed
    else
      cause=unresolved
      label=unresolved
    fi
  else
    if [[ "$term_received" -gt 0 ]]; then
      class=other
      for candidate in normal banned clock_skew incompatible_options incompatible_signature_type router_info_signature_failure router_info_static_key_failure other; do
        if [[ "$(numeric_field "$file" "gateway_termination_$candidate")" -gt 0 ]]; then
          class="$candidate"
          break
        fi
      done
      cause=gateway_rejected
      label="gateway_rejected_termination_$class"
    elif [[ "$queue_full" -gt 0 ]]; then
      cause=gateway_rejected
      label=gateway_rejected_queue_full
    elif [[ "$resource_denied" -gt 0 ]]; then
      cause=gateway_rejected
      label=gateway_rejected_resource_denied
    elif [[ "$too_large" -gt 0 ]]; then
      cause=gateway_rejected
      label=gateway_rejected_too_large
    elif [[ "$delivery_deadline" -gt 0 ]]; then
      cause=gateway_rejected
      label=gateway_rejected_deadline_elapsed
    elif [[ "$accepted" -gt 0 ]]; then
      if [[ "$ack" -gt 0 ]]; then
        cause=remote_obep_leg
        label=remote_obep_leg
      elif [[ "$reply_deadline" -gt 0 ]]; then
        cause=no_inbound_syn_ack
        label=no_inbound_syn_ack
      else
        cause=unresolved
        label=unresolved
      fi
    else
      cause=unresolved
      label=unresolved
    fi
  fi
  [[ "$(text_field "$file" gateway_oracle_cause)" == "$cause" ]] || fail 'gateway_oracle_cause does not match the gateway counters'
  [[ "$(text_field "$file" gateway_oracle_label)" == "$label" ]] || fail 'gateway_oracle_label does not match the gateway counters'
  EXPECTED_GATEWAY_CAUSE="$cause"
  EXPECTED_GATEWAY_LABEL="$label"
}

check_return_path_oracle() {
  local file="$1"
  local attempts gateway_accepted lease_expired valid accepted_total
  local same_dest_synack same_dest_arrivals same_dest_rejected unproven_deadline
  local echo_accepted echo_inbound garlic_synack_accepted
  local echo_received=0 new_arrival=0 first_class=other candidate outcome positive=0
  attempts="$(numeric_field "$file" probe_attempts)"
  gateway_accepted="$(numeric_field "$file" gateway_delivery_accepted)"
  lease_expired="$(numeric_field "$file" probe_reply_lease_expired_at_delivery)"
  valid="$(numeric_field "$file" probe_reply_accepted_valid_lease)"
  accepted_total=$((valid + lease_expired))
  same_dest_synack="$(numeric_field "$file" probe_reply_same_destination_synack_seen)"
  same_dest_arrivals="$(numeric_field "$file" probe_reply_same_destination_inbound_arrivals)"
  same_dest_rejected="$(numeric_field "$file" probe_reply_same_destination_inbound_rejected)"
  unproven_deadline="$(numeric_field "$file" probe_reply_unproven_deadline)"
  echo_accepted="$(numeric_field "$file" echo_delivery_accepted)"
  echo_inbound="$(numeric_field "$file" echo_inbound_received)"
  garlic_synack_accepted="$(numeric_field "$file" synack_accepted)"
  if [[ "$echo_accepted" -gt 0 && "$echo_inbound" -gt 0 ]]; then
    echo_received=1
  fi
  if [[ "$same_dest_synack" -gt 0 || "$same_dest_arrivals" -gt 0 || "$same_dest_rejected" -gt 0 ]]; then
    new_arrival=1
  fi
  if [[ "$lease_expired" -gt 0 ]]; then
    outcome=lease-expired-at-delivery
  elif [[ "$attempts" -gt 0 && "$gateway_accepted" -eq 0 && "$accepted_total" -eq 0 ]] && { [[ "$EXPECTED_GATEWAY_CAUSE" == no_ntcp2_link ]] || [[ "$EXPECTED_GATEWAY_CAUSE" == gateway_rejected ]]; }; then
    outcome="$EXPECTED_GATEWAY_LABEL"
  elif [[ "$valid" -gt 0 && "$same_dest_synack" -gt 0 ]]; then
    if [[ "$echo_received" -eq 1 ]]; then
      outcome=own-obep-leg-observed
    else
      outcome=own-gateway-control-unproven-with-trial-return
    fi
  elif [[ "$same_dest_rejected" -gt 0 ]]; then
    for candidate in $GARLIC_LABELS; do
      if [[ "$(class_count "$file" probe_reply_rejection_class "$candidate")" -gt 0 ]]; then
        first_class="$candidate"
        break
      fi
    done
    outcome="inbound-rejected-$first_class"
  elif [[ "$echo_received" -eq 1 && "$valid" -gt 0 && "$new_arrival" -eq 0 && "$unproven_deadline" -gt 0 ]]; then
    outcome=no-inbound-with-own-return-path-proven
  elif [[ "$echo_inbound" -eq 0 && "$garlic_synack_accepted" -gt 0 ]]; then
    outcome=own-gateway-control-unproven-with-trial-return
  elif [[ "$echo_received" -eq 1 ]]; then
    outcome=own-gateway-return-path-proven
  elif [[ "$echo_inbound" -eq 0 && "$valid" -gt 0 && "$new_arrival" -eq 0 && "$unproven_deadline" -gt 0 ]]; then
    outcome=no-inbound-return-path-unproven
  else
    outcome=unresolved
  fi
  case "$outcome" in
    own-obep-leg-observed|own-gateway-return-path-proven) positive=1 ;;
  esac
  [[ "$(text_field "$file" oracle_outcome)" == "$outcome" ]] || fail 'oracle_outcome does not match the counters'
  [[ "$(numeric_field "$file" oracle_positive)" -eq "$positive" ]] || fail 'oracle_positive does not match the counters'
}

check_file() {
  local file="$1"
  [[ -f "$file" ]] || fail 'evidence file is missing'
  require_line "$file" 'tier=ntcp2-return-path-boundary' || fail 'tier is not ntcp2-return-path-boundary'
  require_line "$file" 'public_network=1' || fail 'the observation must be public'
  require_line "$file" 'second_router=0' || fail 'a second local router must not be started'
  require_line "$file" 'shutdown=1' || fail 'run did not shut down cleanly'
  require_line "$file" 'identity_stable=1' || fail 'identity must stay unchanged'
  require_line "$file" 'port_free=1' || fail 'TCP/UDP 17654 were not free afterwards'
  require_line "$file" 'router_version=0.9.62' || fail 'router.version must stay 0.9.62'
  require_line "$file" 'advertise=0' || fail 'no advertisement is allowed'
  require_line "$file" 'sam_listener=0' || fail 'SAM must not be listening publicly'
  require_line "$file" 'i2cp_listener=0' || fail 'I2CP must not be listening publicly'
  require_line "$file" 'floodfill_enabled=0' || fail 'local floodfill must stay off'
  require_line "$file" 'local_caps_f=0' || fail 'local record must not carry caps=f'
  require_line "$file" 'published_lan_host=0' || fail 'LAN host must not be published'
  require_line "$file" 'classic_leaseset=0' || fail 'classic LeaseSet must not be used'
  require_line "$file" 'local_zero_hop=0' || fail 'no LocalZeroHop path is allowed'
  require_line "$file" 'trial_streaming_sends_ssu2=0' || fail 'trial streaming sends must be NTCP2 only'

  require_numeric_keys "$file" $NUMERIC_FIELDS
  require_text_keys "$file" gateway_oracle_cause gateway_oracle_label oracle_outcome

  validate_class_rows "$file" inbound_outcome_class "$OUTCOME_LABELS"
  validate_class_rows "$file" inbound_error_class "$ERROR_LABELS"
  validate_class_rows "$file" echo_terminal_class "$ECHO_LABELS"
  validate_class_rows "$file" garlic_rejection_class "$GARLIC_LABELS"
  validate_class_rows "$file" probe_reply_rejection_class "$GARLIC_LABELS"

  local page prefixes admitted ssu2
  page="$(numeric_field "$file" page_retrieved)"
  case "$page" in 0|1) ;; *) fail 'page_retrieved must be 0 or 1' ;; esac
  prefixes="$(numeric_field "$file" probe_prefixes)"
  [[ "$prefixes" -ge 1 ]] || fail 'probe_prefixes must be at least one'
  admitted="$(numeric_field "$file" trial_streaming_sends_admitted)"
  [[ "$admitted" -ge 1 ]] || fail 'trial_streaming_sends_admitted must be at least one'
  ssu2="$(numeric_field "$file" trial_streaming_sends_ssu2)"
  [[ "$ssu2" -eq 0 ]] || fail 'trial streaming sends must be NTCP2 only'

  local attempts total term_sum term_classes_sum
  attempts="$(numeric_field "$file" probe_attempts)"
  total="$(numeric_field "$file" terminal_total)"
  [[ "$attempts" -ge 1 ]] || fail 'probe_attempts must be at least one'
  [[ "$total" -eq "$attempts" ]] || fail 'terminal_total must equal probe_attempts'
  term_sum="$(sum_fields "$file" $GATEWAY_TERMINAL_FIELDS)"
  [[ "$term_sum" -eq "$total" ]] || fail 'gateway terminal fields must sum to terminal_total'
  term_classes_sum="$(sum_fields "$file" $GATEWAY_TERMINATION_CLASS_FIELDS)"
  [[ "$term_classes_sum" -eq "$(numeric_field "$file" gateway_termination_received)" ]] || fail 'gateway termination classes must partition gateway_termination_received'

  local dial link gateway_accepted failures ack reply_deadline
  dial="$(numeric_field "$file" gateway_dial_requested)"
  link="$(numeric_field "$file" gateway_link_established)"
  gateway_accepted="$(numeric_field "$file" gateway_delivery_accepted)"
  ack="$(numeric_field "$file" gateway_inbound_ack_seen)"
  reply_deadline="$(numeric_field "$file" gateway_reply_deadline_elapsed)"
  [[ "$dial" -le "$attempts" ]] || fail 'gateway dial requests cannot exceed probe_attempts'
  [[ "$link" -le "$dial" ]] || fail 'gateway links cannot exceed dial requests'
  failures=$(( $(numeric_field "$file" gateway_delivery_queue_full) + $(numeric_field "$file" gateway_delivery_resource_denied) + $(numeric_field "$file" gateway_delivery_no_active_session) + $(numeric_field "$file" gateway_delivery_too_large) + $(numeric_field "$file" gateway_delivery_deadline_elapsed) + $(numeric_field "$file" gateway_delivery_cancelled) ))
  [[ $((gateway_accepted + failures)) -le "$link" ]] || fail 'gateway delivery outcomes cannot exceed established links'
  [[ "$ack" -le "$gateway_accepted" ]] || fail 'gateway inbound acks cannot exceed accepted deliveries'
  [[ "$reply_deadline" -le "$gateway_accepted" ]] || fail 'gateway reply deadlines cannot exceed accepted deliveries'
  [[ $((ack + reply_deadline)) -le "$gateway_accepted" ]] || fail 'gateway reply terminals cannot exceed accepted deliveries'

  local trial_syn_sent trial_syn_ack trial_request trial_deadline
  trial_syn_sent="$(numeric_field "$file" trial_syn_sent)"
  trial_syn_ack="$(numeric_field "$file" trial_syn_ack_seen)"
  trial_request="$(numeric_field "$file" trial_request_sent)"
  trial_deadline="$(numeric_field "$file" trial_deadline)"
  [[ "$trial_syn_sent" -ge 1 ]] || fail 'the trial path must have sent a SYN'
  [[ "$trial_syn_ack" -le "$trial_syn_sent" ]] || fail 'trial SYN-ACKs cannot exceed sent SYNs'
  [[ "$trial_request" -le "$trial_syn_ack" ]] || fail 'trial requests need a SYN-ACK first'
  [[ "$trial_deadline" -le "$trial_syn_sent" ]] || fail 'trial deadlines cannot exceed sent SYNs'

  local considered phase non_tunnel outcome_total error_total partition outcome_sum error_sum label c
  considered="$(numeric_field "$file" inbound_considered)"
  phase="$(numeric_field "$file" inbound_phase_gated)"
  non_tunnel="$(numeric_field "$file" inbound_non_tunnel_body)"
  outcome_total="$(numeric_field "$file" inbound_outcome_total)"
  error_total="$(numeric_field "$file" inbound_error_total)"
  partition="$(numeric_field "$file" inbound_partition_total)"
  outcome_sum="$(sum_fields "$file" $INBOUND_OUTCOME_FIELDS)"
  error_sum="$(sum_fields "$file" $INBOUND_ERROR_FIELDS)"
  [[ "$outcome_sum" -eq "$outcome_total" ]] || fail 'inbound outcome classes must sum to inbound_outcome_total'
  [[ "$error_sum" -eq "$error_total" ]] || fail 'inbound error classes must sum to inbound_error_total'
  [[ "$partition" -eq "$considered" ]] || fail 'inbound partition total must equal inbound_considered'
  [[ $((phase + non_tunnel + outcome_total + error_total)) -eq "$considered" ]] || fail 'inbound partitions must sum to inbound_considered'
  for label in $OUTCOME_LABELS; do
    c="$(class_count "$file" inbound_outcome_class "$label")"
    [[ "$c" -eq "$(numeric_field "$file" "inbound_outcome_$label")" ]] || fail "inbound outcome class $label does not match its counter"
  done
  for label in $ERROR_LABELS; do
    c="$(class_count "$file" inbound_error_class "$label")"
    [[ "$c" -eq "$(numeric_field "$file" "inbound_error_$label")" ]] || fail "inbound error class $label does not match its counter"
  done

  local recovered unavailable queue_full discarded reports refused authenticated rejected_total synack_observed synack_accepted garlic_class_sum
  recovered="$(numeric_field "$file" garlic_recovered)"
  unavailable="$(numeric_field "$file" garlic_dispatch_unavailable)"
  queue_full="$(numeric_field "$file" garlic_queue_full)"
  discarded="$(numeric_field "$file" garlic_discarded_before_dispatch)"
  reports="$(numeric_field "$file" garlic_dispatch_reports)"
  refused="$(numeric_field "$file" garlic_dispatch_refused)"
  authenticated="$(numeric_field "$file" garlic_authenticated)"
  rejected_total="$(numeric_field "$file" garlic_rejected_total)"
  synack_observed="$(numeric_field "$file" synack_observed)"
  synack_accepted="$(numeric_field "$file" synack_accepted)"
  garlic_class_sum=0
  for label in $GARLIC_LABELS; do
    garlic_class_sum=$((garlic_class_sum + $(class_count "$file" garlic_rejection_class "$label")))
  done
  [[ "$garlic_class_sum" -eq "$rejected_total" ]] || fail 'garlic rejection classes must sum to garlic_rejected_total'
  [[ "$recovered" -eq "$(numeric_field "$file" inbound_outcome_garlic_complete)" ]] || fail 'garlic_recovered must equal inbound_outcome_garlic_complete'
  [[ "$authenticated" -le "$reports" ]] || fail 'garlic_authenticated cannot exceed garlic_dispatch_reports'
  [[ "$rejected_total" -le "$reports" ]] || fail 'garlic_rejected_total cannot exceed garlic_dispatch_reports'
  [[ $((authenticated + rejected_total)) -le "$reports" ]] || fail 'garlic authenticated and rejected cannot exceed dispatch reports'
  [[ $((queue_full + reports + refused + discarded + unavailable)) -le "$recovered" ]] || fail 'garlic dispatch accounting cannot exceed garlic_recovered'
  [[ "$synack_accepted" -le "$synack_observed" ]] || fail 'synack_accepted cannot exceed synack_observed'

  local pr_accepted pr_valid pr_expired pr_waits pr_refused pr_proven pr_unproven pr_cancelled pr_synack pr_arrivals pr_rejected pr_total probe_class_sum
  pr_accepted="$(numeric_field "$file" probe_reply_accepted_deliveries)"
  pr_valid="$(numeric_field "$file" probe_reply_accepted_valid_lease)"
  pr_expired="$(numeric_field "$file" probe_reply_lease_expired_at_delivery)"
  pr_waits="$(numeric_field "$file" probe_reply_wait_starts)"
  pr_refused="$(numeric_field "$file" probe_reply_wait_refused)"
  pr_proven="$(numeric_field "$file" probe_reply_proven)"
  pr_unproven="$(numeric_field "$file" probe_reply_unproven_deadline)"
  pr_cancelled="$(numeric_field "$file" probe_reply_cancelled)"
  pr_synack="$(numeric_field "$file" probe_reply_same_destination_synack_seen)"
  pr_arrivals="$(numeric_field "$file" probe_reply_same_destination_inbound_arrivals)"
  pr_rejected="$(numeric_field "$file" probe_reply_same_destination_inbound_rejected)"
  pr_total="$(numeric_field "$file" probe_reply_terminal_total)"
  probe_class_sum=0
  for label in $GARLIC_LABELS; do
    probe_class_sum=$((probe_class_sum + $(class_count "$file" probe_reply_rejection_class "$label")))
  done
  [[ $((pr_valid + pr_expired)) -eq "$pr_accepted" ]] || fail 'probe reply accepted deliveries must equal valid plus lease-expired'
  [[ "$pr_accepted" -eq "$gateway_accepted" ]] || fail 'probe reply accepted deliveries must equal gateway_delivery_accepted'
  [[ $((pr_waits + pr_refused)) -eq "$pr_valid" ]] || fail 'probe reply wait starts and refusals must equal accepted valid-lease deliveries'
  [[ $((pr_proven + pr_unproven + pr_cancelled)) -eq "$pr_waits" ]] || fail 'probe reply terminals must equal wait starts'
  [[ "$pr_total" -eq $((pr_expired + pr_refused + pr_proven + pr_unproven + pr_cancelled)) ]] || fail 'probe_reply_terminal_total must equal the probe reply terminals'
  [[ "$pr_total" -eq "$pr_accepted" ]] || fail 'probe_reply_terminal_total must equal accepted deliveries'
  [[ "$pr_proven" -le "$pr_synack" ]] || fail 'probe reply proven waits cannot exceed same-destination SYN-ACKs'
  [[ "$probe_class_sum" -eq "$pr_rejected" ]] || fail 'probe reply rejection classes must sum to probe_reply_same_destination_inbound_rejected'
  [[ "$pr_rejected" -le "$pr_arrivals" ]] || fail 'probe reply rejected arrivals cannot exceed inbound arrivals'
  [[ "$ack" -eq "$pr_proven" ]] || fail 'gateway_inbound_ack_seen must equal probe_reply_proven'
  [[ "$reply_deadline" -eq "$pr_unproven" ]] || fail 'gateway_reply_deadline_elapsed must equal probe_reply_unproven_deadline'
  [[ "$(numeric_field "$file" gateway_probe_unresolved)" -ge $((pr_expired + pr_refused + pr_cancelled)) ]] || fail 'gateway_probe_unresolved must cover probe reply lease expiry, refusal and cancellation'

  local echo_attempts echo_dial echo_refused echo_link echo_accepted echo_inbound echo_reply_deadline echo_unresolved echo_terminal_sum echo_class_sum echo_failures
  echo_attempts="$(numeric_field "$file" echo_attempts)"
  echo_dial="$(numeric_field "$file" echo_dial_requested)"
  echo_refused="$(numeric_field "$file" echo_dial_refused)"
  echo_link="$(numeric_field "$file" echo_link_established)"
  echo_accepted="$(numeric_field "$file" echo_delivery_accepted)"
  echo_inbound="$(numeric_field "$file" echo_inbound_received)"
  echo_reply_deadline="$(numeric_field "$file" echo_reply_deadline_elapsed)"
  echo_unresolved="$(numeric_field "$file" echo_unresolved)"
  [[ "$echo_attempts" -le 1 ]] || fail 'the echo runs at most once per window'
  echo_terminal_sum="$(sum_fields "$file" $ECHO_TERMINAL_FIELDS)"
  [[ "$echo_terminal_sum" -eq "$(numeric_field "$file" echo_terminal_total)" ]] || fail 'echo terminal fields must sum to echo_terminal_total'
  [[ "$echo_terminal_sum" -eq "$echo_attempts" ]] || fail 'echo terminal fields must sum to echo_attempts'
  echo_class_sum=0
  for label in $ECHO_LABELS; do
    c="$(class_count "$file" echo_terminal_class "$label")"
    [[ "$c" -eq "$(numeric_field "$file" "echo_$label")" ]] || fail "echo terminal class $label does not match its counter"
    echo_class_sum=$((echo_class_sum + c))
  done
  [[ "$echo_class_sum" -eq "$(numeric_field "$file" echo_terminal_total)" ]] || fail 'echo terminal classes must sum to echo_terminal_total'
  [[ $((echo_dial + echo_refused)) -le "$echo_attempts" ]] || fail 'echo dials cannot exceed attempts'
  [[ "$echo_link" -le "$echo_attempts" ]] || fail 'echo links cannot exceed attempts'
  [[ "$echo_accepted" -le "$echo_link" ]] || fail 'echo accepted deliveries cannot exceed echo links'
  echo_failures=$(( $(numeric_field "$file" echo_delivery_queue_full) + $(numeric_field "$file" echo_delivery_resource_denied) + $(numeric_field "$file" echo_delivery_no_active_session) + $(numeric_field "$file" echo_delivery_too_large) + $(numeric_field "$file" echo_delivery_deadline_elapsed) + $(numeric_field "$file" echo_delivery_cancelled) ))
  [[ $((echo_accepted + echo_failures + echo_unresolved)) -eq "$echo_link" ]] || fail 'echo link-established attempts must partition into accepted, delivery failure or unresolved'
  [[ $((echo_inbound + echo_reply_deadline)) -le "$echo_accepted" ]] || fail 'echo accepted-delivery terminals cannot exceed accepted deliveries'

  check_destination_rows "$file"
  check_gateway_prefixes "$file" "$prefixes"
  check_gateway_oracle "$file"
  check_return_path_oracle "$file"

  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "$file"; then
    fail 'evidence contains a URL, PEM material, or a full hash'
  fi
  if grep -E -q '[0-9]{1,3}[.][0-9]{1,3}[.][0-9]{1,3}[.][0-9]{1,3}' "$file"; then
    fail 'evidence carries an IPv4 literal'
  fi
  if grep -F -q 'caps=f' "$file"; then
    fail 'caps=f must be rejected'
  fi
}

self_test() {
  local dir
  dir="$(mktemp -d)"
  trap 'rm -rf "$dir"' RETURN

  must_reject() {
    local file="$1"
    local why="$2"
    if ( check_file "$file" ) 2>"$dir/err"; then
      echo "$why" >&2
      exit 1
    fi
  }

  set_field() {
    local file="$1" key="$2" value="$3"
    awk -v k="$key" -v v="$value" '
      {
        changed = 0
        for (i = 1; i <= NF; i++) {
          n = split($i, kv, "=")
          if (n == 2 && kv[1] == k) {
            $i = k "=" v
            changed = 1
          }
        }
        if (changed) print $0; else print
      }
    ' "$file" > "$file.tmp"
    mv "$file.tmp" "$file"
  }

  cat <<'EOF' >"$dir/pass.txt"
tier=ntcp2-return-path-boundary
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
page_retrieved=0
probe_prefixes=1
trial_streaming_sends_admitted=1
trial_streaming_sends_ssu2=0
trial_streaming_sends_refused=0
probe_attempts=1
gateway_router_info_missing=1
gateway_ntcp2_address_unusable=0
gateway_dial_requested=0
gateway_dial_request_refused=0
gateway_link_established=0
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
gateway_delivery_accepted=0
gateway_delivery_queue_full=0
gateway_delivery_resource_denied=0
gateway_delivery_no_active_session=0
gateway_delivery_too_large=0
gateway_delivery_deadline_elapsed=0
gateway_delivery_cancelled=0
gateway_inbound_ack_seen=0
gateway_reply_deadline_elapsed=0
gateway_probe_unresolved=0
terminal_total=1
trial_syn_sent=1
trial_syn_ack_seen=0
trial_request_sent=0
trial_deadline=0
gateway_oracle_cause=no_ntcp2_link
gateway_oracle_label=no_ntcp2_link_router_info_missing
inbound_considered=2
inbound_phase_gated=0
inbound_non_tunnel_body=0
inbound_outcome_cell_accepted=0
inbound_outcome_database_store_complete=0
inbound_outcome_database_search_reply_complete=0
inbound_outcome_delivery_status_complete=0
inbound_outcome_garlic_complete=1
inbound_error_unknown_tunnel=1
inbound_error_invalid_tunnel=0
inbound_error_endpoint_role=0
inbound_error_codec=0
inbound_error_unsupported_body=0
inbound_error_expired=0
inbound_error_no_active_inbound=0
inbound_outcome_total=1
inbound_error_total=1
inbound_partition_total=2
garlic_recovered=1
garlic_dispatch_unavailable=0
garlic_queue_full=0
garlic_discarded_before_dispatch=0
garlic_dispatch_reports=1
garlic_dispatch_refused=0
garlic_authenticated=1
garlic_rejected_total=0
payloads_dequeued=1
streaming_packets_accepted=1
streaming_rejected=0
synack_observed=1
synack_accepted=1
datagrams_accepted=0
probe_reply_accepted_deliveries=0
probe_reply_accepted_valid_lease=0
probe_reply_lease_expired_at_delivery=0
probe_reply_wait_starts=0
probe_reply_wait_refused=0
probe_reply_proven=0
probe_reply_unproven_deadline=0
probe_reply_cancelled=0
probe_reply_same_destination_synack_seen=0
probe_reply_other_destination_synack_ignored=0
probe_reply_pre_delivery_synack_ignored=0
probe_reply_same_destination_inbound_arrivals=0
probe_reply_same_destination_inbound_rejected=0
probe_reply_terminal_total=0
echo_attempts=1
echo_dial_requested=0
echo_link_established=1
echo_delivery_accepted=1
echo_router_info_missing=0
echo_ntcp2_address_unusable=0
echo_dial_refused=0
echo_dial_deadline_elapsed=0
echo_delivery_queue_full=0
echo_delivery_resource_denied=0
echo_delivery_no_active_session=0
echo_delivery_too_large=0
echo_delivery_deadline_elapsed=0
echo_delivery_cancelled=0
echo_inbound_received=0
echo_late_dropped=0
echo_inbound_mismatch=0
echo_reply_deadline_elapsed=1
echo_cancelled=0
echo_unresolved=0
echo_terminal_total=1
destination_prefix=2c3d4e5f syn_sent=1 syn_ack_seen=0 request_sent=0 deadline=0 inbound_arrivals=1 rejected_total=0
inbound_outcome_class=cell_accepted count=0
inbound_outcome_class=database_store_complete count=0
inbound_outcome_class=database_search_reply_complete count=0
inbound_outcome_class=delivery_status_complete count=0
inbound_outcome_class=garlic_complete count=1
inbound_error_class=unknown_tunnel count=1
inbound_error_class=invalid_tunnel count=0
inbound_error_class=endpoint_role count=0
inbound_error_class=codec count=0
inbound_error_class=unsupported_body count=0
inbound_error_class=expired count=0
inbound_error_class=no_active_inbound count=0
echo_terminal_class=router_info_missing count=0
echo_terminal_class=ntcp2_address_unusable count=0
echo_terminal_class=dial_refused count=0
echo_terminal_class=dial_deadline_elapsed count=0
echo_terminal_class=delivery_queue_full count=0
echo_terminal_class=delivery_resource_denied count=0
echo_terminal_class=delivery_no_active_session count=0
echo_terminal_class=delivery_too_large count=0
echo_terminal_class=delivery_deadline_elapsed count=0
echo_terminal_class=delivery_cancelled count=0
echo_terminal_class=inbound_received count=0
echo_terminal_class=reply_deadline_elapsed count=1
echo_terminal_class=cancelled count=0
echo_terminal_class=unresolved count=0
garlic_rejection_class=structural count=0
garlic_rejection_class=session_tag count=0
garlic_rejection_class=ecies_authentication count=0
garlic_rejection_class=ecies_other count=0
garlic_rejection_class=payload count=0
garlic_rejection_class=missing_sender_leaseset2 count=0
garlic_rejection_class=leaseset2_signature count=0
garlic_rejection_class=leaseset2_freshness count=0
garlic_rejection_class=leaseset2_destination count=0
garlic_rejection_class=leaseset2_key_policy count=0
garlic_rejection_class=leaseset2_blinded_policy count=0
garlic_rejection_class=leaseset2_crypto count=0
garlic_rejection_class=leaseset2_crypto_protocol count=0
garlic_rejection_class=leaseset2_unsupported_signature_type count=0
garlic_rejection_class=leaseset2_crypto_key count=0
garlic_rejection_class=leaseset2_size count=0
garlic_rejection_class=sender_key_mismatch count=0
garlic_rejection_class=unknown_destination count=0
garlic_rejection_class=other count=0
probe_reply_rejection_class=structural count=0
probe_reply_rejection_class=session_tag count=0
probe_reply_rejection_class=ecies_authentication count=0
probe_reply_rejection_class=ecies_other count=0
probe_reply_rejection_class=payload count=0
probe_reply_rejection_class=missing_sender_leaseset2 count=0
probe_reply_rejection_class=leaseset2_signature count=0
probe_reply_rejection_class=leaseset2_freshness count=0
probe_reply_rejection_class=leaseset2_destination count=0
probe_reply_rejection_class=leaseset2_key_policy count=0
probe_reply_rejection_class=leaseset2_blinded_policy count=0
probe_reply_rejection_class=leaseset2_crypto count=0
probe_reply_rejection_class=leaseset2_crypto_protocol count=0
probe_reply_rejection_class=leaseset2_unsupported_signature_type count=0
probe_reply_rejection_class=leaseset2_crypto_key count=0
probe_reply_rejection_class=leaseset2_size count=0
probe_reply_rejection_class=sender_key_mismatch count=0
probe_reply_rejection_class=unknown_destination count=0
probe_reply_rejection_class=other count=0
oracle_outcome=no_ntcp2_link_router_info_missing
oracle_positive=0
gateway_prefix=9a8b7c6d probe_attempts=1 gateway_router_info_missing=1 gateway_ntcp2_address_unusable=0 gateway_dial_requested=0 gateway_dial_request_refused=0 gateway_link_established=0 gateway_dial_deadline_elapsed=0 gateway_termination_received=0 gateway_termination_normal=0 gateway_termination_banned=0 gateway_termination_clock_skew=0 gateway_termination_incompatible_options=0 gateway_termination_incompatible_signature_type=0 gateway_termination_router_info_signature_failure=0 gateway_termination_router_info_static_key_failure=0 gateway_termination_other=0 gateway_termination_unobserved=0 gateway_delivery_accepted=0 gateway_delivery_queue_full=0 gateway_delivery_resource_denied=0 gateway_delivery_no_active_session=0 gateway_delivery_too_large=0 gateway_delivery_deadline_elapsed=0 gateway_delivery_cancelled=0 gateway_inbound_ack_seen=0 gateway_reply_deadline_elapsed=0 gateway_probe_unresolved=0 terminal_total=1
EOF
  check_file "$dir/pass.txt"

  cp "$dir/pass.txt" "$dir/pass-control.txt"
  set_field "$dir/pass-control.txt" gateway_router_info_missing 0
  set_field "$dir/pass-control.txt" gateway_dial_requested 1
  set_field "$dir/pass-control.txt" gateway_link_established 1
  set_field "$dir/pass-control.txt" gateway_delivery_no_active_session 1
  set_field "$dir/pass-control.txt" gateway_oracle_cause unresolved
  set_field "$dir/pass-control.txt" gateway_oracle_label unresolved
  set_field "$dir/pass-control.txt" echo_inbound_received 1
  set_field "$dir/pass-control.txt" echo_reply_deadline_elapsed 0
  set_field "$dir/pass-control.txt" oracle_outcome own-gateway-return-path-proven
  set_field "$dir/pass-control.txt" oracle_positive 1
  sed -i 's/^echo_terminal_class=inbound_received count=0$/echo_terminal_class=inbound_received count=1/; s/^echo_terminal_class=reply_deadline_elapsed count=1$/echo_terminal_class=reply_deadline_elapsed count=0/' "$dir/pass-control.txt"
  check_file "$dir/pass-control.txt"

  cp "$dir/pass.txt" "$dir/pass-obep.txt"
  set_field "$dir/pass-obep.txt" gateway_router_info_missing 0
  set_field "$dir/pass-obep.txt" gateway_dial_requested 1
  set_field "$dir/pass-obep.txt" gateway_link_established 1
  set_field "$dir/pass-obep.txt" gateway_delivery_accepted 1
  set_field "$dir/pass-obep.txt" gateway_inbound_ack_seen 1
  set_field "$dir/pass-obep.txt" gateway_oracle_cause remote_obep_leg
  set_field "$dir/pass-obep.txt" gateway_oracle_label remote_obep_leg
  set_field "$dir/pass-obep.txt" probe_reply_accepted_deliveries 1
  set_field "$dir/pass-obep.txt" probe_reply_accepted_valid_lease 1
  set_field "$dir/pass-obep.txt" probe_reply_wait_starts 1
  set_field "$dir/pass-obep.txt" probe_reply_proven 1
  set_field "$dir/pass-obep.txt" probe_reply_same_destination_synack_seen 1
  set_field "$dir/pass-obep.txt" probe_reply_same_destination_inbound_arrivals 1
  set_field "$dir/pass-obep.txt" probe_reply_terminal_total 1
  set_field "$dir/pass-obep.txt" trial_syn_ack_seen 1
  set_field "$dir/pass-obep.txt" trial_request_sent 1
  set_field "$dir/pass-obep.txt" syn_ack_seen 1
  set_field "$dir/pass-obep.txt" request_sent 1
  set_field "$dir/pass-obep.txt" echo_inbound_received 1
  set_field "$dir/pass-obep.txt" echo_reply_deadline_elapsed 0
  set_field "$dir/pass-obep.txt" oracle_outcome own-obep-leg-observed
  set_field "$dir/pass-obep.txt" oracle_positive 1
  sed -i 's/^echo_terminal_class=inbound_received count=0$/echo_terminal_class=inbound_received count=1/; s/^echo_terminal_class=reply_deadline_elapsed count=1$/echo_terminal_class=reply_deadline_elapsed count=0/' "$dir/pass-obep.txt"
  check_file "$dir/pass-obep.txt"

  grep -v '^echo_attempts=' "$dir/pass.txt" > "$dir/missing-counter.txt"
  must_reject "$dir/missing-counter.txt" 'a missing counter must be rejected'
  grep -v '^echo_terminal_class=reply_deadline_elapsed count=1$' "$dir/pass.txt" > "$dir/missing-class.txt"
  must_reject "$dir/missing-class.txt" 'a missing class row must be rejected'
  grep -v '^destination_prefix=' "$dir/pass.txt" > "$dir/missing-destination.txt"
  must_reject "$dir/missing-destination.txt" 'a missing destination row must be rejected'
  grep -v '^gateway_prefix=' "$dir/pass.txt" > "$dir/missing-prefix.txt"
  must_reject "$dir/missing-prefix.txt" 'a missing gateway prefix row must be rejected'

  cp "$dir/pass.txt" "$dir/forced-positive.txt"
  set_field "$dir/forced-positive.txt" oracle_outcome own-gateway-return-path-proven
  set_field "$dir/forced-positive.txt" oracle_positive 1
  must_reject "$dir/forced-positive.txt" 'a forced positive without echo must be rejected'
  cp "$dir/pass.txt" "$dir/forced-flag.txt"
  set_field "$dir/forced-flag.txt" oracle_positive 1
  must_reject "$dir/forced-flag.txt" 'a forced positive flag must be rejected'
  cp "$dir/pass.txt" "$dir/forced-cause.txt"
  set_field "$dir/forced-cause.txt" gateway_oracle_cause gateway_rejected
  set_field "$dir/forced-cause.txt" gateway_oracle_label gateway_rejected_queue_full
  must_reject "$dir/forced-cause.txt" 'a forced gateway rejection without a live link must be rejected'
  cp "$dir/pass-obep.txt" "$dir/forced-live-reject.txt"
  set_field "$dir/forced-live-reject.txt" gateway_oracle_cause gateway_rejected
  set_field "$dir/forced-live-reject.txt" gateway_oracle_label gateway_rejected_queue_full
  must_reject "$dir/forced-live-reject.txt" 'a forced gateway rejection without a refusal counter must be rejected'
  cp "$dir/pass.txt" "$dir/wrong-subreason.txt"
  set_field "$dir/wrong-subreason.txt" gateway_router_info_missing 0
  set_field "$dir/wrong-subreason.txt" gateway_ntcp2_address_unusable 1
  must_reject "$dir/wrong-subreason.txt" 'a wrong no-NTCP2-link sub-reason must be rejected'
  cp "$dir/pass.txt" "$dir/no-subreason.txt"
  set_field "$dir/no-subreason.txt" gateway_router_info_missing 0
  set_field "$dir/no-subreason.txt" gateway_probe_unresolved 1
  must_reject "$dir/no-subreason.txt" 'a no_ntcp2_link_router_info_missing label with missing=0 must be rejected'
  cp "$dir/pass-obep.txt" "$dir/forced-obep.txt"
  set_field "$dir/forced-obep.txt" probe_reply_same_destination_synack_seen 0
  must_reject "$dir/forced-obep.txt" 'a forced own-obep-leg outcome without a same-destination SYN-ACK must be rejected'

  cp "$dir/pass.txt" "$dir/bad-total.txt"
  sed -i 's/^terminal_total=1$/terminal_total=2/' "$dir/bad-total.txt"
  must_reject "$dir/bad-total.txt" 'an unbalanced gateway terminal total must be rejected'
  cp "$dir/pass.txt" "$dir/bad-row.txt"
  sed -i '/^gateway_prefix=/s/ terminal_total=1$/ terminal_total=2/' "$dir/bad-row.txt"
  must_reject "$dir/bad-row.txt" 'an unbalanced gateway prefix row must be rejected'
  cp "$dir/pass.txt" "$dir/bad-prefix-sum.txt"
  sed -i '/^gateway_prefix=/s/ gateway_router_info_missing=1 / gateway_router_info_missing=0 /' "$dir/bad-prefix-sum.txt"
  must_reject "$dir/bad-prefix-sum.txt" 'a gateway prefix row that does not add up to the aggregate must be rejected'
  cp "$dir/pass.txt" "$dir/bad-inbound.txt"
  sed -i 's/^inbound_considered=2$/inbound_considered=3/' "$dir/bad-inbound.txt"
  must_reject "$dir/bad-inbound.txt" 'an unbalanced inbound partition must be rejected'
  cp "$dir/pass.txt" "$dir/bad-inbound-class.txt"
  sed -i 's/^inbound_outcome_class=garlic_complete count=1$/inbound_outcome_class=garlic_complete count=0/' "$dir/bad-inbound-class.txt"
  must_reject "$dir/bad-inbound-class.txt" 'an inbound class row that does not match its counter must be rejected'
  cp "$dir/pass.txt" "$dir/bad-garlic.txt"
  set_field "$dir/bad-garlic.txt" garlic_recovered 0
  must_reject "$dir/bad-garlic.txt" 'a garlic recovered count that does not match garlic_complete must be rejected'
  cp "$dir/pass-obep.txt" "$dir/bad-probe-reply.txt"
  set_field "$dir/bad-probe-reply.txt" probe_reply_terminal_total 0
  must_reject "$dir/bad-probe-reply.txt" 'an unbalanced probe-reply terminal total must be rejected'
  cp "$dir/pass.txt" "$dir/bad-echo.txt"
  set_field "$dir/bad-echo.txt" echo_reply_deadline_elapsed 0
  must_reject "$dir/bad-echo.txt" 'an echo terminal that does not sum to echo_attempts must be rejected'
  cp "$dir/pass.txt" "$dir/bad-destination.txt"
  set_field "$dir/bad-destination.txt" request_sent 1
  must_reject "$dir/bad-destination.txt" 'a destination request without a SYN-ACK must be rejected'

  cp "$dir/pass.txt" "$dir/url.txt"
  echo 'http://example.i2p/hosts.txt' >> "$dir/url.txt"
  must_reject "$dir/url.txt" 'a URL must be rejected'
  cp "$dir/pass.txt" "$dir/hash.txt"
  echo 'first_hop=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' >> "$dir/hash.txt"
  must_reject "$dir/hash.txt" 'a full hash must be rejected'
  cp "$dir/pass.txt" "$dir/ip.txt"
  echo 'host=203.0.113.7' >> "$dir/ip.txt"
  must_reject "$dir/ip.txt" 'an IPv4 literal must be rejected'
  cp "$dir/pass.txt" "$dir/keyblock.txt"
  echo '-----BEGIN PRIVATE KEY-----' >> "$dir/keyblock.txt"
  must_reject "$dir/keyblock.txt" 'a PEM key block must be rejected'
  cp "$dir/pass.txt" "$dir/caps-flag.txt"
  echo 'caps=f' >> "$dir/caps-flag.txt"
  must_reject "$dir/caps-flag.txt" 'caps=f must be rejected'
  sed 's/^local_caps_f=0$/local_caps_f=1/' "$dir/pass.txt" > "$dir/caps.txt"
  must_reject "$dir/caps.txt" 'a local caps=f flag must be rejected'
}

if [[ $# -ge 1 ]]; then
  if [[ "$1" == '--self-test' ]]; then
    self_test
    exit 0
  fi
fi
[[ $# -eq 1 ]] || fail 'usage: $0 --self-test | $0 <evidence-file>'
check_file "$1"
