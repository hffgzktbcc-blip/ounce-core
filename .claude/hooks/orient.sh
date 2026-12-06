#!/usr/bin/env bash
# SessionStart hook: orient a fresh session on the live state, so it never starts from memory or a stale summary.
# Prints to stdout (added to the session context). Never fails: every step is best effort and time-limited.
cd "$(git rev-parse --show-toplevel 2>/dev/null || echo .)" || exit 0
echo "== ounce-core session orientation ($(date -u '+%Y-%m-%d %H:%M UTC'))"
timeout 20 git fetch -q origin 2>/dev/null || echo "(git fetch origin failed: state below may be stale)"
echo "-- origin/main, newest first:"
git log --format='%h %s' -6 origin/main 2>/dev/null
echo "-- open pull requests:"
timeout 20 gh api 'repos/hffgzktbcc-blip/ounce-core/pulls?state=open&per_page=30' \
  --jq '.[] | "#\(.number) \(.head.ref) -> \(.base.ref)  \(.title)"' 2>/dev/null || echo "(gh api unavailable)"
echo "-- STATUS.md (Next up, In flight, owner decisions):"
sed -n '/^## Next up/,/^## Open issues/p' STATUS.md 2>/dev/null | cut -c1-400
echo "-- Rules that bit before: verify against the repo before stating anything; no attribution trailers; code PRs wait for the owner's v1.0.0 tag unless told 'merge now' (CLAUDE.md); keep owner messages short; hard reading goes to the planner agent (AGENTS.md Team)."
exit 0
