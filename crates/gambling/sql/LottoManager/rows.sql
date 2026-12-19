SELECT
    g.user_id,
    g.coins,
    i.quantity AS quantity
FROM
    gambling g
    LEFT JOIN gambling_inventory i ON g.slot = i.slot
        AND g.user_id = i.user_id
        AND i.item_id = $2
WHERE
    g.slot = $1
    AND i.quantity > 0
