# Oracles for `on_delete`

Oracles ([`@tanstack/oracles`](https://www.npmjs.com/package/@tanstack/oracles))
for what deleting and removing records leaves in the database, given each
`#[belongs_to(.., foreign_key(on_delete = ..))]`. The laws are in
[`src/onDelete.oracle.test.ts`](src/onDelete.oracle.test.ts); their authority is
`docs/guide/src/relationships.md`.

The laws and the model are TypeScript; the code they judge is Toasty itself.
[`harness/`](harness/src/main.rs) is a Rust program with a fixed schema that
runs one history per request (one JSON line in, one out) on SQLite, where the
engine carries out `on_delete`, and on PostgreSQL, where the database's foreign
keys do. Each oracle runs every history on both.

## Running

```sh
pnpm install
pnpm harness   # cargo build of harness/
TOASTY_ORACLE_PG=postgresql://postgres@127.0.0.1:5432/postgres pnpm test
```

`TOASTY_ORACLE_PG` names a server where the harness may create and drop a
database of its own.

- `pnpm exec tsx scripts/measure.ts <delete|remove> <count> [seed]`: the share
  of generated histories that break each law, by the kind of break.
- `probes/run.sh <file>`: runs hand-written requests (`probes/*.jsonl`) through the harness.
- `pnpm exec tsx scripts/schemata-gaps.ts [--jobs 4]`: the gap check for the
  Rust code. `oracle-gaps` mutates only TypeScript, so this builds the harness
  with the `schemata` feature of `toasty`, which compiles every mutant of the
  engine's `on_delete` code into one build ([`schemata/`](schemata/src/lib.rs),
  [`schemata-macro/`](schemata-macro/src/lib.rs)), and runs the oracles once
  per mutant. The report goes to `harness/target/schemata-build/runs/`.

The `schemata` feature only adds `#[cfg_attr(feature = "schemata", ..)]` to the
engine's functions; without it, nothing in `crates/toasty` changes.

The latest results, with the class of bug the failing law shows and the gap list, are in [RESULTS.md](RESULTS.md).
