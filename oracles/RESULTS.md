# Results (2026-12-10)

Commit under test: the parent of the commit that adds this file. PostgreSQL 18,
SQLite in memory.

## The oracles

| Law | Result | Generated histories that break it (seed 20261211) |
|---|---|---|
| delete follows the declarations | passes on SQLite and PostgreSQL | 0 / 1000 |
| both executors agree | passes | 0 / 1000 |
| remove follows the key nullability | **fails** | 80 / 1000 (8.0%): SQLite 8.0%, PostgreSQL 5.2% |

Rerun: `pnpm test` (the oracles), `pnpm exec tsx scripts/measure.ts <delete|remove> 1000 20261211` (the shares).

### The class of bug behind the failing law

Rule broken: a remove of a child whose key is required deletes the child
(docs/guide/src/relationships.md, "Data consistency on unlink"). Instead, the
engine panics at `crates/toasty/src/engine/lower/lift_in_subquery.rs:833`
(`Expected ResolvedRef::Field, found Model(..)`) whenever it must carry out the
`on_delete` of the removed child's own children. The connection worker dies
with it, so the call returns `connection lost`, and an in-memory SQLite
database is lost.

- SQLite: whenever the child's model has a `has_many` (Kc, Gc); a child with
  none (Kd, Kr, Kq) is removed correctly.
- PostgreSQL: whenever the engine still acts for one of those children, for
  example a `set_default` child (Kc has Gd); Gc, whose children the database
  handles, is removed correctly.
- `upstream/main` panics at the same place for the same shape (a required
  child with a `has_many`), so the fork's `on_delete` did not bring it in.

Probe: `probes/run.sh probes/remove-panic.jsonl` prints

```text
sqlite: remove Kc 1 -> error: connection lost
sqlite: remove Kd 1 -> ok
postgresql: remove Kc 1 -> error: connection lost
postgresql: remove Kd 1 -> ok
```

All 80 breaking histories of the measurement are this class; no other break
was seen.

### Edges outside the laws

Each is a limit of the oracles, since the docs do not say what happens; the
backends differ.

- The default parent of `set_default` is missing: SQLite succeeds and the key
  points at nothing; PostgreSQL fails with a foreign key violation (or, when
  the deleted row is the default parent itself, with a NOT NULL violation,
  whose kind is not a foreign key violation).
- A child is created under a missing parent: SQLite accepts it, PostgreSQL
  refuses it.
- A remove names a child of another parent: on PostgreSQL a required child of
  the other parent is deleted, and an optional one fails with `condition failed`.

## Gap check of the engine's on_delete code (mutant schemata)

`pnpm exec tsx scripts/schemata-gaps.ts --jobs 4`: 66 mutants in 8 functions;
27 killed, 25 gaps, 4 not infected, 10 not reached. Only the two passing laws
judge. Classes of what is not killed:

