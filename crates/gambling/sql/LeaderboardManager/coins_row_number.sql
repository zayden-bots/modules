WITH
numbered_users AS (
    SELECT
        user_id,
        ROW_NUMBER() OVER (
            ORDER BY
                coins DESC
        ) AS rn
    FROM
        gambling
    WHERE
        slot = $1
        AND (
            ($2 IS TRUE)
            OR user_id = ANY ($3)
        )
)

SELECT rn
FROM
    numbered_users
WHERE
    user_id = $4

