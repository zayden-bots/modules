SELECT
    user_id,
    higher_or_lower_score
FROM
    gambling_stats
WHERE
    slot = $1
    AND (
        ($2 IS TRUE)
        OR user_id = ANY ($3)
    )
ORDER BY
    higher_or_lower_score DESC
LIMIT
    $4
OFFSET
    $5