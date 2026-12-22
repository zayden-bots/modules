DELETE FROM gambling_inventory
WHERE
    slot = $1
    AND item_id = $2
    AND user_id = ANY($3)
