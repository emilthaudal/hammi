-- The secret in a household's link that lets someone start a household of their own. It has a default (122 random bits,
-- from Postgres's cryptographic generator), so a server from before this migration can still add households.
ALTER TABLE households
    ADD COLUMN start_key TEXT NOT NULL UNIQUE DEFAULT replace(gen_random_uuid()::text, '-', ''),
    -- The key this household was started with, for the daily limits. Null when it wasn't started with a link.
    ADD COLUMN started_with TEXT;
