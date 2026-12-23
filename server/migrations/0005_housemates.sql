-- A grown-up pet that shares the home with the current one. It is a pet in the Meadow in every other way, so a server from
-- before this migration simply shows it there, and nothing is lost when the two run side by side.
ALTER TABLE pets
    -- Since when it lives at home. Null for everyone else.
    ADD COLUMN housemate_since TIMESTAMPTZ CHECK (housemate_since IS NULL OR moved_to_meadow_at IS NOT NULL),
    -- The last local day on which a hug with a housemate made this pet happier.
    ADD COLUMN hugged_on DATE;
CREATE UNIQUE INDEX one_housemate_per_household ON pets (household_id) WHERE housemate_since IS NOT NULL;
