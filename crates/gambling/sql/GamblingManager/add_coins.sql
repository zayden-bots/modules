INSERT INTO
gambling (slot, user_id, coins)
VALUES
($1, $2, $3) ON CONFLICT (slot, user_id)
DO
UPDATE
    SET
        coins = gambling.coins + $3
