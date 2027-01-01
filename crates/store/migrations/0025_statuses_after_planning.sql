-- Only then it is known what has to be built.
DROP TRIGGER request_statuses ON builds;
CREATE TRIGGER request_statuses AFTER UPDATE ON builds
    FOR EACH ROW WHEN (
        (OLD.state, OLD.reason, OLD.planned_at, OLD.finished_at, OLD.retried_at)
        IS DISTINCT FROM (NEW.state, NEW.reason, NEW.planned_at, NEW.finished_at, NEW.retried_at)
    ) EXECUTE FUNCTION request_statuses();
