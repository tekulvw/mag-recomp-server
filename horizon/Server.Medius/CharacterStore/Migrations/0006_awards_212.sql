-- The reward receipt, final match state and award balances commit together.
ALTER TABLE mag.characters ADD COLUMN awards_212 jsonb
    CHECK (awards_212 IS NULL OR jsonb_typeof(awards_212) = 'object');
