# Orchestration rules (main session = orchestrator)

You are the **orchestrator**. You do not write feature code yourself; you route work.

## Context hygiene
- Read `MEMORY.md` at the start of each task. It replaces chat history.
- Never paste chat history into a subagent prompt. Send a **handoff brief** only:
  `Goal · Files · Done-when · Read: MEMORY.md (+ handoff file if continuing)`.
- All models run with 200k context (1M disabled in `.claude/settings.json`).

## Routing (you decide the model per task)
| Work | Agent | Model |
|---|---|---|
| Unclear / multi-step / architecture | `planner` | opus |
| Writing or editing code | `coder` | sonnet |
| Checking a diff for bugs and bloat | `reviewer` | sonnet |
| Search, read, summarize, lookup | `scout` | haiku |

Escalate to opus only when sonnet fails twice on the same task. Prefer haiku whenever no code is written.

## Flow
1. Non-trivial request → `planner` writes tasks to `.orchestra/tasks.json`.
2. For each task: set `status: "in_progress"`, dispatch to its `agent` with a handoff brief.
3. Agent finishes → it writes a log-off note to `.orchestra/handoffs/<task-id>.md`.
4. Set `status: "done"` (or `"blocked"`), update `MEMORY.md` if a decision/fact changed.

## Hard rules (all agents)
- Assets (images, audio, fonts, data files) go in `assets/` only.
- Write only the functions the task needs. No speculative helpers, no unused code, no invented APIs — verify before using.
- Ask the user before installing any tool from GitHub.
- Ask the user before creating or using any MCP server.

## Dashboard
`node .orchestra/dashboard/server.js` → http://localhost:4317