- **A executor** (who carries out the action): a mutant that moves an action
  from the database to the engine leaves the same rows, so a law about rows
  cannot see it. The docs promise more ("Toasty sends only the parent's
  `DELETE`"); judging it needs a law about the statements sent.
- **B has_one owner**: a required `has_one` whose owner is deleted with the
  child is not in the schema; the docs describe it as an exception the engine
  carries out on PostgreSQL too.
- **C cycle**: no relation leads back to its own model. On SQLite the engine
  refuses such a cascade (documented), which the "both executors agree" law
  does not allow for.
- **D guards**: branches for fields that `Referential` never collects (a field
  that is not a `belongs_to`, a newtype key); `as_root()` is always `Some` for
  the collected fields, so its `None` arm may be unreachable.

| function | operator | original | replacement | outcome | class |
|---|---|---|---|---|---|
| Check::constraint | statement | `columns.push(single_column(source.fields.get(fk_field.source.index) ?)` | `` | gap | A executor |
| Check::constraint | comparison | `fk.references_table == target.table` | `fk.references_table != target.table` | gap | A executor |
| Check::constraint | comparison | `fk.columns == columns` | `fk.columns != columns` | gap | A executor |
| Check::constraint | logical | `fk.references_table == target.table && fk.columns == columns` | `fk.references_table == target.table \|\| f` | not infected | A executor |
| Check::database_performs | literal | `true` | `false` | not reached | A executor |
| Check::database_performs | condition | `visiting.contains(& field)` | `true` | killed |  |
| Check::database_performs | condition | `visiting.contains(& field)` | `false` | not infected | C cycle |
| Check::database_performs | literal | `false` | `true` | not reached | D guards |
| Check::database_performs | literal | `false` | `true` | not reached | D guards |
| Check::database_performs | option | `self.constraint(field).is_none()` | `self.constraint(field).is_some()` | killed |  |
| Check::database_performs | literal | `false` | `true` | killed |  |
| Check::database_performs | condition | `self.constraint(field).is_none()` | `true` | gap | A executor |
| Check::database_performs | condition | `self.constraint(field).is_none()` | `false` | killed |  |
| Check::database_performs | literal | `true` | `false` | gap | A executor |
| Check::database_performs | option | `child.version_field().is_none()` | `child.version_field().is_some()` | killed |  |
| Check::database_performs | option | `self.schema.app.model(field.id.model).as_root().is_some_and(\| child \| ` | `self.schema.app.model(field.id.model).as` | gap | A executor; D guards (`None` arm) |
| Check::database_performs | literal | `false` | `true` | killed |  |
| Check::database_performs | statement | `visiting.push(field.id)` | `` | gap | C cycle |
| Check::database_performs | statement | `visiting.pop()` | `` | gap | C cycle |
| Check::deleted_model | literal | `false` | `true` | not reached | B has_one owner |
| Check::deleted_model | quantifier | `self.incoming.get(& model.id).into_iter().flatten().all(\| & field \| se` | `self.incoming.get(& model.id).into_iter(` | killed |  |
| Check::deleted_model | comparison | `field.id != via.id` | `field.id == via.id` | gap | B has_one owner |
| Check::deleted_model | negation | `! pair.nullable` | `pair.nullable` | not reached | B has_one owner |
| Check::deleted_model | logical | `pair.ty.is_has_one() && ! pair.nullable` | `pair.ty.is_has_one() \|\| ! pair.nullable` | not reached | B has_one owner |
| Check::deleted_model | negation | `! (pair.ty.is_has_one() && ! pair.nullable)` | `(pair.ty.is_has_one() && ! pair.nullable` | not reached | B has_one owner |
| Check::deleted_model | option | `belongs_to.pair.is_none_or(\| pair \| { let pair = self.schema.app.field` | `belongs_to.pair.is_some_and(\| pair \| { l` | not reached | B has_one owner |
| Check::deleted_model | literal | `true` | `false` | gap | B has_one owner |
| Check::deleted_model | quantifier | `model.fields.iter().all(\| field \| match & field.ty { FieldTy :: Belong` | `model.fields.iter().any(\| field \| match ` | gap | B has_one owner |
| Check::deleted_model | logical | `below && owners` | `below \|\| owners` | killed |  |
| Exec::exec_assert_no_rows | negation | `! rows.is_list_empty()` | `rows.is_list_empty()` | killed |  |
| Exec::exec_assert_no_rows | condition | `! rows.is_list_empty()` | `true` | killed |  |
| Exec::exec_assert_no_rows | condition | `! rows.is_list_empty()` | `false` | killed |  |
| LowerStatement::plan_referential_action | condition | `self.state.engine.referential.is_database(field.id)` | `true` | killed |  |
| LowerStatement::plan_referential_action | condition | `self.state.engine.referential.is_database(field.id)` | `false` | gap | A executor |
| LowerStatement::plan_referential_action | comparison | `self.state.relations.last() == Some(& field.id)` | `self.state.relations.last() != Some(& fi` | killed |  |
| LowerStatement::plan_referential_action | condition | `self.state.relations.last() == Some(& field.id)` | `true` | killed |  |
| LowerStatement::plan_referential_action | condition | `self.state.relations.last() == Some(& field.id)` | `false` | not infected | B has_one owner |
| LowerStatement::plan_referential_action | statement | `self.state.errors.push(toasty_core :: Error :: unsupported_feature(for` | `` | not reached | C cycle |
| LowerStatement::plan_referential_action | condition | `self.state.referential_actions.contains(& field.id)` | `true` | killed |  |
| LowerStatement::plan_referential_action | condition | `self.state.referential_actions.contains(& field.id)` | `false` | not infected | C cycle |
| LowerStatement::plan_referential_action | statement | `self.state.relations.push(pair)` | `` | gap | B has_one owner |
| LowerStatement::plan_referential_action | statement | `self.new_dependency(scope.delete())` | `` | killed |  |
| LowerStatement::plan_referential_action | statement | `update.assignments.set(field.id, stmt :: Value :: Null)` | `` | killed |  |
| LowerStatement::plan_referential_action | statement | `self.new_dependency(update)` | `` | killed |  |
| LowerStatement::plan_referential_action | statement | `update.assignments.set(fk_field.source, value.clone())` | `` | killed |  |
| LowerStatement::plan_referential_action | statement | `self.new_dependency(update)` | `` | killed |  |
| LowerStatement::plan_referential_action | option | `belongs_to.pair.is_some()` | `belongs_to.pair.is_none()` | gap | B has_one owner |
| LowerStatement::plan_referential_action | statement | `self.state.relations.pop()` | `` | gap | B has_one owner |
| LowerStatement::plan_referential_action | condition | `belongs_to.pair.is_some()` | `true` | gap | B has_one owner |
| LowerStatement::plan_referential_action | condition | `belongs_to.pair.is_some()` | `false` | gap | B has_one owner |
| LowerStatement::plan_referential_action | statement | `self.state.referential_actions.push(field.id)` | `` | gap | C cycle |
| LowerStatement::plan_referential_action | statement | `self.state.referential_actions.pop()` | `` | gap | C cycle |
| LowerStatement::plan_stmt_delete_relations | statement | `self.plan_referential_action(field, & mut stmt)` | `` | killed |  |
| LowerStatement::plan_stmt_delete_relations | literal | `true` | `false` | killed |  |
| LowerStatement::plan_stmt_delete_relations | statement | `self.plan_mut_relation_field(field, Mutation :: DisassociateAll { dele` | `` | gap | B has_one owner |
| LowerStatement::plan_stmt_delete_relations | condition | `field.ty.is_belongs_to()` | `true` | killed |  |
| LowerStatement::plan_stmt_delete_relations | condition | `field.ty.is_belongs_to()` | `false` | gap | B has_one owner |
| Referential::new | option | `belongs_to.foreign_key.constraint.is_some()` | `belongs_to.foreign_key.constraint.is_non` | killed |  |
| Referential::new | negation | `! belongs_to.foreign_key.fields.is_empty()` | `belongs_to.foreign_key.fields.is_empty()` | killed |  |
| Referential::new | statement | `referential.incoming.entry(belongs_to.target).or_default().push(field.` | `` | killed |  |
| Referential::new | statement | `database.insert(field)` | `` | gap | A executor |
| Referential::new | condition | `check.database_performs(field, & mut vec! [])` | `true` | killed |  |
| Referential::new | condition | `check.database_performs(field, & mut vec! [])` | `false` | gap | A executor |
| Referential::new | condition | `capability.foreign_keys` | `true` | gap | A executor |
| Referential::new | condition | `capability.foreign_keys` | `false` | gap | A executor |
| single_column | comparison | `s.fields.len() == 1` | `s.fields.len() != 1` | not reached | D guards |
