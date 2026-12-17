#!/usr/bin/env bash
# Evidence checker for one sanitized classed dual-transport install
# observation, or its rejections under --self-test. It never contacts the
# network.
#
#   bash scripts/check-public-join-classed-install-evidence.sh --self-test
#   bash scripts/check-public-join-classed-install-evidence.sh <evidence-file>
set -euo pipefail

fail() {
  echo "public-join-classed-install evidence: $*" >&2
  exit 1
}

require_line() {
  local file="$1"
  local line="$2"
  grep -F -x -q -- "$line" "$file"
}

# Prints the value of an exact name=value line, or nothing.
field_value() {
  awk -v name="$2" '
    index($0, name "=") == 1 { print substr($0, length(name) + 2); exit }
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

check_file() {
  local file="$1"
  [[ -f "$file" ]] || fail "evidence file is missing"
  require_line "$file" "tier=ntcp2-classed-install" \
    || fail "tier must be ntcp2-classed-install"
  require_line "$file" "transition=public_ntcp2_address_installed" \
    || fail "transition must name the observed install"
  require_line "$file" "branch=classed" \
    || fail "the observed branch must be classed"
  require_line "$file" "public_ntcp2_class_install=1" \
    || fail "the classed install must be recorded as observed"
  require_line "$file" "local_caps_f=0" \
    || fail "the local record must not carry caps=f"
  require_line "$file" "router_version=0.9.62" \
    || fail "router.version must stay 0.9.62"
  require_line "$file" "ssu2_qualified=1" \
    || fail "the SSU2 qualification predicate must be recorded true"
  require_line "$file" "ntcp2_qualified=1" \
    || fail "the NTCP2 qualification predicate must be recorded true"
  require_line "$file" "identity_stable=1" \
    || fail "the observation must record a loaded identity that stayed unchanged"
  require_line "$file" "install_before_shutdown=1" \
    || fail "the install must be observed before shutdown"
  require_line "$file" "participation_default=0" \
    || fail "participation must stay default-off"
  require_line "$file" "second_router=0" \
    || fail "a second local router must not be started"
  require_line "$file" "published_lan_host=0" \
    || fail "the LAN host must not be published"
  require_line "$file" "shutdown=1" \
    || fail "run did not shut down cleanly"

  grep -E -q -x 'public_ntcp2_install_class=[KLMNOPX]' "$file" \
    || fail "the observed class letter must be one of KLMNOPX"
  local bottleneck share observed computed letter seconds
  bottleneck="$(field_value "$file" bandwidth_bottleneck_kib)"
  share="$(field_value "$file" bandwidth_share_percent)"
  observed="$(field_value "$file" public_ntcp2_install_class)"
  letter="$(field_value "$file" bandwidth_letter)"
  [[ "$bottleneck" =~ ^[0-9]+$ ]] \
    || fail "the limiting rate must be recorded in KiB"
  [[ "$share" =~ ^[0-9]+$ ]] || fail "the share must be recorded"
  [ "$share" -ge 1 ] && [ "$share" -le 100 ] \
    || fail "the share must be 1 through 100"
  computed="$(class_letter "$bottleneck" "$share")"
  [ "$observed" = "$computed" ] \
    || fail "the observed class letter must match the recorded rates"
  [ "$letter" = "$computed" ] \
    || fail "the derived bandwidth letter must match the recorded rates"
  require_line "$file" "bandwidth_letter=$computed" \
    || fail "the bandwidth letter must record the derived class"
  seconds="$(field_value "$file" observation_seconds)"
  case "$seconds" in
    ''|*[!0-9]*) fail "observation_seconds must be a number" ;;
  esac
  [ "$seconds" -ge 0 ] && [ "$seconds" -le 600 ] \
    || fail "the observation must stay inside the ten-minute deadline"

  if grep -F -q -x 'caps=f' "$file"; then
    fail "caps=f must be rejected"
  fi
  if grep -E -q '^(local_caps_f=1|second_router=1|published_lan_host=1|identity_stable=0|ssu2_qualified=0|ntcp2_qualified=0|public_ntcp2_class_install=0|branch=classless)' "$file"; then
    fail "evidence contradicts a classed pass"
  fi
  if grep -E -q '^transition=absent$' "$file"; then
    fail "evidence contradicts the observed install transition"
  fi
  awk -F= '
    $1 == "router_version" && $0 != "router_version=0.9.62" { bad = 1 }
    $1 == "transition" && $0 != "transition=public_ntcp2_address_installed" { bad = 1 }
    END { exit(bad ? 1 : 0) }
  ' "$file" || fail "evidence contradicts the pinned router version or install transition"
  if grep -E -q 'https?://|BEGIN |[0-9a-f]{64}' "$file"; then
    fail "evidence contains a URL, PEM material, or a full hash"
  fi
  if grep -E -q '192\.168\.|10\.|127\.' "$file"; then
    fail "evidence carries a non-routable host token"
  fi
}

