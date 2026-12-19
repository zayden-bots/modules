SELECT
    user_id,
    gems
FROM
    gambling
WHERE
    slot = $1
    AND (
        ($2 IS TRUE)
        OR user_id = ANY ($3)
    )
ORDER BY
    gems DESC
LIMIT
    $4
    OFFSET
    $5

