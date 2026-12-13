#!/usr/bin/env bash
# One transit window on the integrated public identity.
#
# This is Plan 592's reproduction of the transit window: one process, one
# router identity, the data directory Plan 589 passed, exploration on in
# an overlay derived from the committed trial file, participation on, and
# the indexer and the floodfill role off. The gate is the integration
# proof Plan 589 recorded (identity, post-load baseline, an installed
# exploratory tunnel, and at least three floodfills that were not in the
# post-load snapshot). The observation starts at the gate, lasts one
# hour, and is never extended.
#
#   bash tests/integration/network-participation/run-transit-window.sh --self-test
#   bash tests/integration/network-participation/run-transit-window.sh \
#     --data-dir <dir> --creator-public
#
# The output is the sanitized key=value set only: 8-character prefixes
# and counts, never a full hash, never a host token, never a URL. A
# blocked window prints blocked=<name> plus the same fields with the
# transit counters at zero and exits 3; a window that cannot support the
# plan prints FAILED: <reason> on stderr and exits 1. Neither output is
# evidence by itself: the operator writes the evidence file from it and
# runs the evidence checker on that file.
#
# Two fields are derived rather than measured, and the closure record
# states both:
#
# - bandwidth_letter is the class the overlay's enforced rates imply,
#   computed with the threshold table in i2pr-netdb's
#   BandwidthClass::from_configured_rates. Plan 592 forbids a new
#   production field for it, and the published record is not readable
#   without the indexer, so the driver records the two rates it enforced
#   and the checker recomputes the letter instead of trusting it.
# - peer_scope is the operator's attestation that the peer that sent the
#   build is a public router. The transit log records only an
#   8-character prefix, so this driver defaults to unverified and prints
#   public only when --creator-public is passed.
set -euo pipefail

TIER="ntcp2-transit"
TRIAL="docs/operations/public-trial/i2pr.toml"
BINARY="target/debug/i2pr"
DATA_DIR="/home/sugarwookie/.local/share/i2pr-public-trial"
RUN_DIR=""
WINDOW_SECONDS=3600
GATE_DEADLINE_SECONDS=1800
STARTUP_DEADLINE_SECONDS=300
# The daemon allows existing transport sessions up to ten minutes on the
# first signal (SERVICE_RETIREMENT_TARGET, logged as allowance_secs=600)
# and only then stops the supervisor with its own 30-second deadline. A
# drain shorter than that allowance would kill a slow but legitimate
# retirement and report it as a hang, so the drain covers the allowance
# plus the supervisor deadline plus a minute of margin. Plan 593 learned
# this the hard way.
DRAIN_DEADLINE_SECONDS=720
BANDWIDTH_BYTES_PER_SECOND=131072
BANDWIDTH_SHARE_PERCENT=100
CREATOR_PUBLIC=0
SELF_TEST=0

POST_LOAD_MESSAGE="netdb baseline captured after cache reload and reseed"
GROWTH_MESSAGE="new floodfill RouterInfo stored after post-load baseline"
ACCEPT_MESSAGE="unsolicited transit build accepted"
FORWARD_MESSAGE="unsolicited transit tunnel data forwarded"
# The publication tick's classed dual-transport install. A run whose log
# never carries it published a classless record, so Plan 592 section 4.2
# cannot be claimed from that run: the letter is derived from the
# enforced rates, and this line is the only observation of the record
# that actually carries it.
INSTALL_MESSAGE="public_ntcp2_address_installed"
POSTURE_REFUSAL_MESSAGE="the validated peer set is empty"
NO_OWNER_MESSAGE="the transit data-plane owner was not installed"
SHUTDOWN_LINE="router shutdown cleanly"

BOTTLENECK_KIB=$(( BANDWIDTH_BYTES_PER_SECOND / 1024 ))

