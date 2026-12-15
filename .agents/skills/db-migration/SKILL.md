---
name: db-migration
description: Use when a Tachyon change needs a new table, column or index in Postgres. Covers numbering, the migrations.lock checksum, and what never to do with a shipped migration.
---

# Add a database migration

Migrations live in `crates/catalog/migrations/` as `NNNN_what_it_does.sql` and run in order at
server start. `crates/catalog/migrations.lock` pins each one by SHA-384, so a shipped migration
can't change underneath a running server.

1. Pick the next free number: `ls crates/catalog/migrations | tail -3`. Numbers go up in tens
   (`1520`, `1530`, ...). If another open branch already took a number, take the next one.
2. Write the SQL. Start with a comment saying why the table or column exists. Prefer `BIGINT`
   ids, `TIMESTAMPTZ`, `ON DELETE CASCADE` for rows that belong to another, and `CHECK`
   constraints for enum-like text.
3. Pin it:

   ```bash
   echo "NNNN $(sha384sum crates/catalog/migrations/NNNN_name.sql | cut -d' ' -f1)" >> crates/catalog/migrations.lock
   ```

4. Run the integration tests against a local Postgres; they migrate a fresh database each time:

   ```bash
   TACHYON_TEST_DATABASE_URL=postgres://postgres@localhost:5432/postgres cargo test -p tachyon-api --test people
   ```

Never:

- edit, renumber or delete a migration that has been merged to `main` (write a new one);
- reuse a number another branch already used (the lock will refuse to start);
- put data that only one server has (ids, names) into a migration.
