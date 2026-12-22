SELECT
    g.user_id
FROM
    gambling g
WHERE
    g.slot = $1
    AND EXISTS (
        SELECT
            1
        FROM
            gambling_inventory i
        WHERE
            i.slot = g.slot
            AND i.user_id = g.user_id
            AND i.item_id = $2
    )
ORDER BY
    g.user_id
FOR UPDATE
    OF g
