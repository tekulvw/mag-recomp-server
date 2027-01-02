-- Statistics never update a character or XP receipt. Pruning the XP
-- watermark also retires the sheet, leaving the totals and match_history.
CREATE TABLE mag.career_totals (
  character_id bigint PRIMARY KEY REFERENCES mag.characters ON DELETE CASCADE,
  updated_at timestamptz NOT NULL DEFAULT now(),
  totals jsonb NOT NULL CHECK (jsonb_typeof(totals) = 'object')
);
CREATE TABLE mag.career_sheets (
  character_id bigint NOT NULL,
  match_key text NOT NULL,
  sheet jsonb NOT NULL CHECK (jsonb_typeof(sheet) = 'object'),
  PRIMARY KEY (character_id, match_key),
  FOREIGN KEY (character_id, match_key) REFERENCES mag.match_progress ON DELETE CASCADE
);
