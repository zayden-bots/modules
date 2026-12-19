SELECT
    g.user_id,
    g.coins,
    g.gems,
    g.daily AS "daily: jiff_sqlx::Date",
    gm.prestige,
    l.level
FROM
    gambling g
JOIN gambling_mine gm
    ON g.slot = gm.slot
        AND g.user_id = gm.user_id
JOIN global_levels l
    ON g.slot = l.slot
        AND g.user_id = l.user_id
WHERE
    g.slot = $1
    AND g.user_id = $2
