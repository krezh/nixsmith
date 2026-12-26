-- Nothing ever used this one.
DROP TABLE status_updates;

CREATE TABLE status_updates (
    repo_id bigint NOT NULL REFERENCES repos ON DELETE CASCADE,
    commit_id text NOT NULL,
    version bigint NOT NULL DEFAULT 1,
    sent_version bigint NOT NULL DEFAULT 0,
    changed_at timestamptz NOT NULL DEFAULT now(),
    tried_at timestamptz,
    failures integer NOT NULL DEFAULT 0,
    PRIMARY KEY (repo_id, commit_id)
);
CREATE INDEX ON status_updates (changed_at) WHERE version <> sent_version;
COMMENT ON TABLE status_updates IS 'Commits whose statuses the git host has to know';
COMMENT ON COLUMN status_updates.version IS 'Goes up with each change, and has to be sent if sent_version is another one';
COMMENT ON COLUMN status_updates.failures IS 'In a row';

CREATE TABLE sent_statuses (
    repo_id bigint NOT NULL,
    commit_id text NOT NULL,
    output text NOT NULL,
    state text NOT NULL CHECK (state IN ('pending', 'success', 'failure', 'error')),
    description text NOT NULL,
    url text NOT NULL,
    PRIMARY KEY (repo_id, commit_id, output),
    FOREIGN KEY (repo_id, commit_id) REFERENCES status_updates ON DELETE CASCADE
);
COMMENT ON TABLE sent_statuses IS 'What the git host was last told';
COMMENT ON COLUMN sent_statuses.output IS 'Empty for the overall result';

CREATE FUNCTION request_statuses() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO status_updates (repo_id, commit_id) VALUES (NEW.repo_id, NEW.commit_id)
    ON CONFLICT (repo_id, commit_id)
        DO UPDATE SET version = status_updates.version + 1, changed_at = now();
    RETURN NULL;
END $$;

CREATE TRIGGER request_statuses_of_new AFTER INSERT ON builds
    FOR EACH ROW EXECUTE FUNCTION request_statuses();
CREATE TRIGGER request_statuses AFTER UPDATE ON builds
    FOR EACH ROW WHEN (
        (OLD.state, OLD.reason, OLD.finished_at, OLD.retried_at)
        IS DISTINCT FROM (NEW.state, NEW.reason, NEW.finished_at, NEW.retried_at)
    ) EXECUTE FUNCTION request_statuses();

-- A build can have thousands of outputs that fail at once.
CREATE FUNCTION request_statuses_of_failures() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO status_updates (repo_id, commit_id)
    SELECT DISTINCT repo_id, commit_id FROM builds WHERE id IN (
        SELECT after.build_id FROM rows_after AS after JOIN rows_before AS before USING (id)
        WHERE after.state <> before.state AND after.state IN ('failed', 'dependency_failed'))
    ORDER BY repo_id, commit_id
    ON CONFLICT (repo_id, commit_id)
        DO UPDATE SET version = status_updates.version + 1, changed_at = now();
    RETURN NULL;
END $$;

CREATE TRIGGER request_statuses AFTER UPDATE ON outputs
    REFERENCING OLD TABLE AS rows_before NEW TABLE AS rows_after
    FOR EACH STATEMENT EXECUTE FUNCTION request_statuses_of_failures();