usage() {
  echo "usage: $0 --self-test"
  echo "       $0 [--data-dir <dir>] [--seconds <n>] [--trial <file>]"
  echo "          [--binary <path>] [--run-dir <dir>] [--startup-deadline <n>]"
  echo "          [--gate-deadline <n>] [--creator-public]"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --self-test) SELF_TEST=1; shift ;;
    --data-dir) DATA_DIR="$2"; shift 2 ;;
    --trial) TRIAL="$2"; shift 2 ;;
    --binary) BINARY="$2"; shift 2 ;;
    --run-dir) RUN_DIR="$2"; shift 2 ;;
    --seconds) WINDOW_SECONDS="$2"; shift 2 ;;
    --startup-deadline) STARTUP_DEADLINE_SECONDS="$2"; shift 2 ;;
    --gate-deadline) GATE_DEADLINE_SECONDS="$2"; shift 2 ;;
    --creator-public) CREATOR_PUBLIC=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

fail() {
  echo "FAILED: $*" >&2
  exit 1
}

# Writes a copy of a log with ANSI colour sequences stripped. The
# formatter always emits colour, even when stdout is a file, so every
# field parse reads this copy rather than the raw log.
decolor_log() {
  sed -E 's/\x1B\[[0-9;]*[A-Za-z]//g' "$1" >"$1.clean"
}

# Strips the quotes the tracing field formatter puts around
# Debug-rendered string fields, so direction="inbound" parses as
# direction=inbound. Numeric and percent-rendered fields are already
# bare; removing quotes is a no-op for them.
normalize_log() {
  tr -d '"' <"$1" >"$1.norm"
  mv "$1.norm" "$1"
}

refresh() {
  decolor_log "$1"
  normalize_log "$1.clean"
}

# Prints the value of an exact name=value field on the first line that
# carries one. The field must start the token, so post_load_cache_count=
# never answers a request for cache_loaded_count=.
field_value() {
  awk -v name="$2" '
    {
      for (i = 1; i <= NF; i++) {
        if (index($i, name "=") == 1) {
          print substr($i, length(name) + 2)
          exit
        }
      }
    }
  ' "$1"
}

# Prints every 8-hex value of an exact floodfill_prefix= field on a line
# whose text contains the supplied message.
prefixes_on() {
  awk -v message="$2" '
    index($0, message) == 0 { next }
    {
      for (i = 1; i <= NF; i++) {
        if (index($i, "floodfill_prefix=") == 1) {
          value = substr($i, index($i, "=") + 1)
          if (length(value) == 8 && value ~ /^[0-9a-f]+$/) { print value }
        }
      }
    }
  ' "$1"
}

# Prints the last new_floodfills= counter on a growth line, or 0.
growth_count() {
  awk -v message="$GROWTH_MESSAGE" '
    index($0, message) == 0 { next }
    {
      for (i = 1; i <= NF; i++) {
        if (index($i, "new_floodfills=") == 1) { last = substr($i, 16) }
      }
    }
    END { if (last == "") { print 0 } else { print last } }
  ' "$1"
}

# Prints the line number at which the integration gate holds: the later
# of the installed exploratory tunnel and the third floodfill stored
# after the post-load baseline. Nothing when the log never reaches it.
gate_lineno() {
  local tunnel growth
  tunnel="$(grep -n 'exploratory tunnel installed' "$1" 2>/dev/null \
    | head -n1 | cut -d: -f1)"
  growth="$(awk -v message="$GROWTH_MESSAGE" '
    index($0, message) == 0 { next }
    {
      for (i = 1; i <= NF; i++) {
        if (index($i, "new_floodfills=") == 1 && substr($i, 16) + 0 >= 3) {
          print NR
          exit
        }
      }
    }
  ' "$1")"
  [ -n "$tunnel" ] || return 0
  [ -n "$growth" ] || return 0
  if [ "$growth" -gt "$tunnel" ]; then echo "$growth"; else echo "$tunnel"; fi
}

# Prints the first line of the graceful shutdown, or 0. Plan 592 section
# 8 does not count an accept or a forward after shutdown starts, and the
# daemon keeps its sessions up for a ten-minute retirement allowance.
shutdown_lineno() {
  local line
  line="$(grep -n 'during graceful shutdown' "$1" 2>/dev/null \
    | head -n1 | cut -d: -f1)"
  if [ -n "$line" ]; then echo "$line"; else echo 0; fi
}

