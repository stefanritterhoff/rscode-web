# This branch is the spike, not the plan

The feasibility page lives here: the one that answered whether rscode's UI stack runs on
`wasm32-unknown-unknown`, with the tools that built and probed it - `web/tools/build.sh`, `serve.mjs`,
`png.mjs`, the 25 Playwright probes and `frozen.mjs` with its baseline. It is kept because the question
it answered is worth being able to rebuild, and it is no longer published anywhere.

**The plan is not on this branch.** It is
[`web/plan.md` on the `web` branch](https://github.com/stefanritterhoff/rscode-web/blob/web/web/plan.md):
the goal, the invariant, the stages, the queue (N5-N10) and the order to take it in. `web/status.md`,
`web/decisions.md` and `web/env.md` are beside it there.

The copies of those files here are the ones they superseded, kept only because this branch was cut
before they were merged into one plan. Read them as history, not as the plan.