self_test() {
  local dir
  dir="$(mktemp -d)"

  cat >"$dir/pass.txt" <<'EOF'
tier=ntcp2-classed-install
transition=public_ntcp2_address_installed
branch=classed
public_ntcp2_install_class=N
public_ntcp2_class_install=1
bandwidth_bottleneck_kib=128
bandwidth_share_percent=100
bandwidth_letter=N
local_caps_f=0
router_version=0.9.62
ssu2_qualified=1
ntcp2_qualified=1
identity_stable=1
install_before_shutdown=1
observation_seconds=37
participation_default=0
second_router=0
published_lan_host=0
shutdown=1
EOF
  check_file "$dir/pass.txt"

  must_reject() {
    local file="$1"
    local label="$2"
    if ( check_file "$file" ) >/dev/null 2>&1; then
      fail "self-test: $label must be rejected"
    fi
  }

  awk '$0 == "public_ntcp2_install_class=N" { print "public_ntcp2_install_class=O"; next } { print }' \
    "$dir/pass.txt" >"$dir/class-mismatch.txt"
  must_reject "$dir/class-mismatch.txt" "a class letter contradicting the rates"

  awk '$0 == "bandwidth_bottleneck_kib=128" { print "bandwidth_bottleneck_kib=129"; next } { print }' \
    "$dir/pass.txt" >"$dir/rate-mismatch.txt"
  must_reject "$dir/rate-mismatch.txt" "a rate that derives a different class"

  awk '$0 == "public_ntcp2_class_install=1" { print "public_ntcp2_class_install=0"; next } { print }' \
    "$dir/pass.txt" >"$dir/no-observed-class.txt"
  must_reject "$dir/no-observed-class.txt" "a missing classed install observation"

  awk '$0 == "branch=classed" { print "branch=classless"; next }
       $0 == "public_ntcp2_class_install=1" { print "public_ntcp2_class_install=0"; next }
       $0 == "public_ntcp2_install_class=N" { next } { print }' \
    "$dir/pass.txt" >"$dir/classless.txt"
  must_reject "$dir/classless.txt" "a classless install presented as classed"

  awk '$0 == "transition=public_ntcp2_address_installed" { print "transition=absent"; next } { print }' \
    "$dir/pass.txt" >"$dir/absent.txt"
  must_reject "$dir/absent.txt" "an absent install"

  awk '$0 == "local_caps_f=0" { print "local_caps_f=1"; next } { print }' \
    "$dir/pass.txt" >"$dir/caps.txt"
  must_reject "$dir/caps.txt" "caps=f"

  awk '$0 == "router_version=0.9.62" { print "router_version=0.9.61"; next } { print }' \
    "$dir/pass.txt" >"$dir/version.txt"
  must_reject "$dir/version.txt" "a version other than 0.9.62"

  awk '$0 == "ntcp2_qualified=1" { print "ntcp2_qualified=0"; next } { print }' \
    "$dir/pass.txt" >"$dir/ntcp2-unqualified.txt"
  must_reject "$dir/ntcp2-unqualified.txt" "an unqualified NTCP2 address"

  awk '$0 == "ssu2_qualified=1" { print "ssu2_qualified=0"; next } { print }' \
    "$dir/pass.txt" >"$dir/ssu2-unqualified.txt"
  must_reject "$dir/ssu2-unqualified.txt" "an unqualified SSU2 address"

  awk '$0 == "identity_stable=1" { print "identity_stable=0"; next } { print }' \
    "$dir/pass.txt" >"$dir/identity.txt"
  must_reject "$dir/identity.txt" "an identity that changed"

  awk '$0 == "observation_seconds=37" { print "observation_seconds=601"; next } { print }' \
    "$dir/pass.txt" >"$dir/deadline.txt"
  must_reject "$dir/deadline.txt" "an observation past the ten-minute deadline"

  awk '$0 == "shutdown=1" { print "shutdown=0"; next } { print }' \
    "$dir/pass.txt" >"$dir/shutdown.txt"
  must_reject "$dir/shutdown.txt" "an unclean shutdown"

  cp "$dir/pass.txt" "$dir/caps-line.txt"
  printf '%s\n' 'caps=f' >>"$dir/caps-line.txt"
  must_reject "$dir/caps-line.txt" "a caps=f line"

  cp "$dir/pass.txt" "$dir/url.txt"
  printf '%s\n' 'note=https://example.invalid/' >>"$dir/url.txt"
  must_reject "$dir/url.txt" "a URL"

  cp "$dir/pass.txt" "$dir/lan.txt"
  printf '%s\n' 'host=192.168.182.143' >>"$dir/lan.txt"
  must_reject "$dir/lan.txt" "a LAN host token"

  rm -rf "$dir"
}

if [ $# -eq 1 ] && [ "$1" = "--self-test" ]; then
  self_test
  echo "public-join-classed-install evidence: self-test ok"
  exit 0
fi
[ $# -eq 1 ] || { echo "usage: $0 --self-test | <evidence-file>" >&2; exit 2; }
check_file "$1"
echo "public-join-classed-install evidence: ok"