# Prints the line number of the first classed NTCP2 dual-transport
# install before shutdown starts, or nothing. The install runs inside
# each publication tick, so its first occurrence is normally before the
# gate; a line printed after the signal belongs to a record the window
# did not publish, and is not counted.
install_lineno() {
  awk -v message="$INSTALL_MESSAGE" -v limit="$2" '
    limit > 0 && NR >= limit { next }
    index($0, message) == 0 { next }
    { print NR; exit }
  ' "$1"
}

# Prints the line number of the first accepted inbound NTCP2 build after
# the gate and before shutdown, or nothing. A refused build, an SSU2
# build, a build this router created, a pre-gate build, and a build
# admitted after the signal are all invisible here: this is the single
# admit shape the plan may count, inside the one window it may count.
accept_lineno() {
  awk -v message="$ACCEPT_MESSAGE" -v gate="$2" -v limit="$3" '
    NR <= gate { next }
    limit > 0 && NR >= limit { next }
    index($0, message) == 0 { next }
    index($0, "direction=inbound") == 0 { next }
    index($0, "transport=ntcp2") == 0 { next }
    index($0, "build_accepted=1") == 0 { next }
    { print NR; exit }
  ' "$1"
}

# Prints the 8-character creator prefix on that accepted line.
creator_prefix() {
  sed -n "$2"p "$1" | tr ' ' '\n' \
    | awk '/^peer_hash_prefix=/ { print substr($0, 18); exit }'
}

# Prints the line number of the first cell forwarded for one peer after
# the accept and before shutdown, or nothing. The forward is a separate
# log line on the same session.
forward_lineno() {
  awk -v message="$FORWARD_MESSAGE" -v limit="$2" -v prefix="peer_hash_prefix=$3" \
    -v accept="$4" '
    NR <= accept { next }
    limit > 0 && NR >= limit { next }
    index($0, message) == 0 { next }
    index($0, prefix) == 0 { next }
    { print NR; exit }
  ' "$1"
}

# Matches BandwidthClass::from_configured_rates: integer KiB per second,
# integer share, first-match thresholds.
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

peer_scope() {
  if [ "$CREATOR_PUBLIC" -eq 1 ]; then echo public; else echo unverified; fi
}

# Prints the shared window fields and exits 3 with a blocked outcome. A
# blocked window is a real result, not a driver defect: Plan 592 section
# 15 records it as blocked-no-unsolicited-build (or the matching name).
blocked_out() {
  local name="$1"
  local accepted="$2"
  local prefix="$3"
  local letter
  letter="$(class_letter "$BOTTLENECK_KIB" "$BANDWIDTH_SHARE_PERCENT")"
  printf 'blocked=%s\n' "$name"
  printf 'tier=%s\n' "$TIER"
  printf 'direction=inbound\n'
  printf 'transport=ntcp2\n'
  printf 'window=after-integration\n'
  printf 'integration_gate=1\n'
  printf 'bandwidth_letter=%s\n' "$letter"
  printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
  printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
  printf 'public_ntcp2_class_install=%s\n' "$CLASS_INSTALL"
  printf 'peer_scope=%s\n' "$(peer_scope)"
  printf 'participation_default=0\n'
  printf 'local_caps_f=0\n'
  printf 'second_router=0\n'
  printf 'published_lan_host=0\n'
  printf 'window_seconds=%s\n' "$WINDOW_SECONDS"
  printf 'shutdown=1\n'
  if [ "$accepted" -eq 1 ]; then
    printf 'build_accepted=1\n'
    printf 'tunnel_data_forwarded=0\n'
    printf 'creator_prefix=%s\n' "$prefix"
  else
    printf 'build_accepted=0\n'
    printf 'tunnel_data_forwarded=0\n'
  fi
  exit 3
}

