CREATE TABLE households (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name TEXT NOT NULL,
    code TEXT NOT NULL UNIQUE,
    tz TEXT NOT NULL,
    special_days JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE members (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    household_id BIGINT NOT NULL REFERENCES households,
    name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (household_id, name)
);

CREATE TABLE sessions (
    token_hash BYTEA PRIMARY KEY, -- sha256 of the bearer token
    member_id BIGINT NOT NULL REFERENCES members,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE pets (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    household_id BIGINT NOT NULL REFERENCES households,
    pet JSONB NOT NULL,
    notify JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    moved_to_meadow_at TIMESTAMPTZ
);
CREATE UNIQUE INDEX one_active_pet_per_household ON pets (household_id) WHERE moved_to_meadow_at IS NULL;

CREATE TABLE events (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    household_id BIGINT NOT NULL REFERENCES households,
    pet_id BIGINT NOT NULL REFERENCES pets,
    at TIMESTAMPTZ NOT NULL,
    who TEXT NOT NULL,
    text TEXT NOT NULL
);
CREATE INDEX events_by_pet ON events (pet_id, id);

CREATE TABLE gifts (
    member_id BIGINT NOT NULL REFERENCES members,
    day DATE NOT NULL,
    item TEXT NOT NULL,
    PRIMARY KEY (member_id, day)
);

CREATE TABLE treasures (
    household_id BIGINT NOT NULL REFERENCES households,
    item TEXT NOT NULL,
    count INTEGER NOT NULL,
    first_found_by BIGINT NOT NULL REFERENCES members,
    first_found_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (household_id, item)
);

CREATE TABLE push_subs (
    endpoint TEXT PRIMARY KEY,
    household_id BIGINT NOT NULL REFERENCES households,
    member_id BIGINT REFERENCES members, -- null when imported from SQLite, which didn't record it
    p256dh TEXT NOT NULL,
    auth TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX push_subs_by_household ON push_subs (household_id);
