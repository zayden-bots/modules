SELECT
    g.user_id,
    g.coins,
    i.quantity AS quantity
FROM
    gambling_inventory i
    JOIN gambling g ON g.slot = i.slot
        AND g.user_id = i.user_id
WHERE
    i.slot = $1
    AND i.item_id = $2
    AND i.quantity > 0
    AND (i.user_id <= $3 OR i.user_id = $4)
ORDER BY
    i.user_id
FOR UPDATE
    OF i
