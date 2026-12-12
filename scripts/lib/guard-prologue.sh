#!/usr/bin/env bash
# Shared prologue for the static guards. Sourced, never executed.
#
# Sourcing it gives every guard the same contract, so the parts that must not
# drift are written once:
#
#   set -euo pipefail          the first failing command ends the guard
#   bash 4 requirement         declared here as well as inline in the eight
#                              scripts that need a specific construct
#   nullglob                   an unmatched glob is an empty list, never a
#                              literal path that grep reports as "no match"
#   GUARD_ROOT                 the repository root, derived from this file
#   fail <message>             one collector, so a rule cannot report and go on
#   require_files <label> ...  refuse an empty file list instead of scanning it
#   require_path <label> <p>   refuse a target that does not exist
#   guard_report <label>       print the tally; non-zero exit when it is not 0
#
# A guard that cannot source this file must stop: the caller's
# `source ... || { echo ...; exit 2; }` is what keeps it from running with no
# prologue at all. Exit 2 means "the guard could not run"; a violation is 1.
#
# GUARD_NAME names the guard in messages; a caller that sets it before sourcing
# gets that name, and one that does not is still readable.

if [ -z "${BASH_VERSINFO:-}" ] || [ "${BASH_VERSINFO[0]}" -lt 4 ]; then
  echo "guard-prologue: requires bash 4 or newer" >&2
  exit 2
fi

set -euo pipefail
shopt -s nullglob

GUARD_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
guard_failures=0

fail() {
  printf '%s: FAIL: %s\n' "${GUARD_NAME:-guard}" "${1:-unspecified failure}" >&2
  guard_failures=$((guard_failures + 1))
}

require_files() {
  local label="${1:-file list}"
  shift || true
  if [ "$#" -eq 0 ]; then
    fail "${label}: no file matched, so the rule would pass vacuously"
    return 1
  fi
  return 0
}

require_path() {
  local label="${1:-path}" target="${2:-}"
  if [ ! -e "${target}" ]; then
    fail "${label}: expected path is missing: ${target}"
    return 1
  fi
  return 0
}

guard_report() {
  local label="${1:-guard}"
  if [ "${guard_failures}" -ne 0 ]; then
    printf '%s: %d violation(s)\n' "${label}" "${guard_failures}" >&2
    return 1
  fi
  printf '%s: ok\n' "${label}"
  return 0
}
