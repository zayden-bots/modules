SELECT
    user_id,
    quantity
FROM
    gambling_inventory
WHERE
    (
        slot = $1
        AND (
            ($2 IS TRUE)
            OR user_id = ANY ($3)
        )
    )
    AND item_id = $4
ORDER BY
    quantity DESC
LIMIT
    $5
OFFSET
    $6