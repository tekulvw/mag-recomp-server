-- A launcher now and then reports an ordinary session that met no trigger, as a baseline for
-- the others (docs/portal-reports.md, `sample`). Preserve all existing trigger values while
-- allowing it.
ALTER TABLE reports DROP CONSTRAINT reports_trigger_check;
ALTER TABLE reports ADD CONSTRAINT reports_trigger_check
    CHECK (trigger IN ('crash', 'launch_error', 'halt', 'slow_frames', 'audio', 'network', 'manual', 'update_failed', 'sample'));
