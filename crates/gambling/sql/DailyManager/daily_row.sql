SELECT
    g.daily AS "daily: jiff_sqlx::Date",
    COALESCE(gm.prestige, 0) AS "prestige!"
FROM
    gambling g
LEFT JOIN gambling_mine gm
    ON g.slot = gm.slot
        AND g.user_id = gm.user_id
WHERE
    g.slot = $1
    AND g.user_id = $2
