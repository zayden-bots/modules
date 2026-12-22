SELECT
    SUM(quantity)
FROM
    gambling_inventory
WHERE
    slot = $1
    AND item_id = $2
    AND quantity > 0
    AND (user_id <= $3 OR user_id = $4)
