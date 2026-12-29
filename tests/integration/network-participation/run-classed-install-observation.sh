#!/usr/bin/env bash
# One bounded observation of the classed dual-transport NTCP2 install on the
# public trial identity.
#
# One process, one identity, the trial data directory, and an uncommitted
# overlay derived from the committed trial file that enables only the
# enforced bandwidth policy. No transit participation is turned on and no
# second router runs. The process is stopped cleanly after the publication
# tick logs the classed install line or at the ten-minute deadline.
#
#   bash tests/integration/network-participation/run-classed-install-observation.sh
#   bash tests/integration/network-participation/run-classed-install-observation.sh \
#     --data-dir <dir> [--run-dir <dir>] [--deadline <n>]
#
# The output is the sanitized key=value set only: no full hash, no host
# token, no URL, and no key material. A run that does not observe the
# classed install by its deadline prints blocked=<name> with the last
# observed refusal check and branch and exits 3. The output is not evidence
# by itself: the operator writes the evidence file from it and runs the
# evidence checker on that file.
set -euo pipefail

TIER="ntcp2-classed-install"
TRIAL="docs/operations/public-trial/i2pr.toml"
BINARY="target/debug/i2pr"
DATA_DIR="/home/sugarwookie/.local/share/i2pr-public-trial"
RUN_DIR=""
DEADLINE_SECONDS=600
MAX_DEADLINE_SECONDS=600
# The daemon allows existing transport sessions up to ten minutes on the
# first signal (SERVICE_RETIREMENT_TARGET, logged as allowance_secs=600)
# and only then stops the supervisor with its own 30-second deadline. The
# drain covers the allowance plus the supervisor deadline plus a minute of
# margin.
DRAIN_DEADLINE_SECONDS=720
BANDWIDTH_BYTES_PER_SECOND=131072
BANDWIDTH_SHARE_PERCENT=100
ROUTER_VERSION="0.9.62"

INSTALL_MESSAGE="public_ntcp2_address_installed"
REFUSAL_MESSAGE="the public NTCP2 address could not be built"
INSTALL_REFUSAL_MESSAGE="the public NTCP2 address was not installed"
GRACEFUL_MESSAGE="during graceful shutdown"
SHUTDOWN_LINE="router shutdown cleanly"

IDENTITY_MTIME=""
OVERLAY=""

usage() {
  echo "usage: $0 [--data-dir <dir>] [--trial <file>] [--binary <path>]"
  echo "          [--run-dir <dir>] [--deadline <n>]"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --data-dir) DATA_DIR="$2"; shift 2 ;;
    --trial) TRIAL="$2"; shift 2 ;;
    --binary) BINARY="$2"; shift 2 ;;
    --run-dir) RUN_DIR="$2"; shift 2 ;;
    --deadline) DEADLINE_SECONDS="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

case "$DEADLINE_SECONDS" in
  ''|*[!0-9]*) echo "the deadline must be a number of seconds" >&2; exit 2 ;;
esac
if [ "$DEADLINE_SECONDS" -lt 1 ] || [ "$DEADLINE_SECONDS" -gt "$MAX_DEADLINE_SECONDS" ]; then
  echo "the deadline must be 1 through $MAX_DEADLINE_SECONDS seconds" >&2
  exit 2
fi

