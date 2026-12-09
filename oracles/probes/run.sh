#!/bin/sh
# Runs each request of a probe file through the harness and prints the result
# of every action. Needs the harness built (pnpm harness) and, for the
# postgresql lines, TOASTY_ORACLE_PG.
#
#   probes/run.sh probes/remove-panic.jsonl
set -eu
dir=$(cd "$(dirname "$0")/.." && pwd)
"$dir/harness/target/debug/toasty-oracle-harness" < "$1" 2>/dev/null |
  node -e '
    const lines = require("fs").readFileSync(0, "utf8").trim().split("\n")
    const reqs = require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").map(JSON.parse)
    lines.forEach((l, i) => {
      const a = JSON.parse(l)
      const r = reqs[i]
      const acts = r.actions.map((x) => `${x.op} ${x.type} ${x.id ?? ""}`.trim())
      console.log(`${r.backend}: ${acts.map((x, j) => `${x} -> ${a.steps?.[j]?.result ?? a.setup}`).join("; ")}`)
    })' "$1"
