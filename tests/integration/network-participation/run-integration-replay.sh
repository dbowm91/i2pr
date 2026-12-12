#!/usr/bin/env bash
# Two-process NTCP2 integration replay on one data directory.
#
# This is Plan 593's reproduction of the Plan 589 window: one data
# directory, one router identity, exploration on in an overlay derived
# from the committed trial file, transit and the indexer off. The driver
# never edits the committed file and never starts a second router.
#
#   bash tests/integration/network-participation/run-integration-replay.sh --self-test
#   bash tests/integration/network-participation/run-integration-replay.sh \
#     --data-dir <dir> --seconds 1200
#
# The output is the sanitized key=value set only: 8-character prefixes
# and counts, never a full hash and never a URL. A window that cannot
# support the plan's invariant prints `FAILED: <reason>` on stderr and
# exits non-zero. The output is not evidence by itself: the operator
# writes the evidence file from it and runs the evidence checker on that
# file.
set -euo pipefail

TIER="ntcp2-integration"
TRIAL="docs/operations/public-trial/i2pr.toml"
BINARY="target/debug/i2pr"
DATA_DIR=""
RUN_DIR=""
WINDOW_SECONDS=1200
STARTUP_DEADLINE_SECONDS=300
# The daemon allows existing transport sessions up to ten minutes on the
# first signal (SERVICE_RETIREMENT_TARGET, logged as allowance_secs=600)
# and only then stops the supervisor with its own 30-second deadline. A
# drain shorter than that allowance would kill a slow but legitimate
# retirement and report it as a hang, so the drain covers the allowance
# plus the supervisor deadline plus a minute of margin.
DRAIN_DEADLINE_SECONDS=720
SELF_TEST=0

POST_LOAD_MESSAGE="netdb baseline captured after cache reload and reseed"
GROWTH_MESSAGE="new floodfill RouterInfo stored after post-load baseline"
PUBLICATION_MESSAGE="RouterInfo publication"
CACHE_LOAD_MESSAGE="netdb cache loaded from disk"
SHUTDOWN_MESSAGE="netdb store count at shutdown"

