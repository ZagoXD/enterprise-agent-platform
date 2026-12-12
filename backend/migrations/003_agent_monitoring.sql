CREATE VIEW task_worker_activity AS
SELECT t.id AS task_id, jsonb_build_object(
    'profile', r.kind, 'worker_id', r.worker_id, 'started_at', r.started_at,
    'completed_at', r.completed_at, 'active', r.active
) AS activity
FROM tasks t
JOIN LATERAL (
    SELECT r.*, (r.completed_at IS NULL AND EXISTS (
        SELECT 1 FROM jobs j WHERE j.task_id = r.task_id AND j.revision = r.revision
        AND j.kind = r.kind AND j.fence = r.fence AND j.worker_id = r.worker_id
        AND j.state = 'leased' AND j.lease_until > now()
    )) AS active
    FROM runs r WHERE r.task_id = t.id AND r.revision = t.revision
    ORDER BY active DESC, r.started_at DESC, r.fence DESC LIMIT 1
) r ON true;

CREATE TABLE agent_operational_logs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    profile text NOT NULL CHECK (profile IN ('dev','qa','ci','merge')),
    worker_id text NOT NULL,
    event text NOT NULL CHECK (event IN ('started','finished','waiting','error','interrupted')),
    created_at timestamptz NOT NULL
);
CREATE INDEX agent_logs_recency ON agent_operational_logs(created_at DESC, id DESC);

CREATE FUNCTION agent_run_end_event(result jsonb) RETURNS text
    LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN result->>'state' IN ('cancelled','lease_expired') THEN 'interrupted'
        WHEN result->>'state' IN ('failed','blocked') OR result ? 'error' THEN 'error'
        WHEN result->>'state' = 'pending' THEN 'waiting'
        ELSE 'finished'
    END;
$$;

INSERT INTO agent_operational_logs(task_id, revision, profile, worker_id, event, created_at)
SELECT task_id, revision, kind, worker_id, 'started', started_at
FROM runs WHERE started_at >= now() - interval '7 days'
UNION ALL
SELECT task_id, revision, kind, worker_id, agent_run_end_event(result), completed_at
FROM runs WHERE completed_at >= now() - interval '7 days';

CREATE FUNCTION capture_agent_execution() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO agent_operational_logs(task_id, revision, profile, worker_id, event, created_at)
        VALUES (NEW.task_id, NEW.revision, NEW.kind, NEW.worker_id, 'started', NEW.started_at);
    ELSIF OLD.completed_at IS NULL AND NEW.completed_at IS NOT NULL THEN
        INSERT INTO agent_operational_logs(task_id, revision, profile, worker_id, event, created_at)
        VALUES (NEW.task_id, NEW.revision, NEW.kind, NEW.worker_id,
                agent_run_end_event(NEW.result), NEW.completed_at);
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER agent_run_log AFTER INSERT OR UPDATE OF completed_at ON runs
FOR EACH ROW EXECUTE FUNCTION capture_agent_execution();
