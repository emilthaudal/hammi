-- Households that are friends, and the visits between their pets. Everything here is new or has a default, so a server from
-- before this migration keeps working next to it.
ALTER TABLE households
    -- The secret in the link that makes whoever opens it a friend.
    ADD COLUMN friend_key TEXT NOT NULL UNIQUE DEFAULT replace(gen_random_uuid()::text, '-', ''),
    -- The household that shared the start link this one came from, until someone has said whether to ask to be friends.
    ADD COLUMN friend_offer BIGINT REFERENCES households;

-- One row for a pair, whoever asked first.
CREATE TABLE friendships (
    low BIGINT NOT NULL REFERENCES households,
    high BIGINT NOT NULL REFERENCES households,
    -- What the two know this friendship by. Household ids stay on the server.
    id TEXT NOT NULL UNIQUE DEFAULT gen_random_uuid()::text,
    -- The one of the two that has not said yes yet. Null when they are friends.
    waiting_for BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (low, high),
    CHECK (low < high)
);
CREATE INDEX friendships_by_high ON friendships (high);

-- The latest visit a household had from a friend's pet. Not in the pet's JSON like visits from the Meadow: a server from
-- before friends would look for the visitor in the Meadow, and drop what it doesn't know when it saves the pet.
CREATE TABLE friend_visits (
    household_id BIGINT PRIMARY KEY REFERENCES households,
    pet_id BIGINT NOT NULL,
    -- How it looked when it came, and what it and its household were called.
    guest JSONB NOT NULL,
    until TIMESTAMPTZ NOT NULL,
    opened BOOLEAN NOT NULL,
    hugged BOOLEAN NOT NULL
);

-- What a pet brings home from a visit, until its own household's next tick picks it up. Whoever writes here holds the lock on
-- the pet it visited. `pet_id` has no foreign key, because checking one would wait for the lock on this pet too, and two pets
-- visiting each other would then wait forever.
CREATE TABLE outings (
    household_id BIGINT NOT NULL REFERENCES households,
    pet_id BIGINT NOT NULL,
    -- The household it visited.
    friend_id BIGINT NOT NULL,
    -- When to pick it up.
    at TIMESTAMPTZ NOT NULL,
    text TEXT NOT NULL,
    hugged BOOLEAN NOT NULL
);
CREATE INDEX outings_by_household ON outings (household_id, at);
