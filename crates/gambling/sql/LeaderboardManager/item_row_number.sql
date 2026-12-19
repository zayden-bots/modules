WITH
    RankedUsers AS (
        SELECT
            user_id,
            ROW_NUMBER() OVER (
                ORDER BY
                    quantity DESC
            ) as row_num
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
    )
SELECT
    row_num
FROM
    RankedUsers
WHERE
    user_id = $5;