# Summarizes one sanitized log. Exits 0 with the pass field set, 3 with
# a blocked field set, or 1 when the log cannot support the plan.
summarize() {
  local log="$1"
  [ -f "$log" ] || fail "the log is missing: $log"
  refresh "$log"
  local clean="$log.clean"

  local prefix baseline
  prefix="$(field_value "$clean" router_prefix)"
  [[ "$prefix" =~ ^[0-9a-f]{8}$ ]] || fail "identity-missing"
  baseline="$(field_value "$clean" post_load_cache_count)"
  [[ "$baseline" =~ ^[0-9]+$ ]] || fail "baseline-missing"

  # Plan 589 section 4: the early stops still govern the run. Zero new
  # floodfills is exploration-not-growing; under three at the thirty
  # minute budget is exploration-slow, which 589 records as a blocked
  # close. The detector must also have sent a lookup by then.
  grep -q 'exploratory tunnel installed' "$clean" || fail "not-integrating"
  grep -q 'exploratory DatabaseLookup sent' "$clean" || fail "not-integrating"
  local growth distinct
  growth="$(growth_count "$clean")"
  distinct="$(prefixes_on "$clean" "$GROWTH_MESSAGE" | sort -u | grep -c . || true)"
  [ "$growth" -eq "$distinct" ] || fail "growth-not-attributable"
  if [ "$growth" -lt 3 ]; then
    if [ "$growth" -eq 0 ]; then
      fail "exploration-not-growing"
    fi
    fail "exploration-slow"
  fi

  grep -qx "$SHUTDOWN_LINE" "$clean" || fail "no clean shutdown"

  local letter
  letter="$(class_letter "$BOTTLENECK_KIB" "$BANDWIDTH_SHARE_PERCENT")"

  local gate shutdown
  gate="$(gate_lineno "$clean")"
  [ -n "$gate" ] || fail "not-integrating"
  shutdown="$(shutdown_lineno "$clean")"

  # Plan 592 section 4.2 is about the record the run publishes. The
  # letter is derived from the enforced rates, so the install line is
  # what makes it an observation rather than a derivation.
  CLASS_INSTALL=0
  if [ -n "$(install_lineno "$clean" "$shutdown")" ]; then
    CLASS_INSTALL=1
  fi

  local accept creator forward
  accept="$(accept_lineno "$clean" "$gate" "$shutdown")"
  if [ -z "$accept" ]; then
    # Plan 592 section 8: a posture refusal is its own name, and an
    # hour with no inbound build is not a protocol failure.
    if grep -q "$POSTURE_REFUSAL_MESSAGE" "$clean" \
      || grep -q "$NO_OWNER_MESSAGE" "$clean"; then
      blocked_out "participation-refused" 0 ""
    fi
    blocked_out "no-unsolicited-build" 0 ""
  fi
  creator="$(creator_prefix "$clean" "$accept")"
  [[ "$creator" =~ ^[0-9a-f]{8}$ ]] || fail "creator-prefix-missing"
  forward="$(forward_lineno "$clean" "$shutdown" "$creator" "$accept")"
  if [ -z "$forward" ]; then
    blocked_out "no-tunnel-data" 1 "$creator"
  fi

  printf 'tier=%s\n' "$TIER"
  printf 'direction=inbound\n'
  printf 'transport=ntcp2\n'
  printf 'build_accepted=1\n'
  printf 'tunnel_data_forwarded=1\n'
  printf 'creator_prefix=%s\n' "$creator"
  printf 'peer_scope=%s\n' "$(peer_scope)"
  printf 'integration_gate=1\n'
  printf 'window=after-integration\n'
  printf 'bandwidth_letter=%s\n' "$letter"
  printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
  printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
  printf 'public_ntcp2_class_install=%s\n' "$CLASS_INSTALL"
  printf 'participation_default=0\n'
  printf 'local_caps_f=0\n'
  printf 'second_router=0\n'
  printf 'published_lan_host=0\n'
  printf 'window_seconds=%s\n' "$WINDOW_SECONDS"
  printf 'shutdown=1\n'
  exit 0
}

