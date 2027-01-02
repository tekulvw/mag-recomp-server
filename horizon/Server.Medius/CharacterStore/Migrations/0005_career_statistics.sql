-- Additive. Older builds name the columns they write and leave this column intact.
ALTER TABLE mag.characters ADD COLUMN career_matches jsonb
    CHECK (career_matches IS NULL OR jsonb_typeof(career_matches) = 'object');
