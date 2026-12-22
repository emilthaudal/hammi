# Hammi

A gift for Emil's wife: neglect only makes Hammi sad, never sick or dead, and there are no added chores. The live data is in Postgres (`DATABASE_URL`): code (passcode), time zone and special days are columns of `households`. `/data/hammi-v2.db` is the old SQLite database, kept as a backup: never write to it. Rules and API are in docs/DESIGN.md; the server tests need a Postgres, see README.md.
