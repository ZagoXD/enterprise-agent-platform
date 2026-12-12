CREATE TABLE users (
    id uuid PRIMARY KEY, username text NOT NULL UNIQUE, name text NOT NULL,
    role text NOT NULL CHECK (role IN ('admin','keyuser','employee')), area text NOT NULL,
    branches text[] NOT NULL, password_hash text NOT NULL, active boolean NOT NULL DEFAULT true
);
CREATE TABLE sessions (
    token_hash text PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    csrf uuid NOT NULL, expires_at timestamptz NOT NULL DEFAULT now() + interval '12 hours'
);
CREATE INDEX sessions_expiry ON sessions(expires_at);
CREATE TABLE playbook_documents (
    id text PRIMARY KEY, area text NOT NULL, title text NOT NULL, tags text[] NOT NULL
);
CREATE TABLE playbook_versions (
    document_id text NOT NULL REFERENCES playbook_documents(id), version integer NOT NULL,
    body text NOT NULL, status text NOT NULL CHECK(status IN ('draft','approved')),
    author text NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (document_id, version)
);
CREATE TABLE conversations (
    id uuid PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id), area text NOT NULL, title text NOT NULL,
    current_draft jsonb, touched_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX conversations_user_area ON conversations(user_id,area,touched_at DESC);
CREATE TABLE messages (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, conversation_id uuid NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role text NOT NULL CHECK(role IN ('user','assistant')), text text NOT NULL, metadata jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE memory_entries (
    id uuid PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id), area text NOT NULL, body text NOT NULL,
    scope text NOT NULL DEFAULT 'individual' CHECK(scope IN ('individual','setorial','corporativo','tecnico')),
    status text NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','approved')),
    confidence smallint NOT NULL DEFAULT 100, source text NOT NULL DEFAULT 'explicit',
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz, UNIQUE (user_id,area,body)
);
CREATE TABLE memory_candidates (
    entry_id uuid PRIMARY KEY REFERENCES memory_entries(id) ON DELETE CASCADE,
    source_id uuid REFERENCES conversations(id) ON DELETE SET NULL
);
CREATE TABLE memory_links (
    entry_id uuid NOT NULL REFERENCES memory_entries(id) ON DELETE CASCADE,
    document_id text NOT NULL REFERENCES playbook_documents(id) ON DELETE CASCADE,
    PRIMARY KEY (entry_id,document_id)
);
CREATE TABLE local_files (
    id uuid PRIMARY KEY, user_id uuid NOT NULL REFERENCES users(id), area text NOT NULL,
    name text NOT NULL, mime text NOT NULL, size integer NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX local_files_user ON local_files(user_id);
CREATE TABLE portal_audit (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, user_id uuid REFERENCES users(id),
    action text NOT NULL, area text NOT NULL, detail jsonb NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE llm_usage (
    id uuid PRIMARY KEY, profile text NOT NULL, area text NOT NULL, model text NOT NULL,
    reserved_micros bigint NOT NULL, actual_micros bigint, raw_tokens jsonb,
    created_at timestamptz NOT NULL DEFAULT now(), finished_at timestamptz
);