# Derives the run overlay from the committed trial file. The committed
# file stays unedited; the overlay adds the two netdb switches, the
# enforced bandwidth policy, and the participation posture, and nothing
# else.
prepare_overlay() {
  local trial="$1"
  local overlay="$2"
  [ -f "$trial" ] || fail "the trial file is missing"
  grep -qx '\[netdb\]' "$trial" || fail "the trial file has no netdb table"
  grep -qx '\[floodfill\]' "$trial" || fail "the trial file has no floodfill table"
  if grep -qE '^[[:space:]]*exploration_enabled[[:space:]]*=' "$trial"; then
    fail "the committed trial file must leave exploration unset"
  fi
  if grep -qE '^\[bandwidth\]' "$trial"; then
    fail "the committed trial file must leave bandwidth unset"
  fi
  if grep -qE '^\[transit\]' "$trial"; then
    fail "the committed trial file must leave transit unset"
  fi
  if ! grep -A1 '^\[floodfill\]$' "$trial" | grep -qx 'enabled = false'; then
    fail "the committed trial file must leave the floodfill role off"
  fi
  if [ "$(grep -cE '^publish_bound_address = false$' "$trial")" -lt 2 ]; then
    fail "the committed trial file must withhold both bound addresses"
  fi
  awk -v data_dir="$DATA_DIR" '
    $0 == "[netdb]" {
      print
      print "routing_table_enabled = true"
      print "exploration_enabled = true"
      next
    }
    data_dir != "" && $0 ~ /^[[:space:]]*data_dir[[:space:]]*=/ {
      print "data_dir = \"" data_dir "\""
      next
    }
    { print }
  ' "$trial" >"$overlay"
  grep -qx 'exploration_enabled = true' "$overlay" \
    || fail "the overlay did not gain exploration"
  printf '\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = %s\noutbound_bytes_per_second = %s\nshare_percent = %s\n' \
    "$BANDWIDTH_BYTES_PER_SECOND" "$BANDWIDTH_BYTES_PER_SECOND" \
    "$BANDWIDTH_SHARE_PERCENT" >>"$overlay"
  printf '\n[transit]\nparticipation = true\n' >>"$overlay"
  grep -qx 'participation = true' "$overlay" \
    || fail "the overlay did not gain participation"
}

preflight() {
  [ -d "$DATA_DIR" ] || fail "the data directory is missing"
  [ -f "$DATA_DIR/router.identity" ] || fail "the data directory has no router identity"
  [ -x "$BINARY" ] || fail "the router binary is missing: $BINARY"
  grep -qE '^[[:space:]]*data_dir[[:space:]]*=' "$TRIAL" \
    || fail "the trial file names no data directory"
  [ -n "$RUN_DIR" ] || RUN_DIR="$(mktemp -d)"
  mkdir -p "$RUN_DIR"
}

# A zombie child keeps answering kill -0, so liveness reads the process
# state rather than only the pid.
process_alive() {
  local pid="$1"
  local state
  [ -r "/proc/$pid/stat" ] || return 1
  state="$(awk '{ print $3 }' "/proc/$pid/stat")"
  [ "$state" != "Z" ]
}

stop_now() {
  local pid="$1"
  kill -TERM "$pid" 2>/dev/null || true
  local deadline=$((SECONDS + DRAIN_DEADLINE_SECONDS))
  while process_alive "$pid"; do
    if [ "$SECONDS" -ge "$deadline" ]; then
      kill -KILL "$pid" 2>/dev/null || true
      return 1
    fi
    sleep 1
  done
  wait "$pid" 2>/dev/null || true
  return 0
}

