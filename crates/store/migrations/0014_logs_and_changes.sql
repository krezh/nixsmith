ALTER TABLE logs DROP COLUMN is_cut_off;
COMMENT ON COLUMN log_chunks.position IS 'How many bytes of the log come before these lines';
COMMENT ON COLUMN logs.size IS 'Bytes before compression';

ALTER TABLE repos ADD COLUMN default_branch text;
COMMENT ON COLUMN repos.default_branch IS 'As the git host last said';

ALTER TABLE builds
    ADD COLUMN title text,
    ADD COLUMN started_by text,
    ADD COLUMN derivations_in_caches bigint;
COMMENT ON COLUMN builds.title IS 'First line of the commit message';
COMMENT ON COLUMN builds.started_by IS 'Who started it by hand';
COMMENT ON COLUMN builds.derivations_in_caches IS 'How many of the derivations it needs did not have to be built';

ALTER TABLE outputs ADD COLUMN was_in_cache boolean NOT NULL DEFAULT false;

ALTER TABLE attempts
    ADD COLUMN memory_limit bigint CHECK (memory_limit > 0),
    ADD COLUMN memory_used bigint CHECK (memory_used >= 0),
    ADD COLUMN memory_growths integer NOT NULL DEFAULT 0;
COMMENT ON COLUMN attempts.memory_growths IS 'How often the pod got more memory while it ran';

CREATE INDEX ON build_refs (repo_id, kind, name, build_id DESC);

-- Tells every replica that something changed, so that open pages can be updated.
CREATE FUNCTION announce_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('nixsmith', 'builds');
    RETURN NULL;
END $$;

CREATE TRIGGER announce_new AFTER INSERT ON builds
    FOR EACH ROW EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_change AFTER UPDATE ON builds
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_new AFTER INSERT ON build_refs
    FOR EACH ROW EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_change AFTER UPDATE ON build_refs
    FOR EACH ROW WHEN (OLD.is_current <> NEW.is_current) EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_change AFTER UPDATE ON outputs
    FOR EACH ROW WHEN (OLD.state <> NEW.state) EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_change AFTER UPDATE ON steps
    FOR EACH ROW WHEN (OLD.state <> NEW.state) EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_change AFTER UPDATE ON step_derivations
    FOR EACH ROW WHEN (OLD.state <> NEW.state) EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_new AFTER INSERT ON attempts
    FOR EACH ROW EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_change AFTER UPDATE ON attempts
    FOR EACH ROW WHEN (
        (OLD.state, OLD.node, OLD.memory_limit, OLD.memory_used)
        IS DISTINCT FROM (NEW.state, NEW.node, NEW.memory_limit, NEW.memory_used)
    ) EXECUTE FUNCTION announce_change();
