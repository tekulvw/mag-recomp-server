-- Update failures contain bounded installer metadata only, without log attachments.
-- Preserve all existing trigger values while allowing the reviewed updater report.
ALTER TABLE reports DROP CONSTRAINT reports_trigger_check;
ALTER TABLE reports ADD CONSTRAINT reports_trigger_check
    CHECK (trigger IN ('crash', 'launch_error', 'halt', 'slow_frames', 'audio', 'network', 'manual', 'update_failed'));
