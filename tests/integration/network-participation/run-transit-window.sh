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
# Plan 595 section 5.1: the gate policy is selectable, and the growth
# predicate stays the default so Plan 592's lane stays reproducible.
GATE_POLICY="floodfill-growth"
GATE_ONLY=0
STORE_GATE=""
IDENTITY_MTIME=""
ROUTER_PID=""
SELF_TEST=0

POST_LOAD_MESSAGE="netdb baseline captured after cache reload and reseed"
GROWTH_MESSAGE="new floodfill RouterInfo stored after post-load baseline"
ACCEPT_MESSAGE="unsolicited transit build accepted"
FORWARD_MESSAGE="unsolicited transit tunnel data forwarded"
# The publication tick's dual-transport install. Plan 596 section 4.6:
# the letter is derived from the enforced rates, so only an install line
# logged before shutdown whose branch is classed is a classed
# observation. A line without branch=classed is never counted as one.
INSTALL_MESSAGE="public_ntcp2_address_installed"
POSTURE_REFUSAL_MESSAGE="the validated peer set is empty"
NO_OWNER_MESSAGE="the transit data-plane owner was not installed"
SHUTDOWN_LINE="router shutdown cleanly"

# Plan 595 section 4.1: the store-independent gate holds only when six
# facts are true inside the thirty-minute budget the post-load baseline
# line starts. The counts are floors; the table fact is a growth rule
# above the first tick after the baseline, and that first tick has its
# own floor so the reload that filled the table is never the fact.
STORE_MIN_CACHE=500
STORE_MIN_TUNNELS=3
STORE_MIN_LOOKUPS=60
STORE_MIN_NTCP2_LINKS=5
STORE_TABLE_FLOOR=40
STORE_TABLE_GROWTH=5
# Plan 595 section 4.1: ten consecutive lookup-free minutes after
# the baseline is the exploration-idle stop, not a slow gate.
EXPLORATION_IDLE_SECONDS=600
TICK_MESSAGE="netdb participation tick"
# Plan 618: the remote-peer NTCP2 fact counts authenticated public
# link promotions in either direction. Requiring only inbound demand
# before R is circular under ADR 0050; loopback links never appear in
# the public-trial log.
INBOUND_MESSAGE="NTCP2 authenticated inbound link promoted"
OUTBOUND_MESSAGE="NTCP2 authenticated outbound link promoted"

BOTTLENECK_KIB=$(( BANDWIDTH_BYTES_PER_SECOND / 1024 ))

usage() {
  echo "usage: $0 --self-test"
  echo "       $0 [--data-dir <dir>] [--seconds <n>] [--trial <file>]"
  echo "          [--binary <path>] [--run-dir <dir>] [--startup-deadline <n>]"
  echo "          [--gate-deadline <n>] [--creator-public]"
  echo "          [--integration-gate floodfill-growth|store-independent]"
  echo "          [--gate-only]"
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
    --integration-gate) GATE_POLICY="$2"; shift 2 ;;
    --gate-only) GATE_ONLY=1; shift ;;
    --creator-public) CREATOR_PUBLIC=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done

case "$GATE_POLICY" in
  floodfill-growth|store-independent) ;;
  *) usage >&2; exit 2 ;;
esac
if [ "$GATE_ONLY" -eq 1 ] && [ "$GATE_POLICY" != "store-independent" ]; then
  echo "--gate-only requires --integration-gate store-independent" >&2
  exit 2
fi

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

