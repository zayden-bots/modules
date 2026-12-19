SELECT
    user_id,
    coal,
    iron,
    gold,
    redstone,
    lapis,
    diamonds,
    emeralds,
    tech,
    utility,
    production
FROM
    gambling_mine
WHERE
    slot = $1
    AND user_id = $2
