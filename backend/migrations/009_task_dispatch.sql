ALTER TABLE tasks
    ADD COLUMN dispatch_held boolean NOT NULL DEFAULT false,
    ADD COLUMN dispatch_worker text REFERENCES worker_slots(id),
    ADD COLUMN dispatch_requested_at timestamptz,
    ADD COLUMN published_artifact jsonb,
    ADD COLUMN technical_plan jsonb;

ALTER TABLE tasks DROP CONSTRAINT tasks_status_check;
ALTER TABLE tasks ADD CONSTRAINT tasks_status_check CHECK (status IN (
    'DRAFT','BACKLOG','SPEC_QUEUED','SPECIFYING','READY','PLANNING','DEVELOPING','QA_QUEUED',
    'QA_REVIEW','CHANGES_REQUESTED','PR_OPEN','CI_RUNNING','MERGE_READY','MERGING','DONE',
    'FAILED','BLOCKED','CANCELLED'
));
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK (kind IN ('spec','dev','qa','ci','merge'));
ALTER TABLE agent_operational_logs DROP CONSTRAINT agent_operational_logs_profile_check;
ALTER TABLE agent_operational_logs ADD CONSTRAINT agent_operational_logs_profile_check
    CHECK (profile IN ('spec','dev','qa','ci','merge'));

UPDATE tasks SET published_artifact=artifact
WHERE kind='generated_app' AND status='DONE' AND qa_hash=artifact->>'sha256';
