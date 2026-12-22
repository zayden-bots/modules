INSERT INTO
    gambling_stats (slot, user_id, higher_or_lower_score)
VALUES
    ($1, $2, $3) ON CONFLICT (slot, user_id)
DO
UPDATE
SET
    higher_or_lower_score = GREATEST(
        gambling_stats.higher_or_lower_score,
        EXCLUDED.higher_or_lower_score
    );
