-- Treasures that stand in a household's Meadow. The key to `treasures` means only what the household owns can be placed,
-- and each treasure once.
CREATE TABLE decorations (
    household_id BIGINT NOT NULL,
    item TEXT NOT NULL,
    -- Thousandths of the way from left to right, and from the horizon to the front.
    x SMALLINT NOT NULL CHECK (x BETWEEN 0 AND 1000),
    y SMALLINT NOT NULL CHECK (y BETWEEN 0 AND 1000),
    PRIMARY KEY (household_id, item),
    FOREIGN KEY (household_id, item) REFERENCES treasures
);
