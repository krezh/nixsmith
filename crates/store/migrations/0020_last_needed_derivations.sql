ALTER TABLE derivations ADD COLUMN last_needed_at timestamptz NOT NULL DEFAULT now();
COMMENT ON COLUMN derivations.last_needed_at IS 'When an evaluation last uploaded it or was told that it is known. At most an hour too old';
