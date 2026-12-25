-- The retail game build a launcher says a report came from (`client.retail_target`,
-- docs/portal-reports.md). Optional: launchers older than the field send none, and their reports,
-- including every report stored before this migration, stay NULL ("unknown"). Nothing is
-- backfilled.
ALTER TABLE reports ADD COLUMN retail_target text
    CHECK (retail_target IN ('retail-v1.0', 'retail-v2.12'));
