-- The server reacts to changes instead of looking for them, so it has to know what kind they are.
CREATE OR REPLACE FUNCTION announce_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('nixsmith', coalesce(TG_ARGV[0], 'builds'));
    RETURN NULL;
END $$;

DROP TRIGGER announce_change ON attempts;
CREATE TRIGGER announce_change AFTER UPDATE ON attempts
    FOR EACH ROW WHEN ((OLD.state, OLD.node) IS DISTINCT FROM (NEW.state, NEW.node))
    EXECUTE FUNCTION announce_change();
CREATE TRIGGER announce_memory AFTER UPDATE ON attempts
    FOR EACH ROW WHEN (
        (OLD.memory_limit, OLD.memory_used) IS DISTINCT FROM (NEW.memory_limit, NEW.memory_used)
    ) EXECUTE FUNCTION announce_change('memory');

CREATE TRIGGER announce_settings AFTER INSERT OR UPDATE OF inactive_since ON repos
    FOR EACH STATEMENT EXECUTE FUNCTION announce_change('settings');
CREATE TRIGGER announce_check AFTER UPDATE ON repos
    FOR EACH ROW WHEN (NEW.check_at < OLD.check_at) EXECUTE FUNCTION announce_change('checks');
