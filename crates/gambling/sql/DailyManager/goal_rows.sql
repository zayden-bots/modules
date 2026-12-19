SELECT
    user_id,
    goal_id,
    day AS "day: jiff_sqlx::Date",
    progress,
    target
FROM
    gambling_goals
WHERE
    slot = $1
    AND user_id = $2