# Prints the value of an exact name=value field on the last line that
# carries one. Used for the last post-load baseline of a two-pass
# bootstrap; the earlier baseline is only the pre-reseed count.
field_value_last() {
  awk -v name="$2" '
    {
      for (i = 1; i <= NF; i++) {
        if (index($i, name "=") == 1) {
          value = substr($i, length(name) + 2)
          found = 1
        }
      }
    }
    END { if (found) { print value } }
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

# Prints the line number of the first NTCP2 dual-transport install
# line for one branch before shutdown starts, or nothing. The branch
# token is matched exactly, so branch=classless never answers a request
# for classed, and a line printed after the signal belongs to a record
# the window did not publish.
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

# Prints the line number of the first classed NTCP2 dual-transport
# install before shutdown starts, or nothing. The install runs inside
# each publication tick, so its first occurrence is normally before the
# gate; a post-shutdown line is not counted.
install_lineno() {
  install_branch_lineno "$1" classed "$2"
}

# Prints the line number of the first classed NTCP2 install carrying
# reachable=true before shutdown starts, or nothing. Plan 618 requires
# this install as the R transition observation.
reachable_install_lineno() {
  awk -v message="$INSTALL_MESSAGE" -v limit="$2" '
    limit > 0 && NR >= limit { next }
    index($0, message) == 0 { next }
    index($0, "branch=classed") == 0 { next }
    {
      for (i = 1; i <= NF; i++) {
        if ($i == "reachable=true") { print NR; exit }
      }
    }
  ' "$1"
}

# Succeeds when a normalized log shows the stock-confirmed peer test,
# the confirmed external endpoint install, and a classed reachable=true
# NTCP2 install, in that order before shutdown.
gate_only_proof_before_shutdown() {
  local log="$1" shutdown="$2"
  awk -v message="$INSTALL_MESSAGE" -v limit="$shutdown" '
    limit > 0 && NR >= limit { next }
    index($0, "three_party_peer_test_outcome") > 0 &&
      index($0, "outcome=direct_reachability_confirmed") > 0 { outcome = NR }
    index($0, "confirmed_external_installed") > 0 { confirmed = NR }
    index($0, message) > 0 && index($0, "branch=classed") > 0 {
      for (i = 1; i <= NF; i++) {
        if ($i == "reachable=true") { reachable = NR }
      }
    }
    END {
      # The runtime logs confirmed_external_installed immediately before
      # the daemon three_party_peer_test_outcome line on the same
      # confirmation event; accept either order for the pair, but the
      # reachable classed install must follow both.
      exit !(outcome > 0 && confirmed > 0 && reachable > outcome && reachable > confirmed)
    }
  ' "$log"
}

gate_only_proof_present() {
  gate_only_proof_before_shutdown "$1" 0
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

# Prints a file's modification time in whole seconds, or 0. GNU stat and
# BSD stat disagree about the flag, so both spellings are tried.
mtime_seconds() {
  local file="$1"
  [ -f "$file" ] || { echo 0; return; }
  stat -c '%Y' "$file" 2>/dev/null \
    || stat -f '%m' "$file" 2>/dev/null \
    || echo 0
}

# Prints stable when the identity file still has the modification time
# the driver recorded before launch, minted when it changed, and unknown
# when the driver never recorded one. Plan 595 section 4.1 fact 1: a
# loaded identity is never rewritten, because IdentityStore::save_new
# refuses to replace an existing file, so an unchanged file is the
# observation that the identity was loaded rather than minted.
identity_state() {
  local current
  if [ -z "${IDENTITY_MTIME:-}" ]; then echo unknown; return; fi
  current="$(mtime_seconds "$DATA_DIR/router.identity")"
  if [ "$current" = "$IDENTITY_MTIME" ]; then echo stable; else echo minted; fi
}

# Prints how many of the six store-independent gate facts a state line
# records. The identity fact is a file fact, so it is read here rather
# than from the log; the checker recomputes the same count.
# Prints the identity fact once: stable only when the file's modification
# time is the one the driver recorded and the process logged the identity
# before the post-load baseline. Plan 595 section 4.1 fact 1 needs both.
gate_identity_field() {
  if [ "$(identity_state)" = stable ] && [ "$1" = before ]; then
    echo stable
  else
    echo unobserved
  fi
}

store_gate_facts() {
  local cache="$1" tunnels="$2" lookups="$3" links="$4" first="$5" max="$6"
  local load="$7"
  local facts=0
  if [ "$(gate_identity_field "$load")" = stable ]; then facts=$((facts + 1)); fi
  if [ "$cache" -ge "$STORE_MIN_CACHE" ]; then facts=$((facts + 1)); fi
  if [ "$tunnels" -ge "$STORE_MIN_TUNNELS" ]; then facts=$((facts + 1)); fi
  if [ "$lookups" -ge "$STORE_MIN_LOOKUPS" ]; then facts=$((facts + 1)); fi
  if [ "$links" -ge "$STORE_MIN_NTCP2_LINKS" ]; then facts=$((facts + 1)); fi
  if [ "$first" -ge "$STORE_TABLE_FLOOR" ] \
    && [ "$max" -ge "$((first + STORE_TABLE_GROWTH))" ]; then
    facts=$((facts + 1))
  fi
  echo "$facts"
}

# Prints the store-independent gate's evidence fields from the state
# line summarize recorded. Plan 595 section 13: the kind, the number of
# facts that held, the identity fact, and the six numbers whose
# thresholds the checker recomputes rather than trusts.
print_store_gate() {
  local state cache tunnels lookups links first max gate_seconds gate_line
  local identity_load
  read -r state cache tunnels lookups links first max gate_seconds gate_line identity_load <<<"$STORE_GATE"
  printf 'integration_gate_kind=store-independent\n'
  printf 'gate_facts=%s\n' \
    "$(store_gate_facts "$cache" "$tunnels" "$lookups" "$links" "$first" "$max" "$identity_load")"
  printf 'gate_identity=%s\n' "$(gate_identity_field "$identity_load")"
  printf 'gate_cache=%s\n' "$cache"
  printf 'gate_tunnels=%s\n' "$tunnels"
  printf 'gate_lookups=%s\n' "$lookups"
  printf 'gate_ntcp2_links=%s\n' "$links"
  printf 'gate_table_first=%s\n' "$first"
  printf 'gate_table_max=%s\n' "$max"
  printf 'gate_seconds=%s\n' "$gate_seconds"
}

# Prints the store-independent gate facts from one sanitized log as
#
#   state cache tunnels lookups links first max gate_seconds gate_line
#
# Plan 595 section 4.1 / Plan 618: every fact is read after the last
# post-load baseline line before the bootstrap completes, and inside the
# budget that line starts, on the log's own ISO-8601 timestamps, so a
# summary reproduces the live gate instead of trusting the driver's
# clock. `state` is held, idle, expired, missing, or no-baseline;
# `gate_line` is the line at which every log fact held, so the accept
# bound stays the gate-to-shutdown interval.
store_gate_state() {
  local log="$1"
  awk -v baseline_message="$POST_LOAD_MESSAGE" \
    -v tunnel_message='exploratory tunnel installed' \
    -v lookup_message='exploratory DatabaseLookup sent' \
    -v tick_message="$TICK_MESSAGE" \
    -v inbound_message="$INBOUND_MESSAGE" \
    -v outbound_message="$OUTBOUND_MESSAGE" \
    -v min_tunnels="$STORE_MIN_TUNNELS" \
    -v min_lookups="$STORE_MIN_LOOKUPS" \
    -v min_links="$STORE_MIN_NTCP2_LINKS" \
    -v table_floor="$STORE_TABLE_FLOOR" \
    -v table_growth="$STORE_TABLE_GROWTH" \
    -v budget="$GATE_DEADLINE_SECONDS" \
    -v idle="$EXPLORATION_IDLE_SECONDS" '
    function civil_days(y, m, d,   era, yoe, doy, doe) {
      y -= (m <= 2)
      era = int(y / 400)
      yoe = y - era * 400
      doy = int((153 * (m + (m > 2 ? -3 : 9)) + 2) / 5) + d - 1
      doe = yoe * 365 + int(yoe / 4) - int(yoe / 100) + doy
      return era * 146097 + doe - 719468
    }
    function iso_epoch(ts,   y, m, d) {
      if (length(ts) < 19 || substr(ts, 11, 1) != "T") { return -1 }
      y = substr(ts, 1, 4) + 0
      m = substr(ts, 6, 2) + 0
      d = substr(ts, 9, 2) + 0
      return civil_days(y, m, d) * 86400 + (substr(ts, 12, 2) + 0) * 3600 + \
        (substr(ts, 15, 2) + 0) * 60 + (substr(ts, 18, 2) + 0)
    }
    {
      now = iso_epoch($1)
      if (now > horizon) { horizon = now }
      if (identity_line == 0 && index($0, "router identity loaded") > 0) {
        identity_line = NR
      }
      if (index($0, "bootstrap pipeline completed") > 0) {
        bootstrap_done = 1
      }
      # Plan 618: a two-pass bootstrap logs a baseline after the initial
      # cache load and a second after the bounded reseed reload. Measure
      # from the last baseline before bootstrap completion; earlier
      # pre-reseed events must not count.
      if (!bootstrap_done && now >= 0 && index($0, baseline_message) > 0) {
        seen = 1
        base = now
        base_line = NR
        cache = 0
        for (i = 1; i <= NF; i++) {
          if (index($i, "post_load_cache_count=") == 1) {
            cache = substr($i, length("post_load_cache_count=") + 1) + 0
          }
        }
        tunnels = 0
        lookups = 0
        links = 0
        delete look
        tunnel_at = 0
        lookup_at = 0
        links_at = 0
        tunnel_line = 0
        lookup_line = 0
        links_line = 0
        ticked = 0
        first = 0
        max = 0
        growth_at = 0
        growth_line = 0
        next
      }
      if (!seen || now < base || now > base + budget) { next }
      if (index($0, tunnel_message) > 0) {
        tunnels++
        if (tunnels == min_tunnels) { tunnel_at = now; tunnel_line = NR }
      }
      if (index($0, lookup_message) > 0) {
        lookups++
        look[lookups] = now
        if (lookups == min_lookups) { lookup_at = now; lookup_line = NR }
      }
      if (index($0, inbound_message) > 0 || index($0, outbound_message) > 0) {
        links++
        if (links == min_links) { links_at = now; links_line = NR }
      }
      if (index($0, tick_message) > 0) {
        length_here = -1
        for (i = 1; i <= NF; i++) {
          if (index($i, "routing_table_len=") == 1) {
            length_here = substr($i, length("routing_table_len=") + 1) + 0
          }
        }
        if (length_here >= 0) {
          if (!ticked) { first = length_here; ticked = 1 }
          if (length_here > max) { max = length_here }
          if (length_here >= first + table_growth && growth_at == 0) {
            growth_at = now
            growth_line = NR
          }
        }
      }
    }
    END {
      if (!seen) { print "no-baseline 0 0 0 0 0 0 -1 0 none"; exit }
      held = tunnels >= min_tunnels && lookups >= min_lookups && links >= min_links
      held = held && ticked && first >= table_floor && growth_at > 0
      # Section 4.1 fact 1 has two parts: the process logged the identity
      # before the post-load baseline, and its file was not rewritten.
      if (identity_line == 0) { load = "none" }
      else if (identity_line < base_line) { load = "before" }
      else { load = "after" }
      held = held && load == "before"
      gate = 0
      gline = 0
      if (held) {
        gate = tunnel_at
        gline = tunnel_line
        if (lookup_at > gate) { gate = lookup_at }
        if (links_at > gate) { gate = links_at }
        if (growth_at > gate) { gate = growth_at }
        if (lookup_line > gline) { gline = lookup_line }
        if (links_line > gline) { gline = links_line }
        if (growth_line > gline) { gline = growth_line }
        gate_seconds = gate - base
      }
      # Plan 595 section 4.1: the stop is ten consecutive
      # lookup-free minutes, so the widest gap between consecutive
      # lookups inside the window decides it, not only the gap that
      # reaches the gate. A gap that resumed still stopped the run.
      cap = base + budget
      if (horizon < cap) { cap = horizon }
      if (held && gate < cap) { cap = gate }
      page = base
      idle_hit = 0
      for (i = 1; i <= lookups; i++) {
        if (look[i] > cap) { break }
        if (look[i] - page >= idle) { idle_hit = 1 }
        page = look[i]
      }
      if (cap - page >= idle) { idle_hit = 1 }
      if (idle_hit) { state = "idle" }
      else if (held) { state = "held" }
      else if (horizon > base + budget) { state = "expired" }
      else { state = "missing" }
      printf "%s %d %d %d %d %d %d %d %d %s\n", state, cache, tunnels, lookups, \
        links, first, max, (held ? gate_seconds : -1), (held ? gline : 0), load
    }
  ' "$log"
}

# Prints the shared window fields and exits 3 with a blocked outcome. A
# blocked window is a real result, not a driver defect: Plan 592 section
# 15 records it as blocked-no-unsolicited-build (or the matching name).
blocked_out() {
  local name="$1"
  local accepted="$2"
  local prefix="$3"
  local install_branch="${INSTALL_BRANCH:-absent}"
  local install_class="${INSTALL_CLASS:-}"
  local class_install="${CLASS_INSTALL:-0}"
  local letter
  letter="$(class_letter "$BOTTLENECK_KIB" "$BANDWIDTH_SHARE_PERCENT")"
  printf 'blocked=%s\n' "$name"
  printf 'tier=%s\n' "$TIER"
  printf 'direction=inbound\n'
  printf 'transport=ntcp2\n'
  printf 'window=after-integration\n'
  printf 'integration_gate=1\n'
  # Plan 596 section 4.6: the letter is recorded only beside an
  # observed classed install. A classless install stays classless and
  # carries neither the class-install bit nor a class letter.
  if [ "$GATE_POLICY" = "store-independent" ]; then
    print_store_gate
  fi
  if [ "$class_install" -eq 1 ]; then
    printf 'bandwidth_letter=%s\n' "$letter"
  fi
  printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
  printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
  printf 'public_ntcp2_install_branch=%s\n' "$install_branch"
  if [ "$install_branch" = classed ] && [ -n "$install_class" ]; then
    printf 'public_ntcp2_install_class=%s\n' "$install_class"
  fi
  printf 'public_ntcp2_class_install=%s\n' "$class_install"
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
  baseline="$(field_value_last "$clean" post_load_cache_count)"
  [[ "$baseline" =~ ^[0-9]+$ ]] || fail "baseline-missing"

  # Plan 589 section 4 governs the growth policy, which stays the
  # default so Plan 592's lane stays reproducible. Plan 595 section
  # 4.1 replaces the predicate for the store-independent policy: the
  # six facts inside the thirty-minute budget, the exploration-idle
  # stop, and the budget itself, none of which reads the store's
  # floodfill novelty.
  if [ "$GATE_POLICY" = "floodfill-growth" ]; then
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
  else
    STORE_GATE="$(store_gate_state "$clean")"
    [ -n "$STORE_GATE" ] || fail "integration-not-established"
    local store_state
    read -r store_state _ <<<"$STORE_GATE"
    case "$store_state" in
      held) ;;
      idle) fail "exploration-idle" ;;
      *) fail "integration-not-established" ;;
    esac
    # Fact 1 is a file fact, and section 14 makes a replaced input
    # a stop rather than a blocked close: a gate read from a minted
    # identity is not the gate this plan describes.
    case "$(identity_state)" in
      stable) ;;
      minted) fail "the identity file was replaced while the window was running" ;;
      *) fail "the identity file's modification time was never recorded" ;;
    esac
  fi

  grep -qx "$SHUTDOWN_LINE" "$clean" || fail "no clean shutdown"

  local letter
  letter="$(class_letter "$BOTTLENECK_KIB" "$BANDWIDTH_SHARE_PERCENT")"

  # The accept bound is the gate-to-shutdown interval in either
  # policy: the growth gate is the later of its tunnel install and its
  # growth tick, and the store gate is the line at which its six facts
  # held, so neither counts a build that arrived before integration.
  local gate shutdown
  if [ "$GATE_POLICY" = "store-independent" ]; then
    read -r _ _ _ _ _ _ _ _ gate _ <<<"$STORE_GATE"
    if [ -z "$gate" ] || [ "$gate" -le 0 ]; then
      fail "integration-not-established"
    fi
  else
    gate="$(gate_lineno "$clean")"
    [ -n "$gate" ] || fail "not-integrating"
  fi
  shutdown="$(shutdown_lineno "$clean")"

  # Plan 596 section 4.6: the letter is derived from the enforced
  # rates, and only an install line logged before shutdown whose branch
  # is classed makes a classed observation. A classless line is
  # accepted as classless and never sets the class-install bit.
  CLASS_INSTALL=0
  INSTALL_BRANCH=absent
  INSTALL_CLASS=""
  local classed_install classless_install
  classed_install="$(install_lineno "$clean" "$shutdown")"
  classless_install="$(install_branch_lineno "$clean" classless "$shutdown")"
  if [ -n "$classed_install" ]; then
    CLASS_INSTALL=1
    INSTALL_BRANCH=classed
    INSTALL_CLASS="$(field_on_line "$clean" "$classed_install" class_letter)"
  elif [ -n "$classless_install" ]; then
    INSTALL_BRANCH=classless
  fi

  # Plan 618: a gate-only window stops after the six facts and the
  # stock-confirmed peer-test/R transition. It never claims a transit
  # build or forwarded cell; the transit window's own summarizer below
  # remains unchanged and still requires both.
  if [ "$GATE_ONLY" -eq 1 ]; then
    [ "$GATE_POLICY" = "store-independent" ] \
      || fail "gate-only requires the store-independent gate"
    [ "$CLASS_INSTALL" -eq 1 ] \
      || fail "the classed NTCP2 install must be observed before shutdown"
    [ "$INSTALL_CLASS" = "$letter" ] \
      || fail "the installed class letter must match the enforced rates"
    gate_only_proof_before_shutdown "$clean" "$shutdown" \
      || fail "the stock-confirmed peer test and reachable classed install must follow in order before shutdown"
    printf 'tier=ntcp2-integration\n'
    printf 'router_prefix=%s\n' "$prefix"
    printf 'peer_scope=%s\n' "$(peer_scope)"
    printf 'integration_gate=1\n'
    print_store_gate
    printf 'peer_test_outcome=direct_reachability_confirmed\n'
    printf 'confirmed_external_installed=1\n'
    printf 'public_ntcp2_install_branch=classed\n'
    printf 'public_ntcp2_install_class=%s\n' "$INSTALL_CLASS"
    printf 'public_ntcp2_class_install=1\n'
    printf 'public_ntcp2_reachable=1\n'
    printf 'bandwidth_letter=%s\n' "$letter"
    printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
    printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
    printf 'participation_default=0\n'
    printf 'local_caps_f=0\n'
    printf 'second_router=0\n'
    printf 'published_lan_host=0\n'
    printf 'window_seconds=%s\n' "$WINDOW_SECONDS"
    printf 'shutdown=1\n'
    exit 0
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
  if [ "$GATE_POLICY" = "store-independent" ]; then
    print_store_gate
  fi
  printf 'window=after-integration\n'
  # Plan 596 section 4.6: a letter appears only with an observed
  # classed install. A classless install is accepted as classless,
  # never sets the class-install bit, and never carries a letter.
  if [ "$CLASS_INSTALL" -eq 1 ]; then
    printf 'bandwidth_letter=%s\n' "$letter"
  fi
  printf 'bandwidth_bottleneck_kib=%s\n' "$BOTTLENECK_KIB"
  printf 'bandwidth_share_percent=%s\n' "$BANDWIDTH_SHARE_PERCENT"
  printf 'public_ntcp2_install_branch=%s\n' "$INSTALL_BRANCH"
  if [ "$INSTALL_BRANCH" = classed ] && [ -n "$INSTALL_CLASS" ]; then
    printf 'public_ntcp2_install_class=%s\n' "$INSTALL_CLASS"
  fi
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
  # Plan 595 section 4.1 fact 1: record the identity file's
  # modification time before launch, so the gate can tell a loaded
  # identity from a minted one, then never overwrite the recording.
  IDENTITY_MTIME="$(mtime_seconds "$DATA_DIR/router.identity")"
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