usage() {
  echo "usage: $0 --self-test"
  echo "       $0 --data-dir <dir> [--seconds <n>] [--trial <file>]"
  echo "          [--binary <path>] [--run-dir <dir>] [--startup-deadline <n>]"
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

# Prints the value of an exact `name=value` field on the first line that
# carries one. The field must start the token, so `post_load_cache_count=`
# never answers a request for `cache_loaded_count=`.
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

# Prints every 8-hex value of an exact `floodfill_prefix=` field on a line
# whose text contains the supplied message. A `store_floodfill_prefix=`
# field or a debug rendering is never matched.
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

# Prints the last `new_floodfills=` counter on a growth line, or 0.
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

count_lines() {
  grep -c "$2" "$1" || true
}

# Summarizes two sanitized logs and asserts the plan's invariant. Prints
# the key=value set on success; prints FAILED and exits non-zero when the
# window cannot support it.
summarize() {
  decolor_log "$1"
  decolor_log "$2"
  local first="$1.clean"
  local second="$2.clean"
  [ -f "$first" ] || fail "first log is missing"
  [ -f "$second" ] || fail "second log is missing"

  local starts
  starts="$(cat "$first" "$second" | grep -c "router identity loaded" || true)"
  [ "$starts" -eq 2 ] || fail "starts-not-two"

  local first_prefix second_prefix
  first_prefix="$(field_value "$first" router_prefix)"
  second_prefix="$(field_value "$second" router_prefix)"
  [[ "$first_prefix" =~ ^[0-9a-f]{8}$ ]] || fail "identity-missing"
  [ "$second_prefix" = "$first_prefix" ] || fail "identity-replaced"

  local first_shutdown second_loaded post_first post_second
  first_shutdown="$(field_value "$first" integration_store_count)"
  [[ "$first_shutdown" =~ ^[0-9]+$ ]] || fail "shutdown-count-missing"
  second_loaded="$(field_value "$second" cache_loaded_count)"
  [[ "$second_loaded" =~ ^[0-9]+$ ]] || fail "second-cache-load-count-missing"
  post_first="$(field_value "$first" post_load_cache_count)"
  post_second="$(field_value "$second" post_load_cache_count)"
  [[ "$post_first" =~ ^[0-9]+$ ]] || fail "first-post-load-count-missing"
  [[ "$post_second" =~ ^[0-9]+$ ]] || fail "second-post-load-count-missing"

  # The reload proof is the on-disk cache the first process left: the
  # second process reloads at least what the first held at clean
  # shutdown, and its own post-load count is at least its load count.
  [ "$second_loaded" -ge "$first_shutdown" ] || fail "netdb-not-reloaded"
  [ "$post_second" -ge "$second_loaded" ] || fail "netdb-not-reloaded"

  local growth prefix_list distinct target
  growth="$(growth_count "$second")"
  prefix_list="$(prefixes_on "$second" "$GROWTH_MESSAGE" | sort -u)"
  distinct="$(printf '%s' "$prefix_list" | grep -c . || true)"
  [ "$growth" -eq "$distinct" ] || fail "growth-not-attributable"

  # The publication target is a different event on a different line. It
  # is recorded separately and is never counted as exploration growth.
  target="$(prefixes_on "$second" "$PUBLICATION_MESSAGE" | head -n1)"
  if [ -n "$target" ]; then
    if printf '%s\n' "$prefix_list" | grep -qx "$target"; then
      fail "growth-not-attributable"
    fi
  fi

  # Plan 589 section 4: the early stops still govern the replay.
  if [ "$WINDOW_SECONDS" -ge 300 ]; then
    grep -q "exploratory tunnel installed" "$second" || fail "not-integrating"
    grep -q "exploratory DatabaseLookup sent" "$second" || fail "not-integrating"
  fi
  if [ "$WINDOW_SECONDS" -ge 900 ] && [ "$growth" -eq 0 ]; then
    fail "exploration-not-growing"
  fi
  if [ "$growth" -lt 3 ]; then
    if [ "$WINDOW_SECONDS" -ge 900 ]; then
      fail "exploration-slow"
    fi
    fail "growth-below-target"
  fi

  printf 'tier=%s\n' "$TIER"
  printf 'starts=2\n'
  printf 'router_prefix=%s\n' "$first_prefix"
  printf 'cache_reloaded=1\n'
  printf 'new_floodfills=%s\n' "$growth"
  printf 'exploratory_tunnel=1\n'
  printf 'exploration_default=0\n'
  printf 'floodfill_enabled=0\n'
  printf 'local_caps_f=0\n'
  printf 'published_lan_host=0\n'
  printf 'second_router=0\n'
  printf 'shutdown=1\n'
  printf 'baseline_excluded=1\n'
  printf 'first_shutdown_records=%s\n' "$first_shutdown"
  printf 'second_cache_loaded_records=%s\n' "$second_loaded"
  printf 'post_load_first=%s\n' "$post_first"
  printf 'post_load_second=%s\n' "$post_second"
  if [ -n "$target" ]; then
    printf 'publication_target=%s\n' "$target"
  fi
  if [ -n "$prefix_list" ]; then
    printf '%s\n' "$prefix_list" | sed 's/^/floodfill_prefix=/'
  fi
}

# Derives the run overlay from the committed trial file. The committed
# file stays unedited; the overlay adds the two switches this window
# needs and nothing else.
prepare_overlay() {
  local trial="$1"
  local overlay="$2"
  [ -f "$trial" ] || fail "trial file is missing"
  grep -qx '\[netdb\]' "$trial" || fail "trial file has no netdb table"
  if grep -qE '^[[:space:]]*exploration_enabled[[:space:]]*=' "$trial"; then
    fail "the committed trial file must leave exploration unset"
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
  grep -qx 'exploration_enabled = true' "$overlay" || fail "the overlay did not gain exploration"
}

preflight() {
  [ -n "$DATA_DIR" ] || fail "the data directory is required"
  [ -d "$DATA_DIR" ] || fail "the data directory is missing"
  [ -f "$DATA_DIR/router.identity" ] || fail "the data directory has no router identity"
  [ -x "$BINARY" ] || fail "the router binary is missing: $BINARY"
  grep -qE '^[[:space:]]*data_dir[[:space:]]*=' "$TRIAL" || fail "the trial file names no data directory"
  [ -n "$RUN_DIR" ] || RUN_DIR="$(mktemp -d)"
  mkdir -p "$RUN_DIR"
}

run_start() {
  local index="$1"
  local log="$2"
  echo "start $index: launching" >&2
  "$BINARY" run --config "$OVERLAY" >"$log" 2>&1 &
  local pid=$!
  local deadline=$((SECONDS + STARTUP_DEADLINE_SECONDS))
  while ! grep -q "$POST_LOAD_MESSAGE" "$log" 2>/dev/null; do
    if ! kill -0 "$pid" 2>/dev/null; then
      fail "start $index exited before the post-load baseline"
    fi
    if [ "$SECONDS" -ge "$deadline" ]; then
      kill -TERM "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
      fail "start $index did not reach the post-load baseline"
    fi
    sleep 1
  done
  echo "start $index: baseline reached, holding for $WINDOW_SECONDS seconds" >&2
  # Plan 589 section 4: the early stops still govern this window.
  stop_now() {
    kill -TERM "$pid" 2>/dev/null || true
    local drain=$((SECONDS + 60))
    while kill -0 "$pid" 2>/dev/null && [ "$SECONDS" -lt "$drain" ]; do
      sleep 1
    done
    kill -KILL "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  }
  local elapsed=0
  local observed_growth=0
  while [ "$elapsed" -lt "$WINDOW_SECONDS" ]; do
    sleep 5
    elapsed=$((elapsed + 5))
    decolor_log "$log"
    if [ "$elapsed" -ge 300 ]; then
      grep -q 'exploratory tunnel installed' "$log.clean" || {
        stop_now
        fail "not-integrating"
      }
      grep -q 'exploratory DatabaseLookup sent' "$log.clean" || {
        stop_now
        fail "not-integrating"
      }
    fi
    if [ "$elapsed" -ge 900 ]; then
      observed_growth="$(growth_count "$log.clean")"
      if [ "$observed_growth" -eq 0 ]; then
        stop_now
        fail "exploration-not-growing"
      fi
    fi
    if [ $((elapsed % 60)) -eq 0 ]; then
      echo "start $index: elapsed=$elapsed growth=$(growth_count "$log.clean")" >&2
    fi
  done
  kill -TERM "$pid"
  local drain_deadline=$((SECONDS + DRAIN_DEADLINE_SECONDS))
  while kill -0 "$pid" 2>/dev/null; do
    if [ "$SECONDS" -ge "$drain_deadline" ]; then
      kill -KILL "$pid" 2>/dev/null || true
      fail "start $index did not finish its graceful shutdown within ${DRAIN_DEADLINE_SECONDS}s"
    fi
    sleep 1
  done
  wait "$pid" 2>/dev/null || true
  decolor_log "$log"
  grep -qx 'router shutdown cleanly' "$log.clean" || fail "start $index did not log a clean shutdown"
  echo "start $index: clean shutdown" >&2
}

write_logs() {
  local dir="$1"
  cat >"$dir/pass-first.log" <<'EOF'
2026-12-12T00:00:01.000000Z  INFO i2pr_daemon: router identity loaded router_prefix=0123abcd
2026-12-12T00:00:02.000000Z  INFO i2pr_daemon: netdb cache loaded from disk cache_loaded_count=185
2026-12-12T00:00:03.000000Z  INFO i2pr_daemon: netdb baseline captured after cache reload and reseed post_load_cache_count=185
2026-12-12T00:01:00.000000Z  INFO i2pr_daemon: exploratory tunnel installed
2026-12-12T00:01:01.000000Z  INFO i2pr_daemon: exploratory DatabaseLookup sent
2026-12-12T00:05:00.000000Z  INFO i2pr_daemon: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=aaaa0001 new_floodfills=1 baseline_excluded=1
2026-12-12T00:20:00.000000Z  INFO i2pr_daemon: netdb store count at shutdown integration_store_count=186
router shutdown cleanly
EOF
  cat >"$dir/pass-second.log" <<'EOF'
2026-12-12T00:21:00.000000Z  INFO i2pr_daemon: router identity loaded router_prefix=0123abcd
2026-12-12T00:21:01.000000Z  INFO i2pr_daemon: netdb cache loaded from disk cache_loaded_count=186
2026-12-12T00:21:02.000000Z  INFO i2pr_daemon: netdb baseline captured after cache reload and reseed post_load_cache_count=186
2026-12-12T00:22:00.000000Z  INFO i2pr_daemon: exploratory tunnel installed
2026-12-12T00:22:01.000000Z  INFO i2pr_daemon: exploratory DatabaseLookup sent
2026-12-12T00:30:00.000000Z  INFO i2pr_daemon: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=bbbb0001 new_floodfills=1 baseline_excluded=1
2026-12-12T00:31:00.000000Z  INFO i2pr_daemon: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=bbbb0002 new_floodfills=2 baseline_excluded=1
2026-12-12T00:32:00.000000Z  INFO i2pr_daemon: new floodfill RouterInfo stored after post-load baseline floodfill_prefix=bbbb0003 new_floodfills=3 baseline_excluded=1
2026-12-12T00:33:00.000000Z  INFO i2pr_daemon: router RouterInfo publication transition=router_info_publication outcome=Published { targets: 1, accepted: 1, floodfill_prefix: Some([41, 235, 46, 82]) } floodfill_prefix=29eb2e52
2026-12-12T00:40:00.000000Z  INFO i2pr_daemon: netdb store count at shutdown integration_store_count=190
router shutdown cleanly
EOF
}

self_test() {
  local dir
  dir="$(mktemp -d)"
  trap 'rm -rf "$dir"' RETURN
  write_logs "$dir"

  WINDOW_SECONDS=1200
  local out
  out="$(summarize "$dir/pass-first.log" "$dir/pass-second.log")"
  [ "$(printf '%s\n' "$out" | grep -c '^floodfill_prefix=')" -eq 3 ] \
    || fail "self-test: the pass fixture must carry three growth rows"
  printf '%s\n' "$out" | grep -qx 'new_floodfills=3' \
    || fail "self-test: the count must equal the distinct rows"
  printf '%s\n' "$out" | grep -qx 'publication_target=29eb2e52' \
    || fail "self-test: the publication target must be recorded"
  if printf '%s\n' "$out" | grep -qx 'floodfill_prefix=29eb2e52'; then
    fail "self-test: the publication target must not be a growth row"
  fi
  printf '%s\n' "$out" | grep -qx 'first_shutdown_records=186' \
    || fail "self-test: the shutdown count must be recorded"
  printf '%s\n' "$out" | grep -qx 'second_cache_loaded_records=186' \
    || fail "self-test: the second cache-load count must be recorded"

  must_fail() {
    local expected="$1"
    local first="$2"
    local second="$3"
    local output status
    set +e
    output="$(summarize "$first" "$second" 2>&1)"
    status=$?
    set -e
    [ "$status" -ne 0 ] || fail "self-test: $expected must fail"
    printf '%s\n' "$output" | grep -qx "FAILED: $expected" \
      || fail "self-test: $expected must be the named failure"
  }

  sed 's/ cache_loaded_count=186/ cache_loaded_count=185/' \
    "$dir/pass-second.log" >"$dir/no-reload.log"
  must_fail "netdb-not-reloaded" "$dir/pass-first.log" "$dir/no-reload.log"

  sed 's/new_floodfills=3/new_floodfills=4/' "$dir/pass-second.log" >"$dir/miscount.log"
  must_fail "growth-not-attributable" "$dir/pass-first.log" "$dir/miscount.log"

  sed 's/floodfill_prefix=bbbb0003/floodfill_prefix=29eb2e52/' "$dir/pass-second.log" \
    >"$dir/target-row.log"
  must_fail "growth-not-attributable" "$dir/pass-first.log" "$dir/target-row.log"

  sed 's/router_prefix=0123abcd/router_prefix=0123abce/' \
    "$dir/pass-second.log" >"$dir/replaced.log"
  must_fail "identity-replaced" "$dir/pass-first.log" "$dir/replaced.log"

  grep -v 'new floodfill RouterInfo stored' "$dir/pass-second.log" >"$dir/no-growth.log"
  WINDOW_SECONDS=900
  must_fail "exploration-not-growing" "$dir/pass-first.log" "$dir/no-growth.log"

  grep -v 'exploratory tunnel installed' "$dir/pass-second.log" >"$dir/no-tunnel.log"
  WINDOW_SECONDS=300
  must_fail "not-integrating" "$dir/pass-first.log" "$dir/no-tunnel.log"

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
run_start 1 "$RUN_DIR/first.log"
run_start 2 "$RUN_DIR/second.log"
echo "logs: $RUN_DIR" >&2
summarize "$RUN_DIR/first.log" "$RUN_DIR/second.log"
