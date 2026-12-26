CREATE TABLE steps (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    scope_id bigint NOT NULL REFERENCES scopes ON DELETE CASCADE,
    repo_id bigint REFERENCES repos ON DELETE SET NULL,
    kind text NOT NULL CHECK (kind IN ('big', 'shared', 'output')),
    state text NOT NULL DEFAULT 'waiting' CHECK (
        state IN ('waiting', 'ready', 'running', 'finished', 'cancelled')
    ),
    created_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    UNIQUE (id, scope_id),
    CHECK ((finished_at IS NULL) = (state IN ('waiting', 'ready', 'running')))
);
COMMENT ON COLUMN steps.repo_id IS 'The repo whose pod limit this step counts towards';
CREATE INDEX ON steps (scope_id);
CREATE INDEX ON steps (repo_id);
CREATE INDEX ON steps (state) WHERE finished_at IS NULL;

CREATE TABLE step_derivations (
    step_id bigint NOT NULL,
    scope_id bigint NOT NULL,
    derivation_id bigint NOT NULL REFERENCES derivations,
    state text NOT NULL DEFAULT 'waiting' CHECK (
        state IN ('waiting', 'building', 'succeeded', 'failed', 'dependency_failed', 'cancelled')
    ),
    reason text,
    failed_dependency_id bigint REFERENCES derivations,
    started_at timestamptz,
    finished_at timestamptz,
    PRIMARY KEY (step_id, derivation_id),
    FOREIGN KEY (step_id, scope_id) REFERENCES steps (id, scope_id) ON DELETE CASCADE,
    CHECK ((state = 'dependency_failed') = (failed_dependency_id IS NOT NULL))
);
CREATE INDEX ON step_derivations (derivation_id);
CREATE INDEX ON step_derivations (failed_dependency_id);
CREATE UNIQUE INDEX one_unfinished_step_per_derivation
    ON step_derivations (scope_id, derivation_id) WHERE state IN ('waiting', 'building');

CREATE TABLE build_steps (
    build_id bigint NOT NULL REFERENCES builds ON DELETE CASCADE,
    step_id bigint NOT NULL REFERENCES steps ON DELETE CASCADE,
    PRIMARY KEY (build_id, step_id)
);
CREATE INDEX ON build_steps (step_id);

CREATE TABLE attempts (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    step_id bigint REFERENCES steps ON DELETE CASCADE,
    evaluated_build_id bigint REFERENCES builds ON DELETE CASCADE,
    state text NOT NULL DEFAULT 'created' CHECK (
        state IN ('created', 'running', 'finished', 'lost', 'cancelled')
    ),
    reason text,
    node text,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    last_event bigint NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    heartbeat_at timestamptz,
    finished_at timestamptz,
    CHECK (num_nonnulls(step_id, evaluated_build_id) = 1),
    CHECK ((finished_at IS NULL) = (state IN ('created', 'running')))
);
CREATE INDEX ON attempts (step_id);
CREATE INDEX ON attempts (evaluated_build_id);
CREATE UNIQUE INDEX one_active_attempt_per_step
    ON attempts (step_id) WHERE finished_at IS NULL;
CREATE UNIQUE INDEX one_active_evaluation_per_build
    ON attempts (evaluated_build_id) WHERE finished_at IS NULL;

-- Without a derivation, the lines belong to the evaluation.
CREATE TABLE log_chunks (
    attempt_id uuid NOT NULL REFERENCES attempts ON DELETE CASCADE,
    derivation_id bigint REFERENCES derivations,
    position bigint NOT NULL,
    lines text NOT NULL,
    UNIQUE NULLS NOT DISTINCT (attempt_id, derivation_id, position)
);
CREATE INDEX ON log_chunks (derivation_id);

CREATE TABLE logs (
    attempt_id uuid NOT NULL REFERENCES attempts ON DELETE CASCADE,
    derivation_id bigint REFERENCES derivations,
    object_key text NOT NULL UNIQUE,
    size bigint NOT NULL CHECK (size >= 0),
    is_cut_off boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (attempt_id, derivation_id)
);
CREATE INDEX ON logs (derivation_id);

CREATE TABLE status_updates (
    build_id bigint NOT NULL REFERENCES builds ON DELETE CASCADE,
    context text NOT NULL,
    state text NOT NULL CHECK (state IN ('pending', 'success', 'failure', 'error')),
    description text NOT NULL,
    target_url text NOT NULL,
    failed_tries integer NOT NULL DEFAULT 0,
    next_try_at timestamptz NOT NULL DEFAULT now(),
    sent_at timestamptz,
    PRIMARY KEY (build_id, context)
);
CREATE INDEX ON status_updates (next_try_at) WHERE sent_at IS NULL;
