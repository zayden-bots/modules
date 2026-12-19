UPDATE
    gambling
SET
    coins = coins - $3
WHERE
    slot = $1
    AND user_id = $2
    AND coins >= $3;