run_window() {
  local log="$1"
  echo "launching: $BINARY run --config $OVERLAY" >&2
  "$BINARY" run --config "$OVERLAY" >"$log" 2>&1 &
  local pid=$!
  local start=$SECONDS

  local deadline=$((SECONDS + STARTUP_DEADLINE_SECONDS))
  while :; do
    refresh "$log"
    if grep -q "$POST_LOAD_MESSAGE" "$log.clean" 2>/dev/null; then
      break
    fi
    if ! process_alive "$pid"; then
      fail "the router exited before the post-load baseline"
    fi
    if [ "$SECONDS" -ge "$deadline" ]; then
      stop_now "$pid" || true
      fail "the post-load baseline was not reached"
    fi
    sleep 1
  done
  echo "baseline reached; waiting for the integration gate" >&2

  local phase=$SECONDS
  local gate=0
  local gate_seconds=0
  while [ "$gate" -eq 0 ]; do
    refresh "$log"
    if ! process_alive "$pid"; then
      fail "the router exited before the integration gate"
    fi
    local elapsed=$((SECONDS - phase))
    if [ "$elapsed" -ge 300 ]; then
      if ! grep -q 'exploratory tunnel installed' "$log.clean" \
        || ! grep -q 'exploratory DatabaseLookup sent' "$log.clean"; then
        stop_now "$pid" || true
        fail "not-integrating"
      fi
    fi
    if [ "$elapsed" -ge 900 ] && [ "$(growth_count "$log.clean")" -eq 0 ]; then
      stop_now "$pid" || true
      fail "exploration-not-growing"
    fi
    local growth distinct
    growth="$(growth_count "$log.clean")"
    distinct="$(prefixes_on "$log.clean" "$GROWTH_MESSAGE" | sort -u | grep -c . || true)"
    if [ "$growth" -ge 3 ] && [ "$growth" -eq "$distinct" ] \
      && grep -q 'exploratory tunnel installed' "$log.clean"; then
      gate=1
      gate_seconds=$((SECONDS - start))
    fi
    if [ "$elapsed" -ge "$GATE_DEADLINE_SECONDS" ]; then
      stop_now "$pid" || true
      fail "exploration-slow"
    fi
    if [ $((elapsed % 60)) -eq 0 ]; then
      echo "gate: elapsed=$elapsed growth=$(growth_count "$log.clean")" >&2
    fi
    sleep 5
  done
  echo "gate reached after $gate_seconds seconds; the hour starts now" >&2

  local window_start=$SECONDS
  while [ $((SECONDS - window_start)) -lt "$WINDOW_SECONDS" ]; do
    refresh "$log"
    if ! process_alive "$pid"; then
      fail "the router exited during the window"
    fi
    if grep -q "$POSTURE_REFUSAL_MESSAGE" "$log.clean" \
      || grep -q "$NO_OWNER_MESSAGE" "$log.clean"; then
      echo "window: participation was refused" >&2
      break
    fi
    local accept creator forward
    accept="$(accept_lineno "$log.clean")"
    if [ -n "$accept" ]; then
      creator="$(creator_prefix "$log.clean")"
      if [[ "$creator" =~ ^[0-9a-f]{8}$ ]]; then
        forward="$(forward_lineno "$log.clean" "$creator")"
        if [ -n "$forward" ] && [ "$forward" -gt "$accept" ]; then
          echo "window: $creator sent a build and one cell was forwarded" >&2
          break
        fi
      fi
    fi
    local elapsed=$((SECONDS - window_start))
    if [ "$elapsed" -gt 0 ] && [ $((elapsed % 60)) -eq 0 ]; then
      echo "window: elapsed=$elapsed accepts=$(grep -c "$ACCEPT_MESSAGE" "$log.clean" || true)" >&2
    fi
    sleep 5
  done

  if ! stop_now "$pid"; then
    fail "the router did not finish its graceful shutdown within $DRAIN_DEADLINE_SECONDS seconds"
  fi
  refresh "$log"
  grep -qx "$SHUTDOWN_LINE" "$log.clean" || fail "no clean shutdown"
  summarize "$log"
}

write_logs() {
  local dir="$1"
  cat >"$dir/pass.log" <<'EOF'
2026-12-12T00:00:01.000000Z  INFO i2pr_daemon: router identity loaded router_prefix=2ec1012d
2026-12-12T00:00:02.000000Z  INFO i2pr_daemon::bootstrap: netdb cache loaded from disk cache_loaded_count=1018
2026-12-12T00:00:03.000000Z  INFO i2pr_daemon::bootstrap: netdb baseline captured after cache reload and reseed post_load_cache_count=1018
2026-12-12T00:01:00.000000Z  INFO i2pr_daemon::exploratory_build: exploratory tunnel installed
2026-12-12T00:01:01.000000Z  INFO i2pr_daemon: exploratory DatabaseLookup sent
2026-12-12T00:05:00.000000Z  INFO i2pr_daemon::bootstrap: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=aaaa0001 new_floodfills=1 baseline_excluded=1
2026-12-12T00:06:00.000000Z  INFO i2pr_daemon::bootstrap: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=aaaa0002 new_floodfills=2 baseline_excluded=1
2026-12-12T00:07:00.000000Z  INFO i2pr_daemon::bootstrap: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=aaaa0003 new_floodfills=3 baseline_excluded=1
2026-12-12T00:19:00.000000Z  INFO i2pr_daemon::router_info_publication_task: the published RouterInfo names the declared external host on NTCP2 transition="public_ntcp2_address_installed"
2026-12-12T00:20:00.000000Z  INFO i2pr_daemon::transit_owner: unsolicited transit build accepted tier="ntcp2-transit" direction="inbound" transport="ntcp2" build_accepted=1 peer_hash_prefix=258303d4
2026-12-12T00:20:20.000000Z  INFO i2pr_daemon::transit_owner: unsolicited transit tunnel data forwarded tier="ntcp2-transit" direction="inbound" transport="ntcp2" tunnel_data_forwarded=1 peer_hash_prefix=258303d4
2026-12-12T00:40:00.000000Z  INFO i2pr_daemon: netdb store count at shutdown integration_store_count=1041
router shutdown cleanly
EOF
}

