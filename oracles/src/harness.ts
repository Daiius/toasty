// The bridge to the Rust harness (`oracles/harness`): one process per oracle
// file, one JSON line per request, answered in order.
//
// The harness runs Toasty itself; this module only carries requests. Build
// the harness first (`pnpm harness`). PostgreSQL histories need
// `TOASTY_ORACLE_PG`, a URL of a server where the harness may create and drop
// a database of its own (for example
// `postgresql://postgres@127.0.0.1:5432/postgres`).

import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { existsSync } from 'node:fs'
import { createInterface } from 'node:readline'
import path from 'node:path'

export type Backend = 'sqlite' | 'postgresql'

/** `[type, id, parent id or null]`, parents before children. */
export type RowSpec = readonly [string, number, number | null]

export type HarnessAction =
  | { readonly op: 'delete'; readonly type: string; readonly id: number }
  | { readonly op: 'deleteAll'; readonly type: string }
  | { readonly op: 'remove'; readonly type: string; readonly id: number }

/** Every row of every table, by model name. */
export type Rows = Record<string, ReadonlyArray<ReadonlyArray<number | null>>>

export interface Step {
  /** `ok`, `fk`, `skip`, or `error: <message>`. */
  readonly result: string
  /** The rows after the action, or why they could not be read. */
  readonly rows: Rows | string
}

export interface Answer {
  /** `ok`, or why a row of the starting state could not be created. */
  readonly setup: string
  readonly steps?: ReadonlyArray<Step>
  /** A schemata build only: a request passed its work budget. */
  readonly budget?: true
}

const BINARY = process.env.TOASTY_ORACLE_HARNESS ?? path.resolve(
  import.meta.dirname,
  '../harness/target/debug/toasty-oracle-harness',
)

/** Bounds one request, so a harness that stops answering fails the history. */
const REQUEST_MS = 60_000

let child: ChildProcessWithoutNullStreams | undefined
let waiting: Array<(line: string) => void> = []

function harness(): ChildProcessWithoutNullStreams {
  if (child) return child
  if (!existsSync(BINARY)) throw new Error(`build the harness first: ${BINARY} is missing (pnpm harness)`)
  const started = spawn(BINARY, [], { env: process.env, stdio: ['pipe', 'pipe', 'pipe'] })
  createInterface({ input: started.stdout }).on('line', (line) => waiting.shift()?.(line))
  // An engine panic prints to stderr and the harness answers the request with
  // an error; keep stderr out of the test output.
  started.stderr.resume()
  started.on('exit', (code) => {
    const pending = waiting
    waiting = []
    for (const answer of pending) answer(JSON.stringify({ setup: `harness exited with ${code}` }))
    child = undefined
  })
  child = started
  return started
}

export function run(
  backend: Backend,
  rows: ReadonlyArray<RowSpec>,
  actions: ReadonlyArray<HarnessAction>,
): Promise<Answer> {
  const proc = harness()
  return new Promise<Answer>((resolve) => {
    const timer = setTimeout(() => {
      resolve({ setup: `no answer within ${REQUEST_MS} ms` })
      proc.kill('SIGKILL')
    }, REQUEST_MS)
    waiting.push((line) => {
      clearTimeout(timer)
      resolve(JSON.parse(line) as Answer)
    })
    proc.stdin.write(`${JSON.stringify({ backend, rows, actions })}\n`)
  })
}

/** Ends the harness; it drops its PostgreSQL database on the way out. */
export function close(): Promise<void> {
  const proc = child
  if (!proc) return Promise.resolve()
  return new Promise((resolve) => {
    proc.on('exit', () => resolve())
    proc.stdin.end()
  })
}