# Stops the child router if the driver exits unexpectedly, so a fixture
# error can never leave the one live process orphaned.
stop_router_on_exit() {
  local status=$?
  if [ -n "$ROUTER_PID" ] && process_alive "$ROUTER_PID"; then
    stop_now "$ROUTER_PID" || true
  fi
  ROUTER_PID=""
  return "$status"
}
trap stop_router_on_exit EXIT

# Prints the 8-character creator prefix when an accepted inbound NTCP2
# build after the gate has a forwarded cell on the same session. The
# gate line is passed explicitly so the live hour and the summary use
# the same accept bound.
window_forward_creator() {
  local log="$1"
  local gate="$2"
  local accept creator forward
  accept="$(accept_lineno "$log" "$gate" 0)"
  [ -n "$accept" ] || return 0
  creator="$(creator_prefix "$log" "$accept")"
  [[ "$creator" =~ ^[0-9a-f]{8}$ ]] || return 0
  forward="$(forward_lineno "$log" 0 "$creator" "$accept")"
  if [ -n "$forward" ] && [ "$forward" -gt "$accept" ]; then
    printf '%s\n' "$creator"
  fi
}

run_window() {
  local log="$1"
  echo "launching: $BINARY run --config $OVERLAY" >&2
  "$BINARY" run --config "$OVERLAY" >"$log" 2>&1 &
  local pid=$!
  local start=$SECONDS
  local gate_line=0
  ROUTER_PID="$pid"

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
    # Plan 595 section 4.1 governs the store-independent policy:
    # every fact, the budget, and the exploration-idle stop are read
    # from the log, so the summary reaches the same state from the
    # same lines instead of trusting this clock.
    if [ "$GATE_POLICY" = "store-independent" ]; then
      STORE_GATE="$(store_gate_state "$log.clean")"
      local state cache tunnels lookups links first max held_seconds store_gate_line
      local identity_load
      read -r state cache tunnels lookups links first max held_seconds store_gate_line identity_load <<<"$STORE_GATE"
      if [ "$state" = "idle" ]; then
        stop_now "$pid" || true
        fail "exploration-idle"
      fi
      if [ "$state" = "expired" ]; then
        stop_now "$pid" || true
        fail "integration-not-established"
      fi
      if [ "$state" = "held" ]; then
        if [ "$(gate_identity_field "$identity_load")" != stable ]; then
          stop_now "$pid" || true
          fail "the identity file was replaced while the window was running"
        fi
        gate_line="$store_gate_line"
        gate=1
        gate_seconds=$((SECONDS - phase))
        break
      fi
      if [ "$elapsed" -ge $((GATE_DEADLINE_SECONDS + 300)) ]; then
        stop_now "$pid" || true
        fail "the gate budget passed with no log progress"
      fi
      if [ "$elapsed" -gt 0 ] && [ $((elapsed % 60)) -eq 0 ]; then
        echo "gate: elapsed=$elapsed cache=$cache tunnels=$tunnels lookups=$lookups ntcp2_links=$links table=$max" >&2
      fi
      sleep 5
      continue
    fi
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
  if [ "$GATE_POLICY" = "store-independent" ]; then
    [ "$gate_line" -gt 0 ] || fail "integration-not-established"
  else
    gate_line="$(gate_lineno "$log.clean")"
    [ -n "$gate_line" ] || fail "not-integrating"
    [ "$gate_line" -gt 0 ] || fail "not-integrating"
  fi
  echo "gate reached after $gate_seconds seconds; the hour starts now" >&2

  if [ "$GATE_ONLY" -eq 1 ]; then
    local proof_start=$SECONDS
    while [ $((SECONDS - proof_start)) -lt "$WINDOW_SECONDS" ]; do
      refresh "$log"
      if ! process_alive "$pid"; then
        fail "the router exited during the gate-only window"
      fi
      if gate_only_proof_present "$log.clean"; then
        echo "gate-only: stock-confirmed peer test and reachable classed install observed" >&2
        break
      fi
      local proof_elapsed=$((SECONDS - proof_start))
      if [ "$proof_elapsed" -gt 0 ] && [ $((proof_elapsed % 60)) -eq 0 ]; then
        echo "gate-only: elapsed=$proof_elapsed waiting for stock-confirmed peer test and reachable install" >&2
      fi
      sleep 2
    done
  else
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
      local creator
      creator="$(window_forward_creator "$log.clean" "$gate_line")"
      if [ -n "$creator" ]; then
        echo "window: $creator sent a build and one cell was forwarded" >&2
        break
      fi
      local elapsed=$((SECONDS - window_start))
      if [ "$elapsed" -gt 0 ] && [ $((elapsed % 60)) -eq 0 ]; then
        echo "window: elapsed=$elapsed accepts=$(grep -c "$ACCEPT_MESSAGE" "$log.clean" || true)" >&2
      fi
      sleep 5
    done
  fi

  if ! stop_now "$pid"; then
    fail "the router did not finish its graceful shutdown within $DRAIN_DEADLINE_SECONDS seconds"
  fi
  ROUTER_PID=""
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
2026-12-12T00:19:00.000000Z  INFO i2pr_daemon::router_info_publication_task: the published RouterInfo names the declared external host on NTCP2 transition="public_ntcp2_address_installed" branch="classed" class_letter="N"
2026-12-12T00:20:00.000000Z  INFO i2pr_daemon::transit_owner: unsolicited transit build accepted tier="ntcp2-transit" direction="inbound" transport="ntcp2" build_accepted=1 peer_hash_prefix=258303d4
2026-12-12T00:20:20.000000Z  INFO i2pr_daemon::transit_owner: unsolicited transit tunnel data forwarded tier="ntcp2-transit" direction="inbound" transport="ntcp2" tunnel_data_forwarded=1 peer_hash_prefix=258303d4
2026-12-12T00:40:00.000000Z  INFO i2pr_daemon: netdb store count at shutdown integration_store_count=1041
router shutdown cleanly
EOF
}