fail() {
  echo "FAILED: $*" >&2
  exit 1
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

BOTTLENECK_KIB=$(( BANDWIDTH_BYTES_PER_SECOND / 1024 ))
DERIVED_CLASS="$(class_letter "$BOTTLENECK_KIB" "$BANDWIDTH_SHARE_PERCENT")"

# Writes a copy of a log with ANSI colour sequences stripped and removes the
# quotes the tracing field formatter puts around Debug-rendered strings.
refresh() {
  local log="$1"
  sed -E 's/\x1B\[[0-9;]*[A-Za-z]//g' "$log" >"$log.clean"
  tr -d '"' <"$log.clean" >"$log.norm"
  mv "$log.norm" "$log.clean"
}

# Prints one field's value from a numbered log line, or nothing.
field_on_line() {
  awk -v line="$2" -v name="$3" '
    NR == line {
      for (i = 1; i <= NF; i++) {
        if (index($i, name "=") == 1) {
          print substr($i, length(name) + 2)
          exit
        }
      }
    }
  ' "$1"
}

# Prints the first graceful-shutdown line, or 0.
shutdown_lineno() {
  local line
  line="$(grep -n "$GRACEFUL_MESSAGE" "$1" 2>/dev/null | head -n1 | cut -d: -f1 || true)"
  if [ -n "$line" ]; then echo "$line"; else echo 0; fi
}

# Prints the first install line for one branch before the supplied shutdown
# line (0 means no limit), or nothing. The branch token is matched exactly,
# so branch=classless never answers a request for classed.
install_branch_lineno() {
  awk -v message="$INSTALL_MESSAGE" -v limit="$3" -v branch="branch=$2" '
    limit > 0 && NR >= limit { next }
    index($0, message) == 0 { next }
    {
      for (i = 1; i <= NF; i++) {
        if ($i == branch) { print NR; exit }
      }
    }
  ' "$1"
}

# Prints the number of refusal lines and the last refusal's safe tokens as
# "attempts check branch reason". Unknown or unsafe tokens become "none".
refusal_summary() {
  awk -v a="$REFUSAL_MESSAGE" -v b="$INSTALL_REFUSAL_MESSAGE" '
    function safe(value) {
      if (value == "") { return "none" }
      if (value !~ /^[A-Za-z0-9_.-]+$/) { return "unknown" }
      return value
    }
    index($0, a) > 0 || index($0, b) > 0 {
      count++
      check = ""; branch = ""; reason = ""
      for (i = 1; i <= NF; i++) {
        if (index($i, "check=") == 1) { check = substr($i, 7) }
        else if (index($i, "branch=") == 1) { branch = substr($i, 8) }
        else if (index($i, "reason=") == 1) { reason = substr($i, 8) }
      }
      last_check = check; last_branch = branch; last_reason = reason
    }
    END {
      if (count == 0) { print "0 none none none" }
      else { print count, safe(last_check), safe(last_branch), safe(last_reason) }
    }
  ' "$1"
}

mtime_seconds() {
  local file="$1"
  [ -f "$file" ] || { echo 0; return; }
  stat -c '%Y' "$file" 2>/dev/null \
    || stat -f '%m' "$file" 2>/dev/null \
    || echo 0
}

# Derives the overlay from the committed trial file without editing it. The
# overlay adds only the enforced bandwidth policy and nothing else.
prepare_overlay() {
  local trial="$1"
  local overlay="$2"
  [ -f "$trial" ] || fail "the trial file is missing"
  grep -qE '^[[:space:]]*data_dir[[:space:]]*=' "$trial" \
    || fail "the trial file names no data directory"
  if grep -qE '^[[:space:]]*\[bandwidth\]' "$trial"; then
    fail "the committed trial file must leave bandwidth unset"
  fi
  if grep -qE '^[[:space:]]*\[transit\]' "$trial"; then
    fail "the committed trial file must leave transit unset"
  fi
  if [ "$(grep -cE '^publish_bound_address = false$' "$trial")" -lt 2 ]; then
    fail "the committed trial file must withhold both bound addresses"
  fi
  awk -v data_dir="$DATA_DIR" '
    data_dir != "" && $0 ~ /^[[:space:]]*data_dir[[:space:]]*=/ {
      print "data_dir = \"" data_dir "\""
      next
    }
    { print }
  ' "$trial" >"$overlay"
  printf '\n[bandwidth]\nenabled = true\ninbound_bytes_per_second = %s\noutbound_bytes_per_second = %s\nshare_percent = %s\n' \
    "$BANDWIDTH_BYTES_PER_SECOND" "$BANDWIDTH_BYTES_PER_SECOND" \
    "$BANDWIDTH_SHARE_PERCENT" >>"$overlay"
  grep -qx 'share_percent = 100' "$overlay" \
    || fail "the overlay did not gain the bandwidth policy"
}

preflight() {
  [ -d "$DATA_DIR" ] || fail "the data directory is missing"
  [ -f "$DATA_DIR/router.identity" ] || fail "the data directory has no router identity"
  [ -x "$BINARY" ] || fail "the router binary is missing: $BINARY"
  IDENTITY_MTIME="$(mtime_seconds "$DATA_DIR/router.identity")"
  [ -n "$IDENTITY_MTIME" ] && [ "$IDENTITY_MTIME" != "0" ] \
    || fail "the router identity's modification time could not be recorded"
  [ -n "$RUN_DIR" ] || RUN_DIR="$(mktemp -d)"
  mkdir -p "$RUN_DIR"
  OVERLAY="$RUN_DIR/i2pr-overlay.toml"
  prepare_overlay "$TRIAL" "$OVERLAY"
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

print_success() {
  local observed_class="$1"
  local elapsed="$2"
  printf 'tier=%s\n' "$TIER"
  printf 'transition=public_ntcp2_address_installed\n'
  printf 'branch=classed\n'
  printf 'public_ntcp2_install_class=%s\n' "$observed_class"
  printf 'public_ntcp2_class_install=1\n'
  printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
  printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
  printf 'bandwidth_letter=%s\n' "$DERIVED_CLASS"
  printf 'local_caps_f=0\n'
  printf 'router_version=%s\n' "$ROUTER_VERSION"
  printf 'ssu2_qualified=1\n'
  printf 'ntcp2_qualified=1\n'
  printf 'identity_stable=1\n'
  printf 'install_before_shutdown=1\n'
  printf 'observation_seconds=%s\n' "$elapsed"
  printf 'participation_default=0\n'
  printf 'second_router=0\n'
  printf 'published_lan_host=0\n'
  printf 'shutdown=1\n'
}

print_blocked() {
  local branch="$1"
  local attempts="$2"
  local check="$3"
  local refusal_branch="$4"
  local reason="$5"
  printf 'blocked=classed-install-not-observed\n'
  printf 'tier=%s\n' "$TIER"
  printf 'branch=%s\n' "$branch"
  printf 'public_ntcp2_class_install=0\n'
  printf 'refusal_attempts=%s\n' "$attempts"
  printf 'refusal_check=%s\n' "$check"
  printf 'refusal_branch=%s\n' "$refusal_branch"
  printf 'refusal_reason=%s\n' "$reason"
  printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
  printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
  printf 'bandwidth_letter=%s\n' "$DERIVED_CLASS"
  printf 'local_caps_f=0\n'
  printf 'participation_default=0\n'
  printf 'second_router=0\n'
  printf 'published_lan_host=0\n'
  printf 'shutdown=1\n'
}

run_observation() {
  preflight
  local log="$RUN_DIR/window.log"
  echo "launching: $BINARY run --config $OVERLAY" >&2
  "$BINARY" run --config "$OVERLAY" >"$log" 2>&1 &
  local pid=$!
  local start=$SECONDS
  local found=0
  while :; do
    refresh "$log"
    if [ -n "$(install_branch_lineno "$log.clean" classed 0)" ]; then
      found=1
      break
    fi
    if ! process_alive "$pid"; then
      fail "the router exited before the classed install"
    fi
    local elapsed=$((SECONDS - start))
    if [ "$elapsed" -ge "$DEADLINE_SECONDS" ]; then
      break
    fi
    sleep 2
  done

  if [ "$found" -eq 1 ]; then
    local elapsed=$((SECONDS - start))
    if [ "$elapsed" -gt "$DEADLINE_SECONDS" ]; then
      stop_now "$pid" || true
      fail "the observation deadline was exceeded before the classed install"
    fi
    if ! stop_now "$pid"; then
      fail "the router did not finish its graceful shutdown within $DRAIN_DEADLINE_SECONDS seconds"
    fi
    refresh "$log"
    grep -qx "$SHUTDOWN_LINE" "$log.clean" || fail "no clean shutdown"
    if [ "$(mtime_seconds "$DATA_DIR/router.identity")" != "$IDENTITY_MTIME" ]; then
      fail "the identity file changed during the observation"
    fi
    local shutdown install observed_class
    shutdown="$(shutdown_lineno "$log.clean")"
    install="$(install_branch_lineno "$log.clean" classed "$shutdown")"
    [ -n "$install" ] || fail "the classed install line was not before shutdown"
    observed_class="$(field_on_line "$log.clean" "$install" class_letter)"
    [ -n "$observed_class" ] || fail "the classed install line carries no class letter"
    [ "$observed_class" = "$DERIVED_CLASS" ] \
      || fail "the observed class letter does not match the derived class"
    print_success "$observed_class" "$elapsed"
    return 0
  fi

  if ! stop_now "$pid"; then
    fail "the router did not finish its graceful shutdown within $DRAIN_DEADLINE_SECONDS seconds"
  fi
  refresh "$log"
  grep -qx "$SHUTDOWN_LINE" "$log.clean" || fail "no clean shutdown"
  if [ "$(mtime_seconds "$DATA_DIR/router.identity")" != "$IDENTITY_MTIME" ]; then
    fail "the identity file changed during the observation"
  fi
  local shutdown branch attempts check refusal_branch reason
  shutdown="$(shutdown_lineno "$log.clean")"
  if [ -n "$(install_branch_lineno "$log.clean" classless "$shutdown")" ]; then
    branch=classless
  else
    branch=absent
  fi
  read -r attempts check refusal_branch reason <<<"$(refusal_summary "$log.clean")"
  print_blocked "$branch" "$attempts" "$check" "$refusal_branch" "$reason"
  exit 3
}

run_observation
