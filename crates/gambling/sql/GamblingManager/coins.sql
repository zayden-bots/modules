SELECT coins
FROM
    gambling
WHERE
    slot = $1
    AND user_id = $2
