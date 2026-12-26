ALTER TABLE builds
    ADD COLUMN planned_at timestamptz,
    ADD COLUMN retried_at timestamptz;
COMMENT ON COLUMN builds.planned_at IS 'When its derivations were divided into steps. Empty while that has to be done';
COMMENT ON COLUMN builds.retried_at IS 'Pods that were lost before this do not count any more';

-- What a step needs from other steps.
CREATE TABLE step_inputs (
    step_id bigint NOT NULL REFERENCES steps ON DELETE CASCADE,
    input_id bigint NOT NULL,
    from_step_id bigint NOT NULL,
    PRIMARY KEY (step_id, input_id),
    FOREIGN KEY (from_step_id, input_id) REFERENCES step_derivations (step_id, derivation_id) ON DELETE CASCADE,
    CHECK (step_id <> from_step_id)
);
CREATE INDEX ON step_inputs (from_step_id, input_id);
