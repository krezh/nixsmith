-- Counted when something ends, since old builds are deleted. Counting is deferred to the end of the
-- transaction and done by one transaction at a time, so it cannot cause deadlocks.
CREATE FUNCTION build_time_bounds() RETURNS double precision[] LANGUAGE sql IMMUTABLE AS $$
    SELECT '{30, 60, 120, 300, 600, 1200, 1800, 3600, 7200, 14400, 28800, Infinity}'::double precision[]
$$;
COMMENT ON FUNCTION build_time_bounds IS 'In seconds';

CREATE TABLE build_times (
    repo_id bigint NOT NULL REFERENCES repos ON DELETE CASCADE,
    state text NOT NULL,
    up_to double precision NOT NULL,
    builds bigint NOT NULL,
    seconds double precision NOT NULL,
    PRIMARY KEY (repo_id, state, up_to)
);
COMMENT ON COLUMN build_times.up_to IS 'The first of the bounds that is not shorter than the build';

CREATE TABLE ended_pods (
    kind text NOT NULL CHECK (kind IN ('evaluation', 'build')),
    state text NOT NULL,
    pods bigint NOT NULL,
    PRIMARY KEY (kind, state)
);

CREATE FUNCTION lock_counting() RETURNS void LANGUAGE sql AS $$
    SELECT pg_advisory_xact_lock(hashtextextended('nixsmith counting', 0))
$$;

CREATE FUNCTION count_build() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    took double precision := greatest(0, extract(
        epoch FROM NEW.finished_at - coalesce(NEW.retried_at, NEW.created_at)));
BEGIN
    PERFORM lock_counting();
    INSERT INTO build_times AS counted (repo_id, state, up_to, builds, seconds)
    SELECT repos.id, NEW.state, (SELECT min(bound) FROM unnest(build_time_bounds()) AS bound
        WHERE bound >= took), 1, took
    FROM repos WHERE repos.id = NEW.repo_id
    ON CONFLICT (repo_id, state, up_to)
        DO UPDATE SET builds = counted.builds + 1, seconds = counted.seconds + excluded.seconds;
    RETURN NULL;
END $$;

CREATE FUNCTION count_pod() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM lock_counting();
    INSERT INTO ended_pods AS counted (kind, state, pods)
    VALUES (CASE WHEN NEW.step_id IS NULL THEN 'evaluation' ELSE 'build' END, NEW.state, 1)
    ON CONFLICT (kind, state) DO UPDATE SET pods = counted.pods + 1;
    RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER count_ended AFTER UPDATE ON builds
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (OLD.finished_at IS NULL AND NEW.finished_at IS NOT NULL)
    EXECUTE FUNCTION count_build();
CREATE CONSTRAINT TRIGGER count_ended AFTER UPDATE ON attempts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (OLD.finished_at IS NULL AND NEW.finished_at IS NOT NULL)
    EXECUTE FUNCTION count_pod();
