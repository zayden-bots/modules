INSERT INTO
gambling (slot, user_id, gems)
VALUES
($1, $2, $3) ON CONFLICT (slot, user_id)
DO
UPDATE
    SET
        gems = gambling.gems + $3
