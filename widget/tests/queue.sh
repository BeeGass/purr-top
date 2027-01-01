#!/bin/sh
# Read-only scheduler fixture shared by the Unix and Windows/WSL checks.
set -eu
printf '%s\n' "$*" >> "$0.calls"
test "$#" -eq 2 && test "$1" = queue && test "$2" = --json || exit 1
printf '%s\n' '{"jobs":[{"job_id":11,"job_state":["RUNNING"]},{"job_id":12,"job_state":["PENDING"]}]}'
