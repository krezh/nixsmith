-- The latest results of branches follow from the builds, so only pushes have to say what they need.
ALTER TABLE roots
    DROP COLUMN build_id,
    ALTER COLUMN push_id SET NOT NULL,
    ADD CONSTRAINT one_root_per_push_and_path UNIQUE (push_id, path);
COMMENT ON TABLE roots IS 'What clean-up must keep for pushes, with everything it refers to';

ALTER TABLE derivation_bundles ADD COLUMN last_needed_at timestamptz NOT NULL DEFAULT now();
CREATE INDEX ON derivation_bundles (last_needed_at);

CREATE INDEX ON logs (created_at);

CREATE TRIGGER announce_change AFTER UPDATE ON pushes
    FOR EACH ROW WHEN (
        (OLD.name, OLD.completed_at) IS DISTINCT FROM (NEW.name, NEW.completed_at)
    ) EXECUTE FUNCTION announce_change('pushes');