self_test() {
  local dir
  dir="$(mktemp -d)"
  trap 'rm -rf "$dir"' RETURN
  write_logs "$dir"
  CREATOR_PUBLIC=1

  must_pass() {
    local name="$1"
    local log="$2"
    local out status
    set +e
    out="$( summarize "$log" )"
    status=$?
    set -e
    [ "$status" -eq 0 ] || fail "self-test: $name must pass (status $status)"
    printf '%s\n' "$out"
  }

  must_block() {
    local name="$1"
    local log="$2"
    local expected="$3"
    local out status
    set +e
    out="$( summarize "$log" )"
    status=$?
    set -e
    [ "$status" -eq 3 ] || fail "self-test: $name must be blocked (status $status)"
    printf '%s\n' "$out" | grep -qx "blocked=$expected" \
      || fail "self-test: $name must be blocked=$expected"
  }

  must_fail() {
    local name="$1"
    local log="$2"
    local expected="$3"
    local out status
    set +e
    out="$( summarize "$log" 2>&1 )"
    status=$?
    set -e
    [ "$status" -eq 1 ] || fail "self-test: $name must fail (status $status)"
    printf '%s\n' "$out" | grep -qx "FAILED: $expected" \
      || fail "self-test: $name must be FAILED: $expected"
  }

  local out
  out="$(must_pass "the pass fixture" "$dir/pass.log")"
  printf '%s\n' "$out" | grep -qx 'creator_prefix=258303d4' \
    || fail "self-test: the creator prefix must be recorded"
  printf '%s\n' "$out" | grep -qx 'bandwidth_letter=N' \
    || fail "self-test: 128 KiB at 100 percent must be class N"
  printf '%s\n' "$out" | grep -qx 'peer_scope=public' \
    || fail "self-test: the attestation must print public"
  printf '%s\n' "$out" | grep -qx 'integration_gate=1' \
    || fail "self-test: the gate must be recorded"
  printf '%s\n' "$out" | grep -qx 'window=after-integration' \
    || fail "self-test: the window must be after integration"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_class_install=1' \
    || fail "self-test: the classed install must be recorded"

  # An install printed only inside the retirement allowance belongs to a
  # record the window did not publish, so it is not counted. The bound is
  # the shutdown marker, exactly as it is for an accept.
  grep -v "$INSTALL_MESSAGE" "$dir/pass.log" \
    | awk -v late='2026-12-12T00:39:00.000000Z  INFO i2pr_daemon::router_info_publication_task: the published RouterInfo names the declared external host on NTCP2 transition="public_ntcp2_address_installed"' '
        $0 == "router shutdown cleanly" {
          print "2026-12-12T00:39:00.000000Z  INFO i2pr_runtime: during graceful shutdown transport_sessions=1"
          print late
        }
        { print }
      ' >"$dir/install-late.log"
  out="$(must_pass "an install after the signal" "$dir/install-late.log")"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_class_install=0' \
    || fail "self-test: an install after the signal must not be counted"

  # A quiet hour is a blocked result, not a pass and not a crash.
  grep -v "$ACCEPT_MESSAGE" "$dir/pass.log" | grep -v "$FORWARD_MESSAGE" \
    >"$dir/quiet.log"
  must_block "the quiet hour" "$dir/quiet.log" "no-unsolicited-build"

  # An SSU2 build is never counted, so this window is quiet.
  sed 's/transport="ntcp2" build_accepted/transport="ssu2" build_accepted/' \
    "$dir/pass.log" >"$dir/ssu2.log"
  must_block "an SSU2 build" "$dir/ssu2.log" "no-unsolicited-build"

  # A build this router created is never counted.
  sed 's/direction="inbound"/direction="outbound"/' \
    "$dir/pass.log" >"$dir/outbound.log"
  must_block "a creator-side build" "$dir/outbound.log" "no-unsolicited-build"

  # An accept with no forwarded cell is its own blocked name.
  grep -v "$FORWARD_MESSAGE" "$dir/pass.log" >"$dir/no-forward.log"
  must_block "an accept without a forward" "$dir/no-forward.log" "no-tunnel-data"

  # A forward on another session does not answer for this accept.
  cp "$dir/no-forward.log" "$dir/other-peer.log"
  grep "$FORWARD_MESSAGE" "$dir/pass.log" \
    | sed 's/peer_hash_prefix=258303d4/peer_hash_prefix=99999999/' \
    >>"$dir/other-peer.log"
  must_block "a forward on another session" "$dir/other-peer.log" "no-tunnel-data"

  # A posture refusal is named, not reported as a quiet hour.
  cp "$dir/quiet.log" "$dir/refused.log"
  printf '%s\n' \
    '2026-12-12T00:00:04.000000Z  WARN i2pr_daemon::ssu2_transit_setup: transit participation was requested but the validated peer set is empty; the router keeps running without transit participation="refused" reason="no-peer-set" validated_peers=0' \
    >>"$dir/refused.log"
  must_block "a posture refusal" "$dir/refused.log" "participation-refused"

  # An early integration stop keeps the Plan 589 name.
  grep -v 'exploratory tunnel installed' "$dir/pass.log" >"$dir/no-tunnel.log"
  must_fail "an early integration stop" "$dir/no-tunnel.log" "not-integrating"

  grep -v 'new floodfill RouterInfo stored' "$dir/pass.log" >"$dir/no-growth.log"
  must_fail "no exploration growth" "$dir/no-growth.log" "exploration-not-growing"

  grep -v -e 'new_floodfills=2' -e 'new_floodfills=3' "$dir/pass.log" \
    >"$dir/growth-one.log"
  must_fail "under three new floodfills" "$dir/growth-one.log" "exploration-slow"

  # Plan 592 section 4.4: a build before the gate does not start the hour.
  grep -v -e "$ACCEPT_MESSAGE" -e "$FORWARD_MESSAGE" "$dir/pass.log" \
    >"$dir/pre-gate.work"
  awk -v a="$(grep "$ACCEPT_MESSAGE" "$dir/pass.log")" \
    -v b="$(grep "$FORWARD_MESSAGE" "$dir/pass.log")" '
    { print }
    /baseline captured/ { print a; print b }
  ' "$dir/pre-gate.work" >"$dir/pre-gate.log"
  must_block "a pre-gate accept" "$dir/pre-gate.log" "no-unsolicited-build"

  # Plan 592 section 8: a build admitted after the signal does not count,
  # even though the daemon keeps its sessions up for the allowance.
  cp "$dir/quiet.log" "$dir/post-shutdown.log"
  printf '%s\n' \
    '2026-12-12T20:00:00.000000Z  INFO i2pr_daemon: the peer pool is not opening sessions during graceful shutdown' \
    >>"$dir/post-shutdown.log"
  grep "$ACCEPT_MESSAGE" "$dir/pass.log" >>"$dir/post-shutdown.log"
  grep "$FORWARD_MESSAGE" "$dir/pass.log" >>"$dir/post-shutdown.log"
  must_block "an accept after the signal" "$dir/post-shutdown.log" "no-unsolicited-build"

  head -n -1 "$dir/pass.log" >"$dir/no-shutdown.log"
  must_fail "a missing clean shutdown" "$dir/no-shutdown.log" "no clean shutdown"

  echo "self-test: ok"
}

if [ "$SELF_TEST" -eq 1 ]; then
  self_test
  exit 0
fi

preflight
OVERLAY="$RUN_DIR/i2pr-overlay.toml"
prepare_overlay "$TRIAL" "$OVERLAY"
echo "overlay: $OVERLAY" >&2
run_window "$RUN_DIR/window.log"
