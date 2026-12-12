CREATE SEQUENCE task_code_seq;

CREATE TABLE tasks (
    id uuid PRIMARY KEY,
    code text NOT NULL UNIQUE,
    area text NOT NULL,
    requester_id uuid NOT NULL REFERENCES users(id),
    title text NOT NULL,
    description text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('invoice_dashboard', 'purchase_export')),
    status text NOT NULL CHECK (status IN ('DRAFT','BACKLOG','READY','PLANNING','DEVELOPING','QA_QUEUED','QA_REVIEW','CHANGES_REQUESTED','PR_OPEN','CI_RUNNING','MERGE_READY','MERGING','DONE','FAILED','BLOCKED','CANCELLED')),
    priority text NOT NULL CHECK (priority IN ('low','normal','high')) DEFAULT 'normal',
    risk text NOT NULL DEFAULT 'low',
    revision integer NOT NULL DEFAULT 1,
    nonce uuid NOT NULL,
    spec jsonb NOT NULL,
    spent_cents integer NOT NULL DEFAULT 0,
    budget_cents integer NOT NULL CHECK (budget_cents > 0),
    branch text,
    base_sha text,
    head_sha text,
    merged_sha text,
    pr_number bigint,
    pr_url text,
    artifact jsonb,
    qa_hash text,
    blocked_reason text,
    review_cycle integer NOT NULL DEFAULT 0,
    mode text NOT NULL CHECK (mode IN ('mock','real')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX one_running_task_per_area ON tasks(area) WHERE status IN ('PLANNING','DEVELOPING','QA_QUEUED','QA_REVIEW','PR_OPEN','CI_RUNNING','MERGE_READY','MERGING');
CREATE INDEX task_by_area ON tasks(area, updated_at DESC);

CREATE TABLE area_locks (
    area text PRIMARY KEY,
    owner_task_id uuid NOT NULL UNIQUE REFERENCES tasks(id),
    started_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE task_revisions (
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    authored_by uuid NOT NULL REFERENCES users(id),
    spec jsonb NOT NULL,
    spec_sha256 text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    approved_at timestamptz,
    PRIMARY KEY (task_id, revision)
);

CREATE TABLE task_events (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    actor_id uuid REFERENCES users(id),
    from_status text,
    status text NOT NULL,
    reason text NOT NULL,
    details jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX task_event_cursor ON task_events(task_id,id);

CREATE TABLE task_comments (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    task_id uuid NOT NULL REFERENCES tasks(id),
    actor_id uuid NOT NULL REFERENCES users(id),
    body text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE orchestration_control (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    paused boolean NOT NULL DEFAULT false,
    publishing_paused boolean NOT NULL DEFAULT false,
    actor_id uuid REFERENCES users(id),
    reason text,
    updated_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO orchestration_control(singleton) VALUES(true);

CREATE TABLE task_approvals (
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    qa_hash text NOT NULL,
    head_sha text NOT NULL,
    actor_id uuid NOT NULL REFERENCES users(id),
    reason text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (task_id,revision,head_sha)
);

CREATE TABLE jobs (
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    kind text NOT NULL CHECK (kind IN ('dev','qa','ci','merge')),
    state text NOT NULL DEFAULT 'queued' CHECK (state IN ('queued','leased','complete','cancelled')),
    fence bigint NOT NULL DEFAULT 0,
    attempts integer NOT NULL DEFAULT 0,
    available_at timestamptz NOT NULL DEFAULT now(),
    lease_until timestamptz,
    worker_id text,
    PRIMARY KEY (task_id, revision, kind)
);
CREATE INDEX jobs_available ON jobs(kind,state,available_at);

CREATE TABLE worker_slots (
    id text PRIMARY KEY,
    kind text NOT NULL,
    last_seen timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE runs (
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    kind text NOT NULL,
    fence bigint NOT NULL,
    worker_id text NOT NULL,
    skill_hash text NOT NULL,
    started_at timestamptz NOT NULL DEFAULT now(),
    completed_at timestamptz,
    result jsonb,
    PRIMARY KEY (task_id,revision,kind,fence)
);

CREATE TABLE usage_ledger (
    task_id uuid NOT NULL REFERENCES tasks(id),
    revision integer NOT NULL,
    kind text NOT NULL,
    fence bigint NOT NULL,
    area text NOT NULL,
    reserved_cents integer NOT NULL DEFAULT 0,
    actual_cents integer,
    usage jsonb,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (task_id,revision,kind,fence)
);

CREATE TABLE orchestration_audit (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    actor_id uuid NOT NULL REFERENCES users(id),
    action text NOT NULL,
    reason text NOT NULL,
    details jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
