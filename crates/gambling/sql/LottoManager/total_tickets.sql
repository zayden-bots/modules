SELECT
    SUM(quantity)
FROM
    gambling_inventory
WHERE
    slot = $1
    AND item_id = $2