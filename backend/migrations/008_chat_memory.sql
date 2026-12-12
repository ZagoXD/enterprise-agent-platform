CREATE TABLE chat_projects (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    area text NOT NULL,
    title text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, user_id, area)
);
CREATE UNIQUE INDEX chat_projects_unique_title ON chat_projects(user_id, area, lower(title));

ALTER TABLE conversations ADD COLUMN project_id uuid;
ALTER TABLE conversations ADD CONSTRAINT conversation_project_scope
    FOREIGN KEY (project_id, user_id, area) REFERENCES chat_projects(id, user_id, area);
CREATE INDEX conversations_by_project ON conversations(project_id, touched_at DESC) WHERE project_id IS NOT NULL;
CREATE INDEX chat_messages_order ON messages(conversation_id, id DESC);

CREATE TABLE chat_checkpoints (
    conversation_id uuid PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    through_id bigint NOT NULL,
    summary jsonb NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE chat_compaction_queue (
    conversation_id uuid PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    available_at timestamptz NOT NULL DEFAULT now(),
    lease uuid,
    lease_until timestamptz,
    attempts integer NOT NULL DEFAULT 0
);

CREATE TABLE chat_memory_preferences (
    user_id uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    enabled boolean NOT NULL
);

ALTER TABLE memory_entries ADD COLUMN source_conversation_id uuid REFERENCES conversations(id) ON DELETE SET NULL;
UPDATE memory_entries AS entry SET source_conversation_id = candidate.source_id
    FROM memory_candidates AS candidate WHERE candidate.entry_id = entry.id;
CREATE TABLE chat_preference_signals (
    conversation_id uuid NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    preference_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(conversation_id, preference_key)
);
CREATE TABLE forgotten_chat_preferences (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    area text NOT NULL,
    preference_key text NOT NULL,
    PRIMARY KEY(user_id, area, preference_key)
);
