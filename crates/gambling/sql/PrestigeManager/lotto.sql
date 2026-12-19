INSERT INTO gambling_inventory(slot, user_id, item_id, quantity)
    VALUES ($1, $2, $3, $4)
ON CONFLICT (slot, user_id, item_id)
    DO UPDATE SET
        quantity = gambling_inventory.quantity + $4
