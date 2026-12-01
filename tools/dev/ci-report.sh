#!/usr/bin/env bash
# Publish a CI failure where it can be read from anywhere.
#
# Why this exists: the step log of a GitHub Actions job is served from a blob
# host, and `gh run view --log` / `gh api .../logs` return EOF from environments
# that cannot reach it. The same text posted as a PR comment (or a commit
# status) comes back through the ordinary REST API, which is reachable.
#
# Usage: tools/dev/ci-report.sh <title> <log-file> [max-bytes]
#
# Never fails the step it reports for: every action is best-effort, and the
# script exits 0 even when there is nothing to publish.
set -uo pipefail

title="${1:-CI failure}"
log="${2:-/dev/null}"
limit="${3:-40000}"

# The first line that actually looks like an error, for the status description.
headline="$(grep -m1 -E '^(error|Error|ERROR|failed|make: \*\*\*)' "$log" 2>/dev/null || true)"
[ -n "$headline" ] || headline="$(head -n 1 "$log" 2>/dev/null || true)"
[ -n "$headline" ] || headline="$title"
headline="$(printf '%s' "$headline" | head -c 130)"

echo "::error::${title}: ${headline}"

if [ -z "${GITHUB_TOKEN:-}" ]; then
    echo "[ci-report] no GITHUB_TOKEN: nothing to publish"
    exit 0
fi

body="$(mktemp)"
{
    printf '### CI failure: %s\n\n' "$title"
    printf 'Commit `%s`, workflow `%s`, job `%s`.\n\n' \
        "${GITHUB_SHA:-unknown}" "${GITHUB_WORKFLOW:-unknown}" "${GITHUB_JOB:-unknown}"
    printf '```\n'
    head -c "$limit" "$log" 2>/dev/null
    printf '\n```\n'
} > "$body"

api() { curl -sS -o /dev/null -w '%{http_code}' "$@"; }

# A commit status is the most reliable channel: it needs only statuses:write and
# shows up on the PR's checks list.
status=$(api -X POST \
    -H "Authorization: Bearer ${GITHUB_TOKEN}" \
    -H "Accept: application/vnd.github+json" \
    "https://api.github.com/repos/${GITHUB_REPOSITORY}/statuses/${GITHUB_SHA}" \
    -d "$(python3 -c 'import json,sys
print(json.dumps({"state": "failure", "context": sys.argv[1],
                  "description": sys.argv[2]}))' "ci-log/${GITHUB_JOB:-job}" "$headline")")
echo "[ci-report] status: HTTP $status"

# The comment carries the text. Only on pull_request events, where the number is
# known.
if [ -n "${PR_NUMBER:-}" ]; then
    comment=$(python3 - "$body" <<'PYCOMMENT'
import json, os, sys, urllib.request

body = open(sys.argv[1], encoding="utf-8", errors="replace").read()
url = (
    f"https://api.github.com/repos/{os.environ['GITHUB_REPOSITORY']}"
    f"/issues/{os.environ['PR_NUMBER']}/comments"
)
request = urllib.request.Request(
    url,
    data=json.dumps({"body": body}).encode(),
    method="POST",
    headers={
        "Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}",
        "Accept": "application/vnd.github+json",
        "Content-Type": "application/json",
    },
)
try:
    with urllib.request.urlopen(request, timeout=20) as response:
        print(response.status)
except Exception as error:  # diagnostics must never fail the job
    print(f"error {error}")
PYCOMMENT
)
    echo "[ci-report] comment: $comment"
fi

rm -f "$body"
exit 0