# Prints an ISO-8601 UTC timestamp the given number of seconds after
# midnight on the store fixtures' day.
store_stamp() {
  local seconds="$1"
  printf '2026-12-13T%02d:%02d:%02d.000000Z' \
    $(( seconds / 3600 )) $(( (seconds / 60) % 60 )) $(( seconds % 60 ))
}

# Writes one store-independent window. The second argument moves every
# fact except the lookups past the thirty-minute budget, so the same
# function writes both a gate that held and a gate that held too late.
# The lookups end at 00:25:40 either way, which keeps the late log
# clear of the exploration-idle stop.
write_store_logs() {
  local dir="$1"
  local late="${2:-0}"
  local log="$dir/store-pass.log"
  [ "$late" -eq 1 ] && log="$dir/store-late.log"
  {
    printf '2026-12-13T00:00:01.000000Z  INFO i2pr_daemon: router identity loaded router_prefix=2ec1012d\n'
    printf '2026-12-13T00:00:02.000000Z  INFO i2pr_daemon::bootstrap: netdb cache loaded from disk cache_loaded_count=1043\n'
    printf '2026-12-13T00:00:03.000000Z  INFO i2pr_daemon::bootstrap: netdb baseline captured after cache reload and reseed post_load_cache_count=1043\n'
    local i
    if [ "$late" -eq 0 ]; then
      for i in 30 60 90; do
        printf '%s  INFO i2pr_daemon: NTCP2 authenticated outbound link promoted direction="outbound" link_generation=%d peer_prefix=2ec1%04d\n' \
          "$(store_stamp "$i")" "$(( 500 + i ))" "$i"
      done
      for i in 45 75; do
        printf '%s  INFO i2pr_daemon: NTCP2 authenticated inbound link promoted direction="inbound" link_generation=%d peer_prefix=2ec1%04d\n' \
          "$(store_stamp "$i")" "$(( 500 + i ))" "$i"
      done
      for i in 120 180 240; do
        printf '%s  INFO i2pr_daemon::exploratory_build: exploratory tunnel installed tier="ntcp2-exploratory" tunnel_installed=1 exploratory_tunnel_count=%d\n' \
          "$(store_stamp "$i")" "$(( i / 60 ))"
      done
      printf '%s  INFO i2pr_daemon: netdb participation tick routing_table_len=41\n' "$(store_stamp 300)"
    fi
    for i in $(seq 1 60); do
      printf '%s  INFO i2pr_daemon: exploratory DatabaseLookup sent exploratory_lookup_sent=true peer_hash_prefix=aaaa0001 search_key_prefix=bbbb%04d\n' \
        "$(store_stamp $(( 360 + 20 * (i - 1) )))" "$i"
    done
    if [ "$late" -eq 1 ]; then
      for i in 1920 2040 2160; do
        printf '%s  INFO i2pr_daemon: NTCP2 authenticated outbound link promoted direction="outbound" link_generation=%d peer_prefix=2ec1%04d\n' \
          "$(store_stamp "$i")" "$(( 500 + i / 60 ))" "$i"
      done
      for i in 1980 2100; do
        printf '%s  INFO i2pr_daemon: NTCP2 authenticated inbound link promoted direction="inbound" link_generation=%d peer_prefix=2ec1%04d\n' \
          "$(store_stamp "$i")" "$(( 500 + i / 60 ))" "$i"
      done
      for i in 2220 2280 2340; do
        printf '%s  INFO i2pr_daemon::exploratory_build: exploratory tunnel installed tier="ntcp2-exploratory" tunnel_installed=1 exploratory_tunnel_count=%d\n' \
          "$(store_stamp "$i")" "$(( (i - 2160) / 60 ))"
      done
      printf '%s  INFO i2pr_daemon: netdb participation tick routing_table_len=41\n' "$(store_stamp 2400)"
      printf '%s  INFO i2pr_daemon: netdb participation tick routing_table_len=47\n' "$(store_stamp 2460)"
    else
      printf '%s  INFO i2pr_daemon: netdb participation tick routing_table_len=47\n' "$(store_stamp 1620)"
    fi
    printf '2026-12-13T00:15:00.000000Z  INFO i2pr_runtime::ssu2_runtime: peer test confirmed the declared external host transition="confirmed_external_installed"\n'
    printf '2026-12-13T00:15:01.000000Z  INFO i2pr_daemon::peer_test_three_party: the three-party peer test confirmed direct reachability transition="three_party_peer_test_outcome" outcome="direct_reachability_confirmed"\n'
    printf '2026-12-13T01:05:00.000000Z  INFO i2pr_daemon::router_info_publication_task: the published RouterInfo names the declared external host on NTCP2 transition="public_ntcp2_address_installed" branch="classed" class_letter="N" reachable=true\n'
    printf '2026-12-13T01:10:00.000000Z  INFO i2pr_daemon::transit_owner: unsolicited transit build accepted tier="ntcp2-transit" direction="inbound" transport="ntcp2" build_accepted=1 peer_hash_prefix=258303d4\n'
    printf '2026-12-13T01:11:00.000000Z  INFO i2pr_daemon::transit_owner: unsolicited transit tunnel data forwarded tier="ntcp2-transit" direction="inbound" transport="ntcp2" tunnel_data_forwarded=1 peer_hash_prefix=258303d4\n'
    printf '2026-12-13T01:30:00.000000Z  INFO i2pr_daemon: netdb store count at shutdown integration_store_count=1201\n'
    printf 'router shutdown cleanly\n'
  } >"$log"
}

