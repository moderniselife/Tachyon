#!/usr/bin/env bash
# Re-runs a TestFlight run's failed jobs when GitHub never assigned one a runner
# ("The job was not acquired by Runner of type hosted even after multiple attempts"):
# the job ends "cancelled" without running a step, so the build never reaches TestFlight.
# Any other failure is left alone.
#   testflight_retry.sh <run id>      (GH_REPO names the repository)
set -euo pipefail
run="$1"
retries="${RETRIES:-5}"
poll="${POLL_SECONDS:-60}"
# Minutes to wait before each retry. The xcode-27 runners are few and CI's Apple jobs use them
# too, so retrying straight away often lands in the same busy spell (iOS missed TestFlight on
# 29 December after two back-to-back retries while tvOS had built). Waiting longer each time
# gives a runner a chance to come free.
read -ra waits <<< "${RETRY_WAIT_MINUTES:-5 10 20 30 30}"

never_got_a_runner() {
  local job
  for job in $(gh api "repos/$GH_REPO/actions/runs/$run/jobs?filter=latest" \
      -q '.jobs[] | select(.conclusion == "failure" or .conclusion == "cancelled") | .id'); do
    if gh api "repos/$GH_REPO/check-runs/$job/annotations" -q '.[].message' \
        | grep -q "was not acquired by Runner"; then
      return 0
    fi
  done
  return 1
}

# A newer run carries these changes too; re-running this one would upload older code after it.
superseded() {
  local newer
  newer=$(gh api "repos/$GH_REPO/actions/workflows/testflight.yml/runs?branch=main&per_page=20" \
    -q "[.workflow_runs[] | select(.id > $run and .conclusion != \"cancelled\")] | length")
  [ "$newer" -gt 0 ]
}

for ((try = 1; try <= retries; try++)); do
  if ! never_got_a_runner; then
    echo "Run $run: no job was left without a runner; nothing to retry."
    exit 0
  fi
  if superseded; then
    echo "::notice::Run $run: a newer TestFlight run exists; not retrying."
    exit 0
  fi
  wait="${waits[$((try - 1))]:-30}"
  echo "::notice::Run $run: a job never got a runner; retry $try of $retries in $wait minutes."
  sleep $((wait * 60))
  if superseded; then
    echo "::notice::Run $run: a newer TestFlight run started while waiting; not retrying."
    exit 0
  fi
  gh run rerun "$run" --failed
  # the run takes a moment to leave "completed"
  sleep "$poll"
  until [ "$(gh api "repos/$GH_REPO/actions/runs/$run" -q .status)" = completed ]; do sleep "$poll"; done
done

if never_got_a_runner; then
  echo "::error::Run $run still has a job with no runner after $retries retries."
  exit 1
fi
echo "Run $run: every job got a runner."
