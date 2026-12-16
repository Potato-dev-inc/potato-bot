---
name: Ship a change
version: 1
starts: you ask
sites: staging.example.com
limits: 10 runs a day; 60 nodes a run; 40 AI calls a run; 20 computer minutes a run
rules: skipped check is never a pass; post once
---

## How big is it
kind: decide
who: Main agent, small model
→ Small: Edit it directly
→ Risky: Plan the change
→ Normal: Build it
→ none of these: Ask you what now

## Edit it directly
kind: job
who: Main agent
→ done: Tests and checks pass

## Plan the change
kind: job
who: Subagent, Planner, Opus
→ Plan ready: You approve the list
→ Too big: Ask you what now

Write a short list of steps. Say which files change.

## You approve the list
kind: ask
→ Approved: Build it
→ Not yet: Ask you what now

## Build it
kind: job
who: Subagent, Builder, Sonnet
→ Built: Tests and checks pass

## Tests and checks pass
kind: check
who: Main agent
→ Pass: Review the change
→ Fail: Build it (at most 2, then → Ask you what now)

## Review the change
kind: job
who: Subagent, Reviewer, Opus
→ OK: Pass or no pass
→ Sends back: Build it (at most 2, then → Ask you what now)

## Pass or no pass
kind: decide
who: Subagent, Judge, Fable
→ Pass: Test in the real app
→ No pass: Build it (at most 2, then → Ask you what now)
→ none of these: Ask you what now

## Test in the real app
kind: job
who: QA, Haiku
→ Works: You watch the video
→ Bug: Start a new change

## Start a new change
kind: call
calls: start-a-new-change
→ done: Done

## You watch the video
kind: ask
→ OK: You say merge
→ Not good: Done

## You say merge
kind: ask
→ Merged: Tidy the branch
→ Not yet: Done

## Ask you what now
kind: ask
→ Stop: Done
→ Carry on: You watch the video

## Tidy the branch
kind: job
who: Main agent
→ done: Wait for staging

## Wait for staging
kind: wait
until: staging runs the new version, at most 30 minutes
→ happened: Open the staging page
→ timed out: Done

## Open the staging page
kind: computer
who: Main agent
→ done: Does it look right
→ could not: Done

## Does it look right
kind: decide
who: Main agent, small model
→ Yes: Write the release note
→ No: Done
→ none of these: Done

## Write the release note
kind: job
who: Main agent
→ done: Post once in Discord

## Post once in Discord
kind: send
→ sent: Done
→ not now: Done

## Done
kind: done
