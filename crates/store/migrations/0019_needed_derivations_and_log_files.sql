ALTER TABLE builds ADD COLUMN evaluated_at timestamptz;
COMMENT ON COLUMN builds.evaluated_at IS 'When its flake was evaluated and everything for building was uploaded. Empty while that has to be done';
UPDATE builds SET evaluated_at = coalesce(planned_at, created_at)
WHERE planned_at IS NOT NULL OR state IN ('building', 'succeeded');

CREATE TABLE build_derivations (
    build_id bigint NOT NULL REFERENCES builds ON DELETE CASCADE,
    derivation_id bigint NOT NULL REFERENCES derivations ON DELETE CASCADE,
    PRIMARY KEY (build_id, derivation_id)
);
CREATE INDEX ON build_derivations (derivation_id);
COMMENT ON TABLE build_derivations IS 'What was built for each build. Its steps can also have derivations that only other builds need, which may be secret';
INSERT INTO build_derivations (build_id, derivation_id)
WITH RECURSIVE needed (build_id, id) AS (
    SELECT build_id, derivation_id FROM outputs WHERE derivation_id IS NOT NULL
    UNION
    SELECT build_id, input_id FROM derivation_inputs JOIN needed ON derivation_id = id
)
SELECT DISTINCT build_id, derivation_id
FROM build_steps
JOIN step_derivations USING (step_id)
JOIN needed USING (build_id)
WHERE needed.id = derivation_id;

CREATE TABLE log_uploads (
    object_key text PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ON log_uploads (created_at);
COMMENT ON TABLE log_uploads IS 'Files in S3 that are being written, or that no log uses because something went wrong';