self_test() {
  local dir
  dir="$(mktemp -d)"
  trap 'rm -rf "$dir"' RETURN
  write_logs "$dir"
  write_store_logs "$dir"
  write_store_logs "$dir" 1
  # A fixture identity file stands in for the data directory's, so the
  # identity fact stays a real file fact in the self-test too.
  : >"$dir/router.identity"
  DATA_DIR="$dir"
  IDENTITY_MTIME="$(mtime_seconds "$dir/router.identity")"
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

  # The live hour reads the normalized log.clean, not the raw fixture.
  hour_creator() {
    local log="$1"
    refresh "$log"
    local gate
    gate="$(gate_lineno "$log.clean")"
    [ -n "$gate" ] || fail "self-test: the hour log must have a gate line"
    window_forward_creator "$log.clean" "$gate"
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
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_install_branch=classed' \
    || fail "self-test: the classed branch must be recorded"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_install_class=N' \
    || fail "self-test: the installed class letter must be recorded"

  # The live hour uses the same explicit gate bound as the summary. Its
  # helper must find the post-gate accept/forward pair and reject an
  # accept without a forward, another session's forward, and a pre-gate
  # accept.
  out="$(hour_creator "$dir/pass.log")"
  [ "$out" = "258303d4" ] \
    || fail "self-test: the hour must find the forwarded creator"

  # Plan 596 section 4.6: a classless install line is accepted as
  # classless, never sets the class-install bit, and carries neither a
  # class letter nor a bandwidth letter.
  sed 's/branch="classed" class_letter="N"/branch="classless"/' \
    "$dir/pass.log" >"$dir/classless-install.log"
  out="$(must_pass "a classless install" "$dir/classless-install.log")"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_install_branch=classless' \
    || fail "self-test: a classless install must record its branch"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_class_install=0' \
    || fail "self-test: a classless install must not set the class-install bit"
  if printf '%s\n' "$out" | grep -q '^public_ntcp2_install_class='; then
    fail "self-test: a classless install must not carry a class letter"
  fi
  if printf '%s\n' "$out" | grep -q '^bandwidth_letter='; then
    fail "self-test: a classless install must not carry a bandwidth letter"
  fi

  # An install printed only inside the retirement allowance belongs to a
  # record the window did not publish, so it is not counted. The bound is
  # the shutdown marker, exactly as it is for an accept.
  grep -v "$INSTALL_MESSAGE" "$dir/pass.log" \
    | awk -v late='2026-12-12T00:39:00.000000Z  INFO i2pr_daemon::router_info_publication_task: the published RouterInfo names the declared external host on NTCP2 transition="public_ntcp2_address_installed" branch="classed" class_letter="N"' '
        $0 == "router shutdown cleanly" {
          print "2026-12-12T00:39:00.000000Z  INFO i2pr_runtime: during graceful shutdown transport_sessions=1"
          print late
        }
        { print }
      ' >"$dir/install-late.log"
  out="$(must_pass "an install after the signal" "$dir/install-late.log")"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_class_install=0' \
    || fail "self-test: an install after the signal must not be counted"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_install_branch=absent' \
    || fail "self-test: a post-signal install must leave the branch absent"
  if printf '%s\n' "$out" | grep -q '^public_ntcp2_install_class='; then
    fail "self-test: a post-signal install must not carry a class letter"
  fi
  if printf '%s\n' "$out" | grep -q '^bandwidth_letter='; then
    fail "self-test: a post-signal install must not carry a bandwidth letter"
  fi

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
  out="$(hour_creator "$dir/no-forward.log")"
  [ -z "$out" ] || fail "self-test: an accept without a forward must not start the hour"

  # A forward on another session does not answer for this accept.
  cp "$dir/no-forward.log" "$dir/other-peer.log"
  grep "$FORWARD_MESSAGE" "$dir/pass.log" \
    | sed 's/peer_hash_prefix=258303d4/peer_hash_prefix=99999999/' \
    >>"$dir/other-peer.log"
  must_block "a forward on another session" "$dir/other-peer.log" "no-tunnel-data"
  out="$(hour_creator "$dir/other-peer.log")"
  [ -z "$out" ] || fail "self-test: another session's forward must not start the hour"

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
  out="$(hour_creator "$dir/pre-gate.log")"
  [ -z "$out" ] || fail "self-test: a pre-gate accept must not start the hour"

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

  # Plan 595 section 10: the store-independent gate. The pass fixture
  # carries no floodfill growth at all, so it answers the third bullet
  # too: the growth predicate is no longer this plan's gate.
  GATE_POLICY=store-independent
  out="$(must_pass "the store gate" "$dir/store-pass.log")"
  printf '%s\n' "$out" | grep -qx 'integration_gate_kind=store-independent' \
    || fail "self-test: the store gate must record its kind"
  printf '%s\n' "$out" | grep -qx 'gate_facts=6' \
    || fail "self-test: the store gate must record six facts"
  printf '%s\n' "$out" | grep -qx 'gate_identity=stable' \
    || fail "self-test: the store gate must record a loaded identity"
  printf '%s\n' "$out" | grep -qx 'gate_cache=1043' \
    || fail "self-test: the store gate must record the baseline count"
  printf '%s\n' "$out" | grep -qx 'gate_tunnels=3' \
    || fail "self-test: the store gate must count the tunnel installs"
  printf '%s\n' "$out" | grep -qx 'gate_lookups=60' \
    || fail "self-test: the store gate must count the lookups"
  printf '%s\n' "$out" | grep -qx 'gate_ntcp2_links=5' \
    || fail "self-test: the store gate must count authenticated links in either direction"
  printf '%s\n' "$out" | grep -qx 'gate_table_first=41' \
    || fail "self-test: the store gate must record the first table length"
  printf '%s\n' "$out" | grep -qx 'gate_table_max=47' \
    || fail "self-test: the store gate must record the table maximum"
  printf '%s\n' "$out" | grep -qx 'gate_seconds=1617' \
    || fail "self-test: the store gate must record when it held"
  printf '%s\n' "$out" | grep -qx 'bandwidth_letter=N' \
    || fail "self-test: a store window that installed the class keeps its letter"

  # Plan 595 section 2: a classless publication tick carries no
  # letter, whatever the enforced rates imply.
  grep -v "$INSTALL_MESSAGE" "$dir/store-pass.log" >"$dir/store-classless.log"
  out="$(must_pass "a store gate without the classed install" "$dir/store-classless.log")"
  if printf '%s\n' "$out" | grep -q '^bandwidth_letter='; then
    fail "self-test: a classless store window must carry no letter"
  fi
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_class_install=0' \
    || fail "self-test: the classless store window must record the missing install"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_install_branch=absent' \
    || fail "self-test: a store window without an install line must record absent"

  # Plan 596 section 4.6: an explicit classless install line stays
  # classless and carries no class or bandwidth letter.
  sed 's/branch="classed" class_letter="N"/branch="classless"/' \
    "$dir/store-pass.log" >"$dir/store-classless-install.log"
  out="$(must_pass "a store gate with a classless install" \
    "$dir/store-classless-install.log")"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_install_branch=classless' \
    || fail "self-test: a store classless install must record its branch"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_class_install=0' \
    || fail "self-test: a store classless install must not set the class-install bit"
  if printf '%s\n' "$out" | grep -q '^public_ntcp2_install_class='; then
    fail "self-test: a store classless install must not carry a class letter"
  fi
  if printf '%s\n' "$out" | grep -q '^bandwidth_letter='; then
    fail "self-test: a store classless install must not carry a bandwidth letter"
  fi

  # Plan 595 section 8: a store window that accepts and forwards
  # nothing is its own blocked name, and the blocked file still
  # records the gate and its six facts.
  grep -v "$FORWARD_MESSAGE" "$dir/store-pass.log" >"$dir/store-no-forward.log"
  local blocked_status
  set +e
  out="$( summarize "$dir/store-no-forward.log" 2>&1 )"
  blocked_status=$?
  set -e
  [ "$blocked_status" -eq 3 ] \
    || fail "self-test: a store accept without a forward must be blocked"
  printf '%s\n' "$out" | grep -qx 'blocked=no-tunnel-data' \
    || fail "self-test: a store accept without a forward must be no-tunnel-data"
  printf '%s\n' "$out" | grep -qx 'gate_facts=6' \
    || fail "self-test: a blocked store window must record its six facts"
  printf '%s\n' "$out" | grep -qx 'integration_gate_kind=store-independent' \
    || fail "self-test: a blocked store window must record its kind"

  # A growth line does not answer for a missing fact: the sixth fact
  # is the authenticated NTCP2 link count, so this log has growth but no gate.
  awk -v growth="$(printf '%s  INFO i2pr_daemon::bootstrap: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=aaaa0001 new_floodfills=1 baseline_excluded=1' "$(store_stamp 200)")" '
      { print }
      /baseline captured/ { print growth }
    ' "$dir/store-pass.log" \
    | grep -v -e "$INBOUND_MESSAGE" -e "$OUTBOUND_MESSAGE" >"$dir/store-growth.log"
  must_fail "a growth line with no sixth fact" "$dir/store-growth.log" \
    "integration-not-established"

  # The first tick after the baseline is the reference, so a table that
  # never grows five above it never holds the gate.
  grep -v 'routing_table_len=47' "$dir/store-pass.log" >"$dir/store-flat.log"
  must_fail "a table that never grows" "$dir/store-flat.log" \
    "integration-not-established"

  # Ten consecutive lookup-free minutes after the baseline stop the run
  # before the budget can expire.
  awk '/exploratory DatabaseLookup sent/ { n++; if (n > 10) { next } } { print }' \
    "$dir/store-pass.log" >"$dir/store-idle.log"
  must_fail "a lookup-free ten minutes" "$dir/store-idle.log" "exploration-idle"

  # Every fact holding after the budget is an absent gate at the budget.
  must_fail "a gate that held after the budget" "$dir/store-late.log" \
    "integration-not-established"

  # Fact 1 has two parts: an unchanged identity file, and the load
  # logged before the baseline. A log that names the identity after
  # the baseline never observed the load.
  awk '
      /router identity loaded/ { next }
      { print }
      /baseline captured/ {
        print "2026-12-13T00:00:04.000000Z  INFO i2pr_daemon: router identity loaded router_prefix=2ec1012d"
      }
    ' "$dir/store-pass.log" >"$dir/store-late-identity.log"
  must_fail "an identity logged after the baseline" "$dir/store-late-identity.log" \
    "integration-not-established"

  # The stop is a gap anywhere inside the window, not only the one that
  # reaches the gate: these sixty lookups straddle a ten-minute gap and
  # every other fact still holds, so the log is not a slow gate.
  awk '
      /exploratory DatabaseLookup sent/ {
        n++
        seconds = (n <= 20) ? 60 + 10 * (n - 1) : 660 + 10 * (n - 1)
        printf "2026-12-13T%02d:%02d:%02d.000000Z  INFO i2pr_daemon: exploratory DatabaseLookup sent exploratory_lookup_sent=true peer_hash_prefix=aaaa%04d\n", \
          int(seconds / 3600), int(seconds / 60) % 60, seconds % 60, n
        next
      }
      { print }
    ' "$dir/store-pass.log" >"$dir/store-gap.log"
  must_fail "a lookup gap that resumed" "$dir/store-gap.log" "exploration-idle"

  # Plan 618: a two-pass bootstrap with a pre-reseed baseline must
  # measure from the last baseline, not the zero pre-reseed count or the
  # pre-reseed tunnel event.
  awk '
    /netdb baseline captured/ && !inserted {
      printf "2026-12-13T00:00:02.500000Z  INFO i2pr_daemon::bootstrap: netdb baseline captured after cache reload and reseed post_load_cache_count=0\n"
      printf "2026-12-13T00:00:02.600000Z  INFO i2pr_daemon::exploratory_build: exploratory tunnel installed tier=\"ntcp2-exploratory\" tunnel_installed=1 exploratory_tunnel_count=99\n"
      print
      printf "2026-12-13T00:00:03.500000Z  INFO i2pr_daemon: bootstrap pipeline completed state=ready-for-network-integration record_count=1043 floodfill_advertisers=0\n"
      inserted = 1
      next
    }
    { print }
  ' "$dir/store-pass.log" >"$dir/store-two-pass.log"
  out="$(must_pass "a two-pass bootstrap baseline" "$dir/store-two-pass.log")"
  printf '%s\n' "$out" | grep -qx 'gate_cache=1043' \
    || fail "self-test: the last post-reseed baseline must be used"
  printf '%s\n' "$out" | grep -qx 'gate_tunnels=3' \
    || fail "self-test: pre-reseed tunnel events must not count"

  # Plan 618 gate-only evidence shape: requires the six facts, the stock
  # confirmation, confirmed external install, and reachable classed
  # install in order, and never claims transit fields.
  GATE_ONLY=1
  out="$(must_pass "the gate-only window" "$dir/store-pass.log")"
  printf '%s\n' "$out" | grep -qx 'tier=ntcp2-integration' \
    || fail "self-test: gate-only evidence must name its tier"
  printf '%s\n' "$out" | grep -qx 'gate_facts=6' \
    || fail "self-test: gate-only evidence must record six facts"
  printf '%s\n' "$out" | grep -qx 'peer_test_outcome=direct_reachability_confirmed' \
    || fail "self-test: gate-only evidence must record the stock outcome"
  printf '%s\n' "$out" | grep -qx 'confirmed_external_installed=1' \
    || fail "self-test: gate-only evidence must record the confirmed endpoint"
  printf '%s\n' "$out" | grep -qx 'public_ntcp2_reachable=1' \
    || fail "self-test: gate-only evidence must record the reachable install"
  if printf '%s\n' "$out" | grep -q '^build_accepted='; then
    fail "self-test: gate-only evidence must not claim a transit build"
  fi
  grep -v 'outcome=\"direct_reachability_confirmed\"' "$dir/store-pass.log" \
    >"$dir/store-gate-only-no-outcome.log"
  must_fail "gate-only without the stock outcome" \
    "$dir/store-gate-only-no-outcome.log" \
    "the stock-confirmed peer test and reachable classed install must follow in order before shutdown"
  sed 's/reachable=true/reachable=false/' "$dir/store-pass.log" \
    >"$dir/store-gate-only-unreachable.log"
  must_fail "gate-only without reachable=true" \
    "$dir/store-gate-only-unreachable.log" \
    "the stock-confirmed peer test and reachable classed install must follow in order before shutdown"
  GATE_ONLY=0

  # A minted identity is a replaced input, not a loaded one.
  IDENTITY_MTIME=0
  must_fail "a minted identity" "$dir/store-pass.log" \
    "the identity file was replaced while the window was running"
  IDENTITY_MTIME="$(mtime_seconds "$dir/router.identity")"
  GATE_POLICY=floodfill-growth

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